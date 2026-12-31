use std::{path::PathBuf, sync::Arc, time::Duration};

use blinkcode_api::{Confinement, ToolError};
use blinkcode_lsp::Servers;
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::PermissionMode;

use crate::files::Formatters;

/// What differs between models, front ends and tests.
#[derive(Clone)]
pub struct ToolOptions {
    pub edit_form: EditForm,
    pub wording: Wording,
    /// Where the whole output of a tool goes when only a part of it fits. Give each session
    /// its own.
    pub output_folder: PathBuf,
    /// Bytes of one command's output the model reads: a third from its start, two thirds
    /// from its end.
    pub output_limit: usize,
    /// How long `Bash` waits when the model names no time. The command then goes on in the
    /// background.
    pub command_time: Duration,
    /// A background command is ended after this. For runs nobody watches.
    pub background_limit: Option<Duration>,
    /// Let background commands live on when the session ends, for "start the server and leave
    /// it running". Otherwise nothing is left behind.
    pub keep_running: bool,
    /// The longer side of a picture sent to the model, in pixels.
    pub image_side: u32,
    /// Report the errors an edit makes, as the language servers on this machine see them. They
    /// run code of the project: leave it out until the person trusts that.
    pub language_servers: Option<Arc<Servers>>,
    /// Lay files out after an edit, with the formatter of the project or one the person names.
    pub formatters: Option<Arc<Formatters>>,
    /// What holds for programs that run by themselves after an edit.
    pub helpers: HoldHelpers,
    pub net: Net,
    /// Let `WebFetch` open addresses of this machine and of the network around it.
    pub local_pages: bool,
    /// Asked in this order until one answers. Without any there is no `WebSearch`.
    pub search: Vec<Arc<dyn SearchProvider>>,
}

impl ToolOptions {
    pub fn new(output_folder: impl Into<PathBuf>) -> Self {
        Self {
            edit_form: EditForm::default(),
            wording: Wording::default(),
            output_folder: output_folder.into(),
            output_limit: 30_000,
            command_time: Duration::from_secs(300),
            background_limit: None,
            keep_running: false,
            image_side: 1568,
            language_servers: None,
            formatters: None,
            helpers: Arc::new(|_, _| None),
            net: Net::new(Settings::from_env()),
            local_pages: false,
            search: Vec::new(),
        }
    }
}

/// Asked right before a helper is used, with the mode that holds then. `None` leaves it out.
pub type HoldHelpers = Arc<dyn Fn(PermissionMode, Helper) -> Option<Confinement> + Send + Sync>;

/// A program that runs by itself after an edit, without a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Helper {
    /// The person named it in their own settings.
    Named,
    /// Found in the project or on this computer.
    Found,
}

/// Other words for the model, which are being measured. Each asks it for the same work in fewer
/// answers, because every answer costs the person seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wording {
    /// All changes to a file in one call, instead of a call for each.
    pub edit_list: bool,
    /// `Edit` shows only the list. One change is a list of one. Calls in the usual form work too.
    pub only_lists: bool,
    /// A file whole or in one large part with `Read`, instead of many small ones with `sed`.
    pub larger_reads: bool,
}

/// How a model names the place it wants to change. A setting of the model's profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum EditForm {
    /// By the text that is there now.
    #[default]
    Replace,
    /// By line, as `12:k3f`: the number and a check of its content, which `Read` shows.
    Anchors,
    /// One patch for several files, in the form GPT models were trained on. The tool is then
    /// `apply_patch` instead of `Edit`.
    Patch,
}

/// Something that searches the web.
#[async_trait::async_trait]
pub trait SearchProvider: Send + Sync {
    fn name(&self) -> &str;
    /// The address that is asked, for the permission question.
    fn url(&self) -> &str;
    async fn search(&self, query: &SearchQuery) -> Result<Vec<SearchHit>, ToolError>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub text: String,
    pub allowed_domains: Vec<String>,
    pub blocked_domains: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchHit {
    pub title: String,
    pub url: String,
    pub summary: String,
    pub published: Option<String>,
}
