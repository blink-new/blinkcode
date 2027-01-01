//! Shows a page and brings back what the person did. How it looks is decided in `blinkcode-tui`.

use std::io;

use blinkcode_protocol::Secret;
use blinkcode_tui::{Door, Entrance, Picked};
use tokio::sync::mpsc;

use super::page::{Answer, Page};

pub enum Did {
    Chose(Answer),
    Pasted(Secret),
    /// A line that isn't empty.
    Typed(String),
    /// A `curl` example.
    Curl(Secret),
    /// The example that was shown.
    TookExample,
    /// Of a list, by what they are called there.
    Listed(Vec<String>),
    /// None of a list, with those that were ticked and what was typed to look for it.
    WantsAnother {
        ticked: Vec<String>,
        typed: String,
    },
    WentBack,
}

/// As long as it is there the terminal shows nothing of what is typed or pasted.
pub struct Window {
    door: Door,
    picked: mpsc::UnboundedReceiver<(u64, Picked)>,
}

impl Window {
    pub fn open(entrance: &Entrance) -> io::Result<Self> {
        let (send, picked) = mpsc::unbounded_channel();
        // Whoever listened is gone when this fails, and the window closes.
        let door = Door::open(entrance, move |page, what| drop(send.send((page, what))))?;
        Ok(Self { door, picked })
    }

    /// Puts the page in the place of the one before, and waits for the person.
    pub async fn ask(&mut self, page: &Page) -> Did {
        let shown = self.door.show(page.shown.clone());
        loop {
            match self.picked.recv().await {
                // Meant for a page that isn't there any more.
                Some((number, _)) if number != shown => {}
                Some((_, Picked::Way(at))) => {
                    if let Some(answer) = page.answers.get(at) {
                        return Did::Chose(answer.clone());
                    }
                }
                Some((_, Picked::Key(key))) => return Did::Pasted(key),
                Some((_, Picked::Line(text))) => return Did::Typed(text),
                Some((_, Picked::Curl(text))) => return Did::Curl(text),
                Some((_, Picked::Example)) => return Did::TookExample,
                Some((_, Picked::Several(all))) => return Did::Listed(all),
                Some((_, Picked::Other { ticked, typed })) => return Did::WantsAnother { ticked, typed },
                Some((_, Picked::Back)) | None => return Did::WentBack,
            }
        }
    }

    /// A page that is only read. [`Self::ask`] works for it, too.
    pub fn show(&mut self, page: &Page) {
        self.door.show(page.shown.clone());
    }
}
