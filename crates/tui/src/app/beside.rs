//! Questions beside the work: `/btw` and its answers. They are on a page of their own, for neither becomes a part of the
//! conversation.

use super::*;
use crate::{
    format,
    markdown::Document,
    page::{Did, Sheet},
    style::ACCENT,
    text::wrap,
};

/// Rows of a long question over its answer.
const MOST_OF_A_QUESTION: usize = 3;
const NOTHING_YET: &str = "Ask something beside the work, as in /btw why is this file here?";

#[derive(Debug)]
pub(super) struct Beside {
    question: String,
    asked_at: u64,
    /// The answer, or why there is none.
    answer: Option<(String, bool)>,
}

/// One of them on the page.
#[derive(Debug)]
pub struct Aside {
    at: usize,
    /// Its answer, once that is there.
    answer: Option<Document>,
}

impl App {
    /// The answer comes while the work goes on. Without a question it is the last one again.
    pub(super) fn ask_beside(&mut self, question: String) {
        if question.trim().is_empty() {
            match self.beside.len().checked_sub(1) {
                Some(last) => self.show_beside(last),
                None => self.say(NOTHING_YET),
            }
        } else if self.transcript_of(None).has_not_begun() {
            // It would be answered from a conversation that isn't there.
            self.say("There is no conversation yet, so send it as a prompt");
        } else {
            self.commands.push(Command::Beside { question: question.clone() });
            self.beside.push(Beside { question, asked_at: self.now, answer: None });
            self.show_beside(self.beside.len() - 1);
        }
    }

    fn show_beside(&mut self, at: usize) {
        let answer = self.beside.get(at).and_then(|beside| beside.answer.as_ref());
        let answer = answer.map(|(words, _)| Document::new(words));
        // Each one is read from its beginning.
        self.page = None;
        self.open_page(Page::new("Beside the work", About::Beside(Box::new(Aside { at, answer }))));
    }

    pub(super) fn beside_answered(&mut self, question: &str, answer: String, is_error: bool) {
        let waits = |beside: &Beside| beside.answer.is_none() && beside.question == question;
        let Some(at) = self.beside.iter().position(waits) else {
            // From an earlier run of this session.
            let (question, asked_at) = (question.to_owned(), self.now);
            return self.beside.push(Beside { question, asked_at, answer: Some((answer, is_error)) });
        };
        self.beside[at].answer = Some((answer, is_error));
        let shown = match self.page.as_ref().map(|page| &page.about) {
            Some(About::Beside(aside)) => Some(aside.at),
            _ => None,
        };
        if shown == Some(at) {
            self.show_beside(at);
        } else {
            self.say("Your question beside the work has its answer    /btw shows it");
        }
    }

    pub(super) fn beside_sheet(&self, aside: &mut Aside, width: usize) -> Sheet {
        let Some(beside) = self.beside.get(aside.at) else { return Sheet::default() };
        let (mut rows, none) = (Vec::new(), Line::default());
        for line in text::prose(beside.question.trim()).lines() {
            wrap(&Line::new(line, TEXT.bold()), width, &none, &none, &mut rows);
        }
        // People came for the answer, and know what they asked.
        if rows.len() > MOST_OF_A_QUESTION {
            rows.truncate(MOST_OF_A_QUESTION);
            let last = rows.pop().map(|row| text::shorten(&row.text, width.saturating_sub(2)).into_owned());
            let last = last.unwrap_or_default();
            rows.push(Line::new(&format!("{} …", last.trim_end_matches([' ', '…'])), TEXT.bold()));
        }
        rows.push(Line::default());
        match (&mut aside.answer, &beside.answer) {
            (Some(document), _) => {
                document.height(width);
                rows.extend(document.drawn().cloned());
            }
            _ => {
                let mut line = Line::new("Thinking", ACCENT.bold());
                let since = self.now.saturating_sub(beside.asked_at);
                line.push(&format!("    {}", format::elapsed(since)), SOFT);
                rows.push(line);
            }
        }
        let count = self.beside.len();
        let is_answered = beside.answer.as_ref().is_some_and(|(_, is_error)| !is_error);
        Sheet {
            rows,
            aside: match count {
                1 => "not part of the conversation".to_owned(),
                count => format!("{} of {count}", aside.at + 1),
            },
            beside: if count > 1 { "other questions" } else { "" },
            keys: if is_answered { vec![('c', "copy")] } else { Vec::new() },
            moves: beside.answer.is_none(),
            ..Sheet::default()
        }
    }

    pub(super) fn beside_does(&mut self, did: Did) {
        let Some(Page { about: About::Beside(aside), .. }) = &self.page else { return };
        let at = aside.at;
        match did {
            Did::Key('c', _) => {
                let answer = self.beside.get(at).and_then(|beside| beside.answer.clone());
                let copy = |(text, _)| Effect::Copy { text, what: "the answer".to_owned() };
                self.effects.extend(answer.map(copy));
            }
            Did::Beside(to) => {
                let next = match to {
                    transcript::Direction::Up => at.checked_sub(1),
                    transcript::Direction::Down => Some(at + 1).filter(|next| *next < self.beside.len()),
                };
                next.into_iter().for_each(|next| self.show_beside(next));
            }
            _ => {}
        }
    }
}
