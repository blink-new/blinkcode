//! What the first screen says and which answers it takes. How that looks is not decided here.

use blinkcode_tui::{KeyHere, Way};

use super::whose;

/// One question with its answers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub shown: blinkcode_tui::Page,
    /// What each of the ways means.
    pub answers: Vec<Answer>,
}

impl Page {
    fn new(question: impl Into<String>, ways: impl IntoIterator<Item = (Way, Answer)>) -> Self {
        let (ways, answers) = ways.into_iter().unzip();
        let shown = blinkcode_tui::Page { question: question.into(), ways, ..blinkcode_tui::Page::default() };
        Self { shown, answers }
    }

    pub fn with_trouble(mut self, trouble: Option<String>) -> Self {
        self.shown.trouble = trouble;
        self
    }

    /// A key can be pasted below the way with this number, or below all of them. One that is typed by hand
    /// begins like one of `begins`.
    fn takes_a_key(mut self, below: Option<usize>, hint: &str, begins: Vec<String>) -> Self {
        let said = hint.replace(DOTS, "What you type is not shown");
        self.shown.key = Some(KeyHere { below, hint: hint.into(), said, begins });
        self
    }

    /// To open in a browser.
    pub fn with(mut self, address: &str) -> Self {
        self.shown.address = Some(address.into());
        self
    }

    /// What is chosen here can't be taken back, so an Enter from before finds the last answer, which sends
    /// nothing to anybody.
    fn that_starts_at_the_end(mut self) -> Self {
        self.shown.starts_at_the_end = true;
        self
    }

