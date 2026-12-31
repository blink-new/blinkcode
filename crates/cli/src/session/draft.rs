//! A session while it is put together. It starts as one that has nothing and may do nothing, and
//! every part of the program adds its own from a file of its own.

use std::sync::Arc;

use blinkcode_engine::{
    Compaction, Limits, Parts, PermissionCheck, Permissions, ReviewOptions, SessionOptions, Verdict,
};
use blinkcode_protocol::{Masker, RuleScope};
use blinkcode_tools::ToolOptions;
use serde_json::{Value, json};

use super::{
    Failure, Ground, around, before, extensions, facts, failed,
    files::{ProjectFiles, change_limits, clean_in_background},
    parts::{Log, Models},
    prompt, rules, servers, stand_ins, start, tools,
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
#[derive(Default)]
pub struct Handles {
    /// The MCP servers. `None` when there are none.
    #[allow(dead_code, reason = "the view of the screen is its first user")]
    pub servers: Option<crate::servers::Servers>,
}

/// The parts of a session, in the order in which they build on each other. A new one is a file of
/// its own with a function `add`, and one line here.
pub async fn add_all(ground: &Ground<'_>, draft: &mut Draft) -> Result<(), Failure> {
    stand_ins::add(ground, draft).await;
    servers::add(ground, draft);
    rules::add(ground, draft);
    tools::add(ground, draft);
    facts::add(ground, draft);
    extensions::add(ground, draft)?;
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
        let client = provider.client.clone();
        let journal = saved
            .store
            .journal(&saved.writer, ground.roots.clone(), change_limits(&settings.sessions))
            .map_err(failed)?;
        clean_in_background(&saved.store, &settings.sessions);
        let parts = Parts::new(
            Arc::new(client.clone()),
            Arc::new(Models { client, settings: settings.models.clone() }),
            Arc::new(ground.trial.runner()),
            Arc::new(ProjectFiles { journal, session: saved.writer.clone() }),
            Arc::new(NothingYet),
            Arc::new(Log(saved.writer.clone())),
        );
        let mut options =
            SessionOptions::new(ground.session_id(), ground.cwd.clone(), provider.model.clone());
        options.effort = effort(ground);
        options.provider = (provider.name != "blink").then(|| provider.name.clone());
        options.limits = Limits {
            turns: settings.budget.turn_steps.map(|steps| u32::try_from(steps).unwrap_or(u32::MAX)),
            usd: settings.budget.session_usd,
            tokens: ground.cli.max_tokens,
        };
        options.compaction = Compaction {
            auto: settings.compaction.auto.unwrap_or(true),
            at_percent: settings.compaction.at_percent,
            instructions: settings.compaction.instructions.clone(),
        };
        options.attended = ground.attended;
        options.masker = Masker::new(provider.key.clone());
        options.version = env!("CARGO_PKG_VERSION").into();
        options.resume = saved.resume.clone();
        let review = settings.review.auto.unwrap_or(ground.profile().review);
        options.review = review.then(|| ReviewOptions { model: settings.review.model.clone() });
        options.reviewer = settings.review.model.clone();
        Ok(Self {
            parts,
            options,
            tools: ToolOptions::new(&ground.outputs),
            start: json!({}),
            handles: Handles::default(),
        })
    }
}

fn effort(ground: &Ground<'_>) -> Option<blinkcode_protocol::Effort> {
    let settings = ground.config.settings();
    let before = ground.saved.before.as_ref().filter(|_| ground.cli.effort.is_none());
    let before = before.filter(|_| ground.cli.model.is_none()).and_then(|had| had.effort(&ground.config));
    if before.is_some() {
        return before;
    }
    let of_model = settings.models.get(&ground.provider.model).and_then(|own| own.effort);
    of_model.filter(|_| ground.cli.effort.is_none()).or(settings.effort).or(ground.profile().effort.default)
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
