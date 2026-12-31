//! That credits of the plan pay is said once in the life of an installation. `/usage` always has it.

use std::fs::File;

use blinkcode_config::Paths;
use blinkcode_protocol::EventBody;

/// How the service explained its prices with each call. Versions up to 0.1.2 kept that in the session.
const ITS_WORDS: &str = "Plan credits paid for this";

/// The line for the first call that credits paid for, on this computer and ever. `more` is where the numbers
/// are. Only for what happens now: a session that is shown again has nothing new to say.
pub fn first_time(body: &EventBody, more: &str) -> Option<String> {
    let EventBody::UsageUpdated { cost: Some(cost), .. } = body else { return None };
    cost.paid?;
    let told = Paths::from_env().ok()?.data.join("told-plan-credits");
    File::create_new(told).ok().map(|_| format!("Paid from your plan credits · {more}"))
}

/// Whether an earlier version wrote the long explanation down here.
pub fn is_old_explanation(body: &EventBody) -> bool {
    matches!(body, EventBody::Notice { text } if text.starts_with(ITS_WORDS))
}
