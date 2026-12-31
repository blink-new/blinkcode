//! Fetches the company's rules where one of its files names an address for them.

use std::{thread, time::Duration};

use blinkcode_config::{FRESH, LARGEST_RULES, Paths, RulesAnswer, RulesToFetch, keep_rules, rules_to_fetch};
use blinkcode_net::{Net, Settings};

/// A start doesn't wait longer. The rules from before hold for a while.
const PATIENCE: Duration = Duration::from_secs(5);

/// Before anything reads the settings, and again every hour as long as the program runs.
pub fn keep_fresh() {
    let Ok(paths) = Paths::from_env() else { return };
    if fetch(&paths) {
        thread::spawn(move || {
            loop {
                thread::sleep(FRESH);
                fetch(&paths);
            }
        });
    }
}

/// False when no company names an address, which costs a look at its files and nothing else.
fn fetch(paths: &Paths) -> bool {
    let Some(due) = rules_to_fetch(paths) else { return false };
    if due.is_empty() {
        return true;
    }
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return true };
    let net = Net::new(Settings::from_env());
    runtime.block_on(async {
        for place in &due {
            let answer = tokio::time::timeout(PATIENCE, ask(&net, place)).await;
            let answer = answer
                .unwrap_or_else(|_| Err(format!("no answer within {} seconds", PATIENCE.as_secs())))
                .unwrap_or_else(RulesAnswer::Failed);
            // When it can't be kept, the settings say so when they are read.
            let _ = keep_rules(paths, &place.url, answer);
        }
    });
    // A name server that hangs must not hold up the start.
    runtime.shutdown_background();
    true
}

async fn ask(net: &Net, place: &RulesToFetch) -> Result<RulesAnswer, String> {
    let url = place.url.as_str();
    let http = net.client(url).await.map_err(|error| error.to_string())?;
    let mut request = http.get(url).header("accept", "application/json");
    if let Some(etag) = &place.etag {
        request = request.header("if-none-match", etag);
    }
    let mut response = request.send().await.map_err(|error| net.explain(url, &error).to_string())?;
    if response.status().as_u16() == 304 {
        return Ok(RulesAnswer::Same);
    }
    // Rules come from the address the company named, and from no other.
    if let Some(error) = net.redirected(&response) {
        return Err(error.to_string());
    }
    if !response.status().is_success() {
        return Err(format!("the answer was {}", response.status()));
    }
    let etag = response.headers().get("etag").and_then(|etag| etag.to_str().ok()).map(str::to_owned);
    let mut content = Vec::new();
    while let Some(piece) = response.chunk().await.map_err(|error| net.explain(url, &error).to_string())? {
        content.extend_from_slice(&piece);
        if content.len() > LARGEST_RULES {
            return Err("the answer is too long for rules".into());
        }
    }
    let content = String::from_utf8(content).map_err(|_| "the answer is no text".to_owned())?;
    Ok(RulesAnswer::New { content, etag })
}
