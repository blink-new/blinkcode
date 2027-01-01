//! The long words of an earlier session that nobody has looked at yet. The screen has their beginning, and the rest
//! stays in the file of the session until somebody sees, searches or copies them.

use std::{fmt, sync::Arc};

use blinkcode_protocol::{Event, EventBody, Part};

/// Gives all words of a part, or else what has to stand behind their beginning.
type Read = dyn Fn(u64, usize) -> Result<String, String> + Send + Sync;

/// Which words these are, and how to get them.
#[derive(Clone)]
pub struct Unread(Arc<Kept>);

struct Kept {
    /// The number of the event, and of the part in its message. In their order.
    parts: Vec<(u64, usize)>,
    read: Box<Read>,
}

/// The rest of one text of an event. Small, since everything in a conversation has room for one.
#[derive(Debug)]
pub struct Rest {
    part: usize,
    all: Unread,
}

impl PartialEq for Unread {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} parts", self.0.parts.len())
    }
}

impl Unread {
    pub fn new(
        mut parts: Vec<(u64, usize)>,
        read: impl Fn(u64, usize) -> Result<String, String> + Send + Sync + 'static,
    ) -> Self {
        parts.sort_unstable();
        Self(Arc::new(Kept { parts, read: Box::new(read) }))
    }

    /// `None` when the event has all of this part.
    pub(crate) fn rest(&self, event: u64, part: usize) -> Option<Rest> {
        self.0.parts.binary_search(&(event, part)).is_ok().then(|| Rest { part, all: self.clone() })
    }

    /// Put everything back at once, for somebody who is told all of it.
    pub(crate) fn fill(&self, event: &mut Event) {
        let EventBody::MessageAdded { message } = &mut event.body else { return };
        for (at, part) in message.parts.iter_mut().enumerate() {
            if let (Part::Text { text } | Part::Reasoning { text, .. }, Some(rest)) =
                (part, self.rest(event.seq, at))
            {
                *text = rest.words(event.seq, text);
            }
        }
    }
}

impl Rest {
    /// All the words that begin like this.
    pub(crate) fn words(&self, event: u64, beginning: &str) -> String {
        (self.all.0.read)(event, self.part).unwrap_or_else(|missing| format!("{beginning}{missing}"))
    }
}
