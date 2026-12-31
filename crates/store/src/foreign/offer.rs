//! Which session of another agent is worth asking about when the program starts in a folder.

use std::{collections::BTreeMap, path::Path};

use serde::{Deserialize, Serialize};

use super::{ForeignSession, ForeignSummary, Homes};
use crate::{Result, Store, StoreError, fsio, project, session::Lock};

/// An older one is history, and asking about it would only be in the way.
const RECENT_MS: u64 = 7 * 24 * 60 * 60 * 1000;
/// Sessions looked at before giving up. The newest ones may be empty, or of a folder inside.
const LISTED: usize = 50;
const LOOKED_AT: usize = 8;
/// So that the file of answers can't grow for ever.
const ANSWERS: usize = 1000;

/// What the person said about sessions they were offered.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Answers {
    #[serde(default)]
    sessions: BTreeMap<String, Answer>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Answer {
    at: u64,
    /// It was taken over when it was last used then. Absent, the person started fresh, and
    /// isn't asked about it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    taken: Option<u64>,
}

impl ForeignSession {
    /// Names it among the sessions of all agents.
    pub fn key(&self) -> String {
        format!("{}/{}", self.agent.id(), self.id)
    }
}

impl Store {
    /// The unfinished work another agent left in this folder, if there is any: the last session
    /// in which something was done, when it is recent, was cut off, and the person hasn't
    /// answered about it.
    pub fn unfinished_elsewhere(
        &self,
        homes: &Homes,
        folder: &Path,
    ) -> Option<(ForeignSession, ForeignSummary)> {
        let homes = Homes { scratch: homes.scratch.clone().or(Some(self.scratch())), ..homes.clone() };
        let now = fsio::now_ms();
        let real = |path: &Path| project::real(path).unwrap_or_else(|_| path.to_owned());
        let here = real(folder);
        // The other agent may have written down the path with a link in it, or without.
        let mut sessions = homes.sessions(Some(&here), LISTED);
        if folder != here {
            let known: Vec<String> = sessions.iter().map(ForeignSession::key).collect();
            let more = homes.sessions(Some(folder), LISTED).into_iter();
            sessions.extend(more.filter(|session| !known.contains(&session.key())));
            sessions.sort_by_key(|session| std::cmp::Reverse(session.used_at));
        }
        // Only of this very folder: in a home folder everything else is below it.
        let sessions = sessions.into_iter();
        let sessions = sessions.filter(|session| session.cwd.as_deref().map(real).as_ref() == Some(&here));
        for session in sessions.take(LOOKED_AT) {
            if now.saturating_sub(session.used_at) > RECENT_MS {
                return None;
            }
            // One that can't be read says nothing about the others.
            let Ok(summary) = homes.summary(&session) else { continue };
            // Without an answer there is only a prompt, which may be "go on" in a session that hit
            // the same limit again. The one before it says more.
            if summary.answers == 0 {
                continue;
            }
            let answer = self.answers().sessions.get(&session.key()).copied();
            let is_new = answer.is_none_or(|a| a.taken.is_some_and(|then| then < session.used_at));
            return (summary.stopped.unfinished() && is_new).then_some((session, summary));
        }
        None
    }

    /// The person starts fresh: this session isn't offered again.
    pub fn decline(&self, session: &ForeignSession) -> Result<()> {
        self.answer(session, None)
    }

    /// The person goes on with it here. It is offered again only when it went on over there.
    pub fn taken_over(&self, session: &ForeignSession) -> Result<()> {
        self.answer(session, Some(session.used_at))
    }

    fn answers_file(&self) -> std::path::PathBuf {
        self.data().join("takeovers.json")
    }

    /// A damaged file counts as empty: then the person is asked once more.
    fn answers(&self) -> Answers {
        let read = || {
            let file = fsio::open_ours(&self.answers_file(), fsio::private_file().read(true)).ok()?;
            serde_json::from_reader(std::io::Read::take(file, 4 << 20)).ok()
        };
        read().unwrap_or_default()
    }

    fn answer(&self, session: &ForeignSession, taken: Option<u64>) -> Result<()> {
        let path = self.answers_file();
        fsio::private_dir(self.data()).map_err(StoreError::io(self.data()))?;
        let _alone = Lock::wait(&self.data().join(".takeovers.lock"))?;
        let mut answers = self.answers();
        answers.sessions.insert(session.key(), Answer { at: fsio::now_ms(), taken });
        while answers.sessions.len() > ANSWERS {
            let oldest = answers.sessions.iter().min_by_key(|(_, answer)| answer.at);
            let Some(oldest) = oldest.map(|(key, _)| key.clone()) else { break };
            answers.sessions.remove(&oldest);
        }
        let text = serde_json::to_vec(&answers).map_err(|e| StoreError::io(&path)(e.into()))?;
        fsio::replace(&path, &text).map_err(StoreError::io(&path))
    }
}
