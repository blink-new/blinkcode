//! A session while it is put together. It starts as one that has nothing and may do nothing, and
//! every part of the program adds its own from a file of its own.

use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

use blinkcode_engine::{
    Compaction, Limits, Parts, PermissionCheck, Permissions, RetryPolicy, ReviewOptions, ReviewWhen,
    SessionOptions, Verdict,
};
use blinkcode_models::{Client, Providers};
use blinkcode_protocol::{Effort, PermissionMode, RuleScope};
use blinkcode_store::SessionWriter;
use blinkcode_tools::{Background, ToolOptions};
use serde_json::{Value, json};

use super::before;
use super::{
    Failure, Ground, Switch, around, cash_desk, extensions, facts, failed,
    files::{ProjectFiles, Work},
    parts::{Log, Models},
    payer::Payer,
    plan_model, prompt, rules,
    saved::undo_limits,
    servers, small_model, stand_ins, start, swarm, tools,
    walls::Held,
    who_pays::WhoPays,
};

pub type Refuses = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// What the parts add to.
pub struct Draft {
    pub parts: Parts,
    pub options: SessionOptions,
    /// For the tools, which are made of it when all have added to it.
    pub tools: ToolOptions,
    /// What this session has at hand, as the first line of stream-json output.
    pub start: Value,
    /// Whether the rules keep a file from being read, for instructions.
    pub refuses: Refuses,
    pub handles: Handles,
}

/// What a screen can look at and change while the session runs.
pub struct Handles {
    /// For what depends on the model of the moment, such as the effort it really works at.
    pub providers: Providers,
    /// Set when a model of Blink stands in and the session began with another provider.
    pub stands_in_at_blink: Arc<OnceLock<Client>>,
    /// The model for small work, when the person named one. See [`Models::small`].
    pub small: Arc<OnceLock<Option<String>>>,
    /// What leaves the account for a call, as the answers tell.
    pub who_pays: Arc<WhoPays>,
    /// Another model than the person chose answers, and nothing may go out before they have read that.
    pub has_stand_in: bool,
    /// Every command goes through it on its way to the session.
    pub switch: Switch,
    /// What somebody chose for this session, if anybody did.
    pub effort: Option<Effort>,
    /// The MCP servers. `None` when there are none.
    pub servers: Option<crate::servers::Servers>,
    /// Who pays, when that is a Blink account.
    pub payer: Option<Payer>,
    /// What the command line or the settings give. It can go to this one, whatever it goes on in.
    pub begins_in: PermissionMode,
    /// The mode it has from its first moment, when that isn't the one of the command line or the settings.
    pub goes_on_in: Option<PermissionMode>,
    /// What holds the commands. Asking waits for the trial of the sandbox.
    pub held_by: Option<Box<dyn FnOnce() -> Held + Send + Sync>>,
    /// The rules, to look at and to change.
    pub rules: Option<super::rules::Ledger>,
    /// What still runs when the session is over.
    pub background: Background,
    /// The session's file, for a session that nobody wants after all.
    pub writer: SessionWriter,
    /// It is a copy, only because the session itself is open in another program.
    pub is_copy: bool,
}

/// The parts of a session, in the order in which they build on each other. A new one is a file of
/// its own with a function `add`, and one line here.
pub async fn add_all(ground: &Ground<'_>, draft: &mut Draft) -> Result<(), Failure> {
    stand_ins::add(ground, draft).await;
    plan_model::add(ground, draft).await;
    small_model::add(ground, draft).await;
    cash_desk::add(ground, draft);
    servers::add(ground, draft);
    rules::add(ground, draft)?;
    tools::add(ground, draft);
    facts::add(ground, draft);
    extensions::add(ground, draft)?;
    swarm::add(ground, draft);
    prompt::add(ground, draft)?;
    around::add(ground, draft);
    // Last, because they tell what all others brought.
    before::add(ground, draft);
    start::add(ground, draft);
    Ok(())
}