    /// Esc goes back to the page before.
    fn after_another(mut self, hints: impl IntoIterator<Item = String>) -> Self {
        self.shown.hints = hints.into_iter().collect();
        self.shown.has_a_page_before = true;
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    SignIn,
    SeePlans,
    OwnKey,
    Local,
    /// The key in this variable.
    Variable(Variable),
    Provider(String),
    OtherProvider,
    Model(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Variable {
    pub name: String,
    pub provider: String,
    pub title: String,
}

/// What is on this computer already.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub variables: Vec<Variable>,
    /// A provider whose key is saved, for a script.
    pub saved: Option<String>,
    pub local: Vec<Local>,
    pub has_ollama: bool,
    /// Who is signed in already and has no plan with models.
    pub free: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Local {
    pub provider: String,
    pub title: String,
    pub models: Vec<String>,
}

/// On the screen. For a screen reader nothing is shown at all.
const DOTS: &str = "It shows as dots";
pub const START_OLLAMA: &str = "ollama run qwen3.5";

fn way(name: &str, about: impl Into<String>, answer: Answer) -> (Way, Answer) {
    (Way { name: name.into(), about: about.into() }, answer)
}

pub fn ways(found: &Found) -> Page {
    let (question, first) = match &found.free {
        None => (
            "How do you want to connect?".to_owned(),
            way("Sign in with Blink", "One balance for every model, on a paid plan", Answer::SignIn),
        ),
        Some(who) => (
            format!("{who} The Free plan has no models yet."),
            way("See the paid plans", "Opens blink.new, and this goes on by itself", Answer::SeePlans),
        ),
    };
    let own = match &found.variables[..] {
        [] => "OpenAI, Anthropic, OpenRouter and others".into(),
        [one] => format!("{} is set, for {}", one.name, one.title),
        [one, others @ ..] => format!("{} and {} more are set", one.name, others.len()),
    };
    let local = match &found.local[..] {
        [] if found.has_ollama => format!("Start one: {START_OLLAMA}"),
        [] => "Ollama or LM Studio, when one is running".into(),
        [one, ..] => match &one.models[..] {
            [] => format!("{} is running", one.title),
            [model] => format!("{} has {model}", one.title),
            [model, more @ ..] => format!("{} has {model} and {} more", one.title, more.len()),
        },
    };
    let ways = [
        first,
        way("Use my own API key", own, Answer::OwnKey),
        way("Run a model on this computer", local, Answer::Local),
    ];
    let mut page = Page::new(question, ways);
    if found.free.is_none() {
        page.shown.aside = "/model changes it at any time".into();
    }
    page.takes_a_key(Some(1), "or paste a key right here. It shows as dots.", whose::begins())
}

/// The browser is open, and here one can paste instead.
pub fn sign_in(address: &str) -> Page {
    let mut page = Page::new("Finish signing in in your browser", []);
    page = page.takes_a_key(None, "or paste a Blink key (blnk_ak_…)", vec![whose::BLINK.into()]);
    page.after_another(["No page in your browser? Open this address, or press c to copy it:".into()])
        .with(address)
}

/// Some keys are there already, or none is.
pub fn own_key(found: &Found) -> Page {
    let ready = found.variables.iter();
    let ways = ready.map(|one| way(&one.title, &one.name, Answer::Variable(one.clone())));
    let (question, hint, begins) = if found.variables.is_empty() {
        ("Paste your API key", "It shows as dots, and goes only to the provider it belongs to", Vec::new())
    } else {
        ("Which key?", "or paste another one. It shows as dots.", whose::begins())
    };
    let all = "Anthropic, OpenAI, OpenRouter, DeepSeek, Google, Moonshot, Z.ai and others";
    Page::new(question, ways).takes_a_key(None, hint, begins).after_another([all.into()])
}

/// `likely` are those whose keys begin like the pasted one. Without any, all are asked for.
pub fn whose_key(likely: &[&str], length: usize) -> Page {
    let title = |id: &str| whose::all().find(|one| one.id == id).map(|one| one.title().to_owned());
    let provider = |id: &str| Some(way(&title(id)?, "", Answer::Provider(id.into())));
    let (question, mut ways): (_, Vec<_>) = if likely.is_empty() {
        let ways = whose::all().filter_map(|one| provider(&one.id)).collect();
        (format!("Whose key is this? It has {length} characters."), ways)
    } else {
        let ways = likely.iter().filter_map(|id| provider(id)).collect();
        (format!("Whose key is this? Several begin like it. It has {length} characters."), ways)
    };
    ways.push(way("Another one", "", Answer::OtherProvider));
    let sent = "The key goes only to the provider you choose.";
    Page::new(question, ways).that_starts_at_the_end().after_another([sent.into()])
}

pub fn which_model(title: &str, models: &[String]) -> Page {
    let ways = models.iter().map(|id| way(id, "", Answer::Model(id.clone())));
    Page::new(format!("Which model of {title}? /model changes it at any time."), ways).after_another([])
}

/// Nothing to choose: it goes on by itself.
pub fn waiting(question: impl Into<String>, hints: &[&str]) -> Page {
    Page::new(question, []).after_another(hints.iter().map(|hint| (*hint).to_owned()))
}

/// The same three ways for a script, each with the line to type.
pub fn for_a_script(found: &Found) -> String {
    let own = match (&found.saved, found.variables.first()) {
        (Some(id), _) => format!("blinkcode -p \"…\" --model {id}:MODEL   (its key is saved)"),
        (None, Some(one)) => {
            format!("blinkcode -p \"…\" --model {}:MODEL   ({} is set)", one.provider, one.name)
        }
        (None, None) => {
            "OPENROUTER_API_KEY=… blinkcode -p \"…\" --model openrouter:deepseek/deepseek-v4.1-flash".into()
        }
    };
    let local = match found.local.first() {
        Some(one) => {
            let model = one.models.first().map_or("MODEL", String::as_str);
            format!("blinkcode -p \"…\" --model {}:{model}", one.provider)
        }
        None => format!("{START_OLLAMA}, then: blinkcode -p \"…\" --model ollama:qwen3.5"),
    };
    format!(
        "You are not signed in, and no other model is chosen. There are three ways:\n  \
         With Blink, on a paid plan:  blinkcode login\n  \
         With your own key:           {own}\n  \
         On this computer:            {local}"
    )
}
