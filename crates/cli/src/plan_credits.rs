//! The service explains with each call that plan credits paid for it. Once is enough.

use std::fs::File;

use blinkcode_config::Paths;

/// How the service begins the explanation.
const ITS_WORDS: &str = "Plan credits paid for this";

/// The notice as a person sees it. `None` when this computer was told already. `more` is where the
/// rest can be read.
pub fn once(notice: &str, more: &str) -> Option<String> {
    if !notice.starts_with(ITS_WORDS) {
        return Some(notice.to_owned());
    }
    let told = Paths::from_env().ok()?.data.join("told-plan-credits");
    File::create_new(told).ok().map(|_| format!("Paid from your plan credits · {more}"))
}
