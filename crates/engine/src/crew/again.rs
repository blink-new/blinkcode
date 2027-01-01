//! Agents and commands of an earlier program: what became of them, and going on with an agent.

use std::sync::Arc;

use blinkcode_protocol::EventBody;
use tokio_util::sync::CancellationToken;

use super::Order;
use crate::{
    EarlierAgent, EarlierCommand,
    agent::from_program,
    host::{AgentHost, Input},
};

/// It remembers its commands, and nothing of them is left.
const ANEW: &str = "The program was started anew since you worked last. A command that you had running in the background \
                    ended with it.";

impl AgentHost {
    /// Makes an agent of an earlier program again: the same kind with the same rights, on its
    /// model, and with all it had read and said.
    pub(super) fn revive(
        self: &Arc<Self>,
        earlier: &EarlierAgent,
        words: &str,
        stop: CancellationToken,
    ) -> Result<String, String> {
        let EarlierAgent { id, model, .. } = earlier;
        let new = "Start a new one and tell it what it needs.";
        // It was started apart on purpose, so it never goes on in the project. Its copy had rules and
        // an undo of its own, which are not here any more.
        if let Some(folder) = &earlier.folder {
            let folder_now =
                if folder.is_dir() { "Its work is still there." } else { "That folder is gone." };
            return Err(format!(
                "Agent {id} worked in a copy of the project, {}, and can't go on. {folder_now} {new}",
                folder.display()
            ));
        }
        let kind = earlier.kind.as_deref().ok_or_else(|| {
            format!("Agent {id} is from an older version, which didn't note what kind it was. {new}")
        })?;
        let known = self.shared.crew.definition(Some(kind));
        let kind = known.map_err(|_| format!("Agent {id} was of the kind {kind}, which is gone. {new}"))?;
        if kind.continues {
            return Err(format!("Agent {id} had a copy of the conversation as it was then. {new}"));
        }
        let messages = self.shared.parts.log.conversation_of(id);
        let messages =
            messages.ok_or_else(|| format!("What agent {id} did can't be read any more. {new}"))?;
        let order = Order {
            kind: kind.clone(),
            prompt: format!("{words}\n\n{}", from_program(ANEW)),
            title: format!("{id}, continued"),
            model: Some(model.clone()),
            place: None,
            opening: None,
            tools: Vec::new(),
            heard: None,
            skill: None,
            shows: Vec::new(),
            last_word: None,
            takes_along: false,
            counted: true,
            stop,
        };
        self.enlist_as(order, Some((id.clone(), messages)))
    }

    /// Agents that were at work when the last program ended. Nothing of them runs any more, and
    /// both the person and the model have to know.
    pub(crate) fn tell_cut_off(&self, crew: &[EarlierAgent]) {
        let cut_off: Vec<&EarlierAgent> = crew.iter().filter(|agent| !agent.is_done).collect();
        for agent in &cut_off {
            let summary = "It was cut off when the program ended.".to_owned();
            self.emit(EventBody::AgentFinished {
                id: agent.id.clone(),
                ok: false,
                summary,
                cut_off: false,
                stopped: true,
            });
        }
        if !cut_off.is_empty() {
            let names = |are_apart: bool| {
                let some = cut_off.iter().filter(|agent| agent.folder.is_some() == are_apart);
                let names = some.map(|agent| match &agent.folder {
                    Some(folder) => format!("{} ({}, in {})", agent.id, agent.name, folder.display()),
                    None => format!("{} ({})", agent.id, agent.name),
                });
                names.collect::<Vec<_>>().join(", ")
            };
            let mut text = String::from("When the program ended, agents were at work and were cut off.");
            let (here, apart) = (names(false), names(true));
            if !here.is_empty() {
                text.push_str(&format!(
                    " In the project: {here}. What they had changed is there. To go on with one, call Task with \
                     `resume` set to its id; it remembers its work."
                ));
            }
            if !apart.is_empty() {
                text.push_str(&format!(
                    " In copies of the project: {apart}. What they had changed is only in those folders, and they \
                     can't go on."
                ));
            }
            self.deliver(Input::Aside(text));
        }
    }
}

/// Commands that ran in the background when the last program ended, for the person. What was left running
/// on purpose was said then.
pub(crate) fn ended_with_the_program(commands: &[EarlierCommand]) -> Option<String> {
    let names = named(commands, false)?;
    Some(format!("These background commands ended with the program: {names}."))
}

/// The same for the model. The conversation still tells it that it hears of their end.
pub(crate) fn nobody_watches(commands: &[EarlierCommand]) -> Option<String> {
    let ended = named(commands, false).map(|names| {
        format!(
            "The program ended while commands ran in the background, and they ended with it: {names}. Nothing of them \
             runs any more, so don't wait for them. Start again what is still needed."
        )
    });
    let goes_on = named(commands, true).map(|names| {
        format!(
            "These background commands may still run, but nobody watches them any more: {names}. You are not told when \
             they end, and BashOutput and KillShell don't know them."
        )
    });
    let all: Vec<String> = ended.into_iter().chain(goes_on).collect();
    (!all.is_empty()).then(|| all.join("\n"))
}

fn named(commands: &[EarlierCommand], goes_on: bool) -> Option<String> {
    let some = commands.iter().filter(|command| command.goes_on == goes_on);
    let names: Vec<_> = some.map(|command| format!("{} (`{}`)", command.id, command.title)).collect();
    (!names.is_empty()).then(|| names.join(", "))
}