impl Draft {
    pub fn new(ground: &Ground<'_>) -> Result<Self, Failure> {
        let (settings, provider, saved) = (ground.config.settings(), &ground.provider, &ground.saved);
        let providers = Providers::new(provider.name.clone(), provider.client.clone());
        let limits = undo_limits(&ground.config);
        let journal = saved.store.journal(&saved.writer, ground.roots.clone(), limits).map_err(failed)?;
        let stands_in_at_blink = Arc::default();
        let small = Arc::default();
        let who_pays = Arc::new(WhoPays::new(&provider.net));
        let parts = Parts::new(
            Arc::new(providers.clone()),
            Arc::new(Models {
                providers: providers.clone(),
                has_own_share: settings.compaction.at_percent.is_some(),
                live: Arc::clone(&ground.live),
                learned: std::sync::Mutex::default(),
                looked: tokio::sync::Mutex::default(),
                who_pays: Arc::clone(&who_pays),
                stands_in_at_blink: Arc::clone(&stands_in_at_blink),
                small: Arc::clone(&small),
            }),
            Arc::new(ground.trial.runner()),
            Arc::new(ProjectFiles {
                journal,
                session: saved.writer.clone(),
                root: ground.config.project().root.clone(),
                work: Work::new(&ground.roots),
            }),
            Arc::new(NothingYet),
            Arc::new(Log(saved.writer.clone())),
        );
        let mut options =
            SessionOptions::new(ground.session_id(), ground.cwd.clone(), provider.model.clone());
        // Only what somebody chose for this session. The rest depends on the model, which can change.
        let had = saved.before.as_ref().filter(|_| ground.cli.model.is_none());
        let had = had.and_then(|had| had.effort(&ground.config));
        let effort = ground.cli.effort.and(settings.effort).or(had);
        options.effort = effort;
        options.provider = Some(provider.name.clone());
        options.retry = RetryPolicy::with_a_person(ground.attended);
        options.limits = Limits {
            turns: settings.budget.turn_steps.map(|steps| u32::try_from(steps).unwrap_or(u32::MAX)),
            usd: settings.budget.session_usd,
            tokens: ground.cli.max_tokens,
        };
        options.max_time = ground.cli.max_time;
        options.compaction = Compaction {
            auto: settings.compaction.auto.unwrap_or(true),
            at_percent: settings.compaction.at_percent,
            instructions: settings.compaction.instructions.clone(),
        };
        options.attended = ground.attended;
        options.masker = ground.notes.masker.clone();
        options.version = env!("CARGO_PKG_VERSION").into();
        options.resume = saved.resume.clone();
        options.review = review(ground);
        options.reviewer = settings.review.model.clone();
        let switch = Switch {
            cli: Arc::new(ground.cli.clone()),
            live: Arc::clone(&ground.live),
            providers: providers.clone(),
            masker: ground.notes.masker.clone(),
            now: Arc::default(),
            payer: Arc::default(),
            who_pays: Arc::clone(&who_pays),
        };
        let tools = ToolOptions::new(&ground.outputs);
        let background = tools.background.clone();
        Ok(Self {
            parts,
            options,
            tools,
            start: json!({}),
            refuses: Arc::new(|_| true),
            handles: Handles {
                providers,
                stands_in_at_blink,
                small,
                who_pays,
                has_stand_in: provider.is_stand_in,
                switch,
                effort,
                servers: None,
                payer: None,
                begins_in: PermissionMode::Default,
                goes_on_in: None,
                held_by: None,
                rules: None,
                background,
                writer: saved.writer.clone(),
                is_copy: saved.is_copy,
            },
        })
    }
}

/// Whether the benchmark asks for another way of working. It is no setting: nobody should have to
/// think about it.
pub fn measures(what: &str) -> bool {
    std::env::var("BLINKCODE_MEASURE").is_ok_and(|asked| asked.split(',').any(|asked| asked == what))
}

/// The person's choice, else what a measurement says about the model.
fn review(ground: &Ground<'_>) -> Option<ReviewOptions> {
    use blinkcode_config::ReviewWhen as Chosen;
    let settings = &ground.config.settings().review;
    let by_profile = if ground.profile().review { Chosen::Always } else { Chosen::Never };
    let when = match settings.when.unwrap_or(by_profile) {
        Chosen::Always => ReviewWhen::Always,
        Chosen::Large => ReviewWhen::Large,
        Chosen::Never => return None,
    };
    Some(ReviewOptions { when, model: settings.model.clone() })
}

/// Holds until the rules are in. A session that somehow starts without them may do nothing.
struct NothingYet;

impl Permissions for NothingYet {
    fn check(&self, _: &PermissionCheck<'_>) -> Verdict {
        Verdict::Deny { reason: "The rules of this session are missing, so nothing runs.".into() }
    }

    fn may_use(&self, _: PermissionMode) -> Result<(), String> {
        Err("The rules of this session are missing.".into())
    }

    fn begins(&self, _: &PermissionCheck<'_>) -> Option<Box<dyn FnOnce() + Send>> {
        None
    }

    fn advice(&self, _: PermissionMode) -> Option<String> {
        None
    }

    fn remember(&self, _: &str, _: RuleScope) -> Result<(), String> {
        Err("the rules of this session are missing".into())
    }
}
