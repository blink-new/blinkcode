//! A session while it is put together. It starts as one that has nothing and may do nothing, and
//! every part of the program adds its own from a file of its own.

use std::sync::Arc;

use blinkcode_engine::{
    Compaction, Limits, Parts, PermissionCheck, Permissions, RetryPolicy, ReviewOptions, ReviewWhen,
    SessionOptions, Verdict,
};
use blinkcode_models::Client;
use blinkcode_protocol::{Effort, Masker, RuleScope};
use blinkcode_tools::ToolOptions;
use serde_json::{Value, json};

use super::{
    Failure, Ground, around, extensions, facts, failed,
    files::{ProjectFiles, change_limits, clean_in_background},
    parts::{Log, Models},
    prompt, rules, secrets, servers, stand_ins, start, tools,
    walls::Held,
};

/// What the parts add to.
pub struct Draft {
    pub parts: Parts,
    pub options: SessionOptions,
    /// For the tools, which are made of it when all have added to it.
    pub tools: ToolOptions,
    /// What this session has at hand, as the first line of stream-json output.
    pub start: Value,
    pub handles: Handles,
}

/// What a screen can look at and change while the session runs.
pub struct Handles {
    /// For what depends on the model of the moment, such as the effort it really works at.
    pub client: Client,
    /// What somebody chose for this session, if anybody did.
    pub effort: Option<Effort>,
    /// The MCP servers. `None` when there are none.
    pub servers: Option<crate::servers::Servers>,
    /// What holds the commands. Asking waits for the trial of the sandbox.
    pub held_by: Option<Box<dyn FnOnce() -> Held + Send>>,
}

/// The parts of a session, in the order in which they build on each other. A new one is a file of
/// its own with a function `add`, and one line here.
pub async fn add_all(ground: &Ground<'_>, draft: &mut Draft) -> Result<(), Failure> {
    stand_ins::add(ground, draft).await;
    secrets::add(ground, draft);
    servers::add(ground, draft);
    rules::add(ground, draft);
    tools::add(ground, draft);
    facts::add(ground, draft);
    extensions::add(ground, draft)?;
    prompt::add(ground, draft)?;
    around::add(ground, draft);
    // Last, because it tells what all others brought.
    start::add(ground, draft);
    Ok(())
}

impl Draft {
    pub fn new(ground: &Ground<'_>) -> Result<Self, Failure> {
        let (settings, provider, saved) = (ground.config.settings(), &ground.provider, &ground.saved);
        let client = provider.client.clone();
        let journal = saved
            .store
            .journal(&saved.writer, ground.roots.clone(), change_limits(&settings.sessions))
            .map_err(failed)?;
        clean_in_background(&saved.store, &settings.sessions);
        let parts = Parts::new(
            Arc::new(client.clone()),
            Arc::new(Models {
                client: client.clone(),
                settings: settings.models.clone(),
                has_own_share: settings.compaction.at_percent.is_some(),
                config: Arc::new(ground.config.clone()),
                provider: provider.name.clone(),
            }),
            Arc::new(ground.trial.runner()),
            Arc::new(ProjectFiles {
                journal,
                session: saved.writer.clone(),
                root: ground.config.project().root.clone(),
            }),
            Arc::new(NothingYet),
            Arc::new(Log(saved.writer.clone())),
        );
        let mut options =
            SessionOptions::new(ground.session_id(), ground.cwd.clone(), provider.model.clone());
        // Only what somebody chose for this session. The rest depends on the model, which can change.
        let effort = ground.cli.effort.and(settings.effort);
        options.effort = effort;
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
        options.masker = Masker::new(provider.key.clone());
        options.version = env!("CARGO_PKG_VERSION").into();
        options.resume = saved.resume.clone();
        options.review = review(ground);
        options.reviewer = settings.review.model.clone();
        Ok(Self {
            parts,
            options,
            tools: ToolOptions::new(&ground.outputs),
            start: json!({}),
            handles: Handles { client, effort, servers: None, held_by: None },
        })
    }
}

/// The person's choice, else what a measurement says about the model.
fn review(ground: &Ground<'_>) -> Option<ReviewOptions> {
    use blinkcode_config::ReviewWhen as Chosen;
    let settings = &ground.config.settings().review;
    let by_profile = if ground.profile().review { Chosen::Large } else { Chosen::Never };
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

    fn remember(&self, _: &str, _: RuleScope) -> Result<(), String> {
        Err("the rules of this session are missing".into())
    }
}
