//! What the first screen says and which answers it takes. How that looks is not decided here.

use super::whose;

/// One question with its answers. Everything is plain text, in the order it is read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    /// What went wrong with the last answer.
    pub trouble: Option<String>,
    pub question: String,
    pub ways: Vec<Way>,
    pub hints: Vec<String>,
    /// A key can be pasted here.
    pub takes_a_key: bool,
    /// Esc goes to the page before, and else leaves the program.
    pub has_a_page_before: bool,
    /// Nothing is marked until the person marks it, so an Enter that was meant for something else
    /// takes nothing.
    pub starts_unmarked: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Way {
    pub name: String,
    pub about: String,
    pub answer: Answer,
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

pub const START_OLLAMA: &str = "ollama run qwen3.5";
const PASTE: &str = "You can also paste a key right here. It is never shown.";

fn way(name: &str, about: impl Into<String>, answer: Answer) -> Way {
    Way { name: name.into(), about: about.into(), answer }
}

pub fn ways(found: &Found, trouble: Option<String>) -> Page {
    let (question, first) = match &found.free {
        None => (
            "Where should the models come from? You can change it at any time.".to_owned(),
            way("Sign in with Blink", "DeepSeek, GLM, Kimi, Claude, GPT; on a paid plan", Answer::SignIn),
        ),
        Some(who) => (
            format!("{who} The Free plan has no models yet."),
            way("See the paid plans", "opens blink.new, and this goes on by itself", Answer::SeePlans),
        ),
    };
    let own = match &found.variables[..] {
        [] => "Anthropic, OpenAI, OpenRouter, DeepSeek, others".into(),
        [one] => format!("{} is set, for {}", one.name, one.title),
        [one, others @ ..] => format!("{} and {} more are set", one.name, others.len()),
    };
    let local = match &found.local[..] {
        [] if found.has_ollama => format!("start one: {START_OLLAMA}"),
        [] => "Ollama or LM Studio, when one is running".into(),
        [one, ..] => match &one.models[..] {
            [] => format!("{} is running", one.title),
            [model] => format!("{} has {model}", one.title),
            [model, more @ ..] => format!("{} has {model} and {} more", one.title, more.len()),
        },
    };
    Page {
        trouble,
        question,
        ways: vec![
            first,
            way("Use my own key", own, Answer::OwnKey),
            way("A model on this computer", local, Answer::Local),
        ],
        hints: vec![PASTE.into()],
        takes_a_key: true,
        has_a_page_before: false,
        starts_unmarked: false,
    }
}

/// Some keys are there already, or none is.
pub fn own_key(found: &Found) -> Page {
    let ready = found.variables.iter();
    let ways = ready.map(|one| way(&one.title, &one.name, Answer::Variable(one.clone()))).collect::<Vec<_>>();
    let question = if ways.is_empty() {
        "Paste your key. It is not shown, and goes only to whom it belongs."
    } else {
        "Which key? You can also paste another one."
    };
    Page {
        question: question.into(),
        ways,
        hints: vec!["Anthropic, OpenAI, OpenRouter, DeepSeek, Google, Moonshot, Z.ai and others.".into()],
        takes_a_key: true,
        has_a_page_before: true,
        ..Page::default()
    }
}

/// `likely` are those whose keys begin like the pasted one. Without any, all are asked for.
pub fn whose_key(likely: &[&str], length: usize) -> Page {
    let title = |id: &str| whose::all().find(|one| one.id == id).map(|one| one.title().to_owned());
    let provider = |id: &str| Some(way(&title(id)?, "", Answer::Provider(id.into())));
    let (question, ways) = if likely.is_empty() {
        let ways = whose::all().filter_map(|one| provider(&one.id)).collect();
        (format!("Whose key is this? It has {length} characters and is not shown."), ways)
    } else {
        let mut ways: Vec<Way> = likely.iter().filter_map(|id| provider(id)).collect();
        ways.push(way("Another one", "", Answer::OtherProvider));
        (format!("Whose key is this? Several begin like it. It has {length} characters."), ways)
    };
    Page {
        question,
        ways,
        hints: vec!["It is sent only to the one you choose, once, to see whether it works.".into()],
        has_a_page_before: true,
        // The key can't be taken back, and Enter often follows a paste.
        starts_unmarked: true,
        ..Page::default()
    }
}

pub fn which_model(title: &str, models: &[String]) -> Page {
    Page {
        question: format!("Which model of {title}? /model changes it at any time."),
        ways: models.iter().map(|id| way(id, "", Answer::Model(id.clone()))).collect(),
        has_a_page_before: true,
        ..Page::default()
    }
}

/// Nothing to choose: it goes on by itself.
pub fn waiting(question: impl Into<String>, hints: &[&str]) -> Page {
    let hints = hints.iter().map(|hint| (*hint).to_owned()).collect();
    Page { question: question.into(), hints, has_a_page_before: true, ..Page::default() }
}

/// The same three ways for a script, each with the line to type.
pub fn for_a_script(found: &Found) -> String {
    let own = match found.variables.first() {
        Some(one) => format!("blinkcode -p \"…\" --model {}:MODEL   ({} is set)", one.provider, one.name),
        None => {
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
