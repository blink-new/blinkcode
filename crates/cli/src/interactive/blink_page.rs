//! Blink's own page in `/connect`: whose sign-in it is, what is left, and the models with their
//! prices. All of it is asked now. What can't be asked is said to be missing, never guessed.

use blinkcode_account::{ChosenKey, NextStep, Standing, open_browser};
use blinkcode_models::{Client, ClientOptions, Endpoint, ModelInfo, short_names};
use blinkcode_net::Net;
use blinkcode_tui::{Entry, Page};

use super::connecting::entry;
use crate::{account::Here, models};

pub async fn page(here: &Here, chosen: &ChosenKey) -> Page {
    let mut endpoint = Endpoint::blink().with_key(chosen.key.clone());
    endpoint.base_url = here.account.hosts().ai("").to_string().trim_end_matches('/').to_owned();
    let net = Net::new(blinkcode_net::Settings::from_env());
    // Without a place to keep it there is no list from yesterday, either.
    let client = Client::new(endpoint, net, ClientOptions::default());
    let (standing, listed) = tokio::join!(here.account.standing(&chosen.key), client.refresh_models());
    let mut words = Vec::new();
    let mut entries = Vec::new();
    let step = match &standing {
        Ok(standing) => {
            words.push(whose(standing));
            standing.next_step(here.account.hosts())
        }
        Err(error) => {
            words.push(format!("Your plan and your balance could not be asked, so none is shown. {error}"));
            None
        }
    };
    if matches!(step, Some(NextStep::ChoosePlan { .. })) {
        words.push(
            "It is on the Free plan, and a Free account can't use Blink's models yet. A key of your own, or a \
             model on this computer, works at once."
                .into(),
        );
        entries.push(entry("Works at once", "Use a key of your own", "", "open"));
        entries.extend(on_this_computer().await);
        entries.push(entry("On a paid plan", "See the plans", "opens the browser", "page"));
    } else {
        if let Some(step) = &step {
            words.push(step.to_string());
            if step.page().is_some() {
                entries.push(entry("", "Open that page", "opens the browser", "page"));
            }
        }
        match listed {
            Ok(_) => entries.extend(of(&client)),
            Err(error) => words.push(format!("The models and their prices could not be asked. {error}")),
        }
    }
    entries.push(entry("This account", "Sign in again, or as somebody else", "", "again"));
    entries.push(entry("This account", "Back to all providers", "", "open"));
    Page::List { title: "Blink".into(), words: words.join(" "), entries, takes_text: false }
}

/// `Signed in to Acme. $21.80 and 74.5 plan credits are left.`
fn whose(standing: &Standing) -> String {
    let place = standing.workspace.as_ref().map_or("this workspace", |workspace| workspace.name.as_str());
    let mut words = format!("Signed in to {place}.");
    if standing.key.is_free {
        return words;
    }
    if let Some(credits) = &standing.credits {
        words.push_str(&format!(" {} and {} are left.", credits.balance, credits.plan_credits));
    }
    if let Some(left) = standing.key.limit_remaining {
        words.push_str(&format!(" This key may still spend {left}."));
    }
    words
}

async fn on_this_computer() -> Vec<Entry> {
    let net = Net::new(blinkcode_net::Settings::from_env());
    let running = Client::find_local(&net, &ClientOptions::default()).await;
    let row = |client: &Client| {
        let endpoint = client.endpoint();
        let detail = format!("runs here, {} models", client.catalog().list().len());
        entry("Works at once", endpoint.title(), &detail, &format!("to {}", endpoint.id))
    };
    running.iter().map(row).collect()
}

/// Those that were tested here stand first, then the newest.
fn of(client: &Client) -> Vec<Entry> {
    let mut all: Vec<ModelInfo> = client.catalog().list().iter().map(|model| (**model).clone()).collect();
    all.retain(|model| model.tools != Some(false) && !model.is_retired(std::time::SystemTime::now()));
    all.sort_by_key(|model| std::cmp::Reverse(model.released));
    let is_tested = |model: &ModelInfo| short_names().any(|(_, full)| full == model.id);
    let (tested, others): (Vec<_>, Vec<_>) = all.into_iter().partition(is_tested);
    let row = |group: &'static str| {
        move |model: ModelInfo| {
            let facts = [models::window(&model), models::price(&model)];
            let detail = model.unavailable.clone().unwrap_or_else(|| {
                let facts: Vec<String> = facts.into_iter().flatten().collect();
                facts.join("   ")
            });
            entry(group, &model.id, &detail, &format!("blink-model {}", model.id))
        }
    };
    tested.into_iter().map(row("Tested here")).chain(others.into_iter().map(row("All models"))).collect()
}

/// Opens the page for what is missing. Its address is text as well: over SSH nothing opens.
pub async fn open_page(here: &Here, chosen: &ChosenKey) -> Page {
    let step = match here.account.standing(&chosen.key).await {
        Ok(standing) => standing.next_step(here.account.hosts()),
        Err(error) => error.next_step(here.account.hosts(), chosen.workspace_id.as_deref()),
    };
    let words = match step.as_ref().and_then(NextStep::page) {
        Some(page) if open_browser(page, &here.environment) => format!("The page should open now: {page}"),
        Some(page) => format!("Open this address: {page}"),
        None => "Nothing is missing any more.".into(),
    };
    Page::List {
        title: "Blink".into(),
        words,
        entries: vec![
            entry("", "Look again", "after you are done there", "blink"),
            entry("", "Back to all providers", "", "open"),
        ],
        takes_text: false,
    }
}
