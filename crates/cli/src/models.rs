//! `blinkcode models`: what `--model` takes here, with what fits and what it costs.

use blinkcode_account::NoKey;
use blinkcode_models::{ASKS_BEHIND, ModelInfo, Rates};
use serde_json::json;

use crate::{account, exit::Exit, headless::args::RunArgs, out, session::offered::offered};

#[derive(clap::Args)]
pub struct Arguments {
    /// For scripts: one JSON object
    #[arg(long)]
    json: bool,
}

pub fn run(arguments: &Arguments, usual: &RunArgs) -> Exit {
    account::run(|here| async move {
        let all = offered(usual, &here.config, |_| {}).await;
        let problems: Vec<&str> = all.iter().filter_map(|one| one.problem.as_deref()).collect();
        let models = || all.iter().flat_map(|one| one.models.iter().map(move |model| (one, model)));
        if arguments.json {
            let list: Vec<_> = models()
                .map(|(one, (id, model))| {
                    json!({
                        "model": id, "provider": one.provider, "name": model.name,
                        "context_window": model.context_window, "likely_context_window": model.likely_window, "max_output_tokens": model.max_output,
                        "local": one.is_local,
                        "price": model.prices.as_ref().filter(|_| !(one.is_local && is_free(model))).map(|prices| json!({
                            "input": prices.base.input, "cached_input": prices.base.cache_read,
                            "output": prices.base.output,
                        })),
                    })
                })
                .collect();
            out::line(&json!({"models": list, "problems": problems}).to_string());
        } else {
            let widest =
                models().filter_map(|(_, (_, model))| window(model)).map(|window| window.len()).max();
            let widest = widest.unwrap_or_default().max(5);
            let width = models().map(|(_, (id, _))| id.chars().count()).max().unwrap_or_default();
            for (one, (id, model)) in models() {
                let window = window(model).unwrap_or_else(|| "?".into());
                let price = price_or_place(model, one.is_local).unwrap_or_else(|| "no price".into());
                out::line(&format!("{id:<width$}  {window:>widest$}  {price}"));
            }
            for one in all.iter().filter(|one| one.asks_behind && !one.models.is_empty()) {
                out::note(&format!("`zeroRetention` with {}: {ASKS_BEHIND}.", one.provider));
            }
            for problem in &problems {
                out::note(problem);
            }
        }
        let some = models().next().is_some();
        if some && !arguments.json {
            out::note("Window in tokens, price in dollars for a million tokens. Use one with --model.");
        } else if !some && problems.is_empty() {
            out::error(&NoKey::SignedOut.to_string());
            return Ok(Exit::SignIn);
        }
        Ok(if some { Exit::Done } else { Exit::Unavailable })
    })
}

pub fn is_free(model: &ModelInfo) -> bool {
    model.prices.as_ref().is_none_or(|prices| prices.base == Rates::default())
}

/// `200k` or `1M`, and `about 1M` where only Blink's list says it, for a model of the same name.
pub fn window(model: &ModelInfo) -> Option<String> {
    let in_short = |window: u64| match window {
        1_000_000.. => format!("{}M", window / 1_000_000),
        _ => format!("{}k", window / 1_000),
    };
    let likely = || Some(format!("about {}", in_short(model.likely_window?)));
    model.context_window.map(in_short).or_else(likely)
}

/// The price, or `local` for a model on this computer, which has none.
pub fn price_or_place(model: &ModelInfo, is_local: bool) -> Option<String> {
    if is_local && is_free(model) { Some("local".to_owned()) } else { price(model) }
}

/// `$0.25 in, $1.00 out`, for a million tokens each.
fn price(model: &ModelInfo) -> Option<String> {
    let prices = model.prices.as_ref()?;
    Some(format!("${:.2} in, ${:.2} out", prices.base.input, prices.base.output))
}
