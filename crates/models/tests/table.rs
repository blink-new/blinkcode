//! The table of model families in `docs/models.md` is made from the profiles.

use blinkcode_models::{Catalog, EditForm, Endpoint, Format, Profile, Temperature};

const PAGE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/models.md");
const HEAD: &str = "| Family | Tried with | Protocol | Edits with | Your temperature | Effort | Longest answer | Makes room at | Words of its own |";
/// One of each family, the newest of the gateway's list where it has one.
const MODELS: [&str; 10] = [
    "deepseek/deepseek-v4.1-flash-1214",
    "moonshotai/kimi-k3.2-flash",
    "zai/glm-5.4",
    "alibaba/qwen4-max",
    "minimax/minimax-m4",
    "anthropic/claude-opus-5.6",
    "openai/gpt-6.2-sol",
    "openai/gpt-oss-120b",
    "google/gemini-4-neon",
    "mistral/devstral-2",
];

fn row(model: &str) -> String {
    let profile = Profile::of(model);
    let known = Catalog::new("blink", None).get(model);
    let form = match Endpoint::blink().format_for(&profile.formats) {
        Format::Chat => "Chat Completions",
        Format::Responses => "Responses",
        Format::Messages => "Messages",
    };
    let edit = match profile.edit {
        EditForm::Replace => "Edit",
        EditForm::Patch => "apply_patch",
    };
    let temperature = if profile.temperature == Temperature::Send { "used" } else { "fixed by its maker" };
    let efforts = known.efforts.clone().unwrap_or(profile.effort.values);
    let efforts = if efforts.is_empty() { "none".to_owned() } else { efforts.join(" ") };
    let longest = match (profile.output_tokens.map(u64::from), known.max_output) {
        (Some(wanted), Some(most)) => Some(wanted.min(most)),
        (wanted, most) => wanted.or(most),
    };
    let longest = longest.map_or("up to the provider".to_owned(), with_commas);
    let room = profile.compact_at.map_or("90% of its window".to_owned(), with_commas);
    let words = profile.prompt.as_deref().unwrap_or("none");
    format!(
        "| {} | `{model}` | {form} | `{edit}` | {temperature} | {efforts} | {longest} | {room} | {words} |",
        profile.family
    )
}

fn with_commas(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// F-0381. `UPDATE_TABLE=1` writes it again.
#[test]
#[allow(clippy::unwrap_used)]
fn the_table_of_families_is_current() {
    let page = std::fs::read_to_string(PAGE).unwrap().replace("\r\n", "\n");
    let (before, rest) = page.split_once("<!-- made by the test `table` -->\n").unwrap();
    let (_, after) = rest.split_once("<!-- end -->").unwrap();
    let rows: Vec<String> = MODELS.iter().map(|model| row(model)).collect();
    let line = format!("|{}", "---|".repeat(HEAD.matches('|').count() - 1));
    let new = format!(
        "{before}<!-- made by the test `table` -->\n{HEAD}\n{line}\n{}\n<!-- end -->{after}",
        rows.join("\n")
    );
    if std::env::var_os("UPDATE_TABLE").is_some() {
        std::fs::write(PAGE, &new).unwrap();
        return;
    }
    assert!(page == new, "docs/models.md is old: run this test with UPDATE_TABLE=1");
}
