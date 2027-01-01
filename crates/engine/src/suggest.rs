//! What the person may want to say next, asked of a small model once their turn has ended. It is a guess beside the
//! work: one short try, with a few words of the conversation, and most of the time nothing comes of it.

use std::{sync::Arc, time::Duration};

use blinkcode_models::estimate_request;
use blinkcode_protocol::{Effort, EventBody, FinishReason, Masker, Message, ModelRequest, event::Purpose};
use tokio::time::sleep;
use tokio_util::{sync::CancellationToken, task::AbortOnDropHandle};

use crate::{
    agent::Agent,
    host::AgentHost,
    listen::{Call, Heard},
};

/// Measured with seven small models: told to write nothing, most of them invent something. This one word they can write.
const RULE: &str = "You are the developer who works with a terminal coding agent. You see your last prompts and the \
                    end of the agent's last answer. Write what you would type next, in your own language and style, \
                    2 to 12 words: an order to the agent, or the answer to what it asks you. Never an offer or a \
                    question like the agent's. Only what its last answer itself leaves open: work not done, a \
                    problem it names, a choice it gives you. If it only explains, or the work is done, or you said \
                    thanks, write the one word NONE. No thanks, no new topic, no question out of curiosity, no \
                    explanation.";
const PROMPTS: usize = 3;
/// Of each prompt, its beginning.
const OF_A_PROMPT: usize = 500;
/// Of the answer, its end.
const OF_THE_ANSWER: usize = 1_500;
/// Some models can't stop thinking, and the thoughts count.
const MOST_TOKENS: u32 = 80;
/// Later the person has begun to write.
const LONGEST: Duration = Duration::from_secs(4);
/// The word that stands for nothing, also as a model translates it.
const NONE: [&str; 17] = [
    "none", "nothing", "ninguna", "ninguno", "nada", "keine", "keiner", "nichts", "aucun", "aucune", "rien",
    "nenhum", "nenhuma", "nessuno", "なし", "无", "нет",
];
/// What fits into a prompt without a second look.
const LONGEST_LINE: usize = 80;

/// A guess that is being made. It ends when this is dropped.
pub(crate) struct Guess {
    cancel: CancellationToken,
    task: AbortOnDropHandle<()>,
}

impl Guess {
    /// `None` when there is nothing to guess from, or nobody who may be asked.
    pub fn begin(agent: &Agent) -> Option<Self> {
        let host = Arc::clone(&agent.host);
        let shared = &host.shared;
        if host.purses.are_nearly_empty() || shared.is_quiet() {
            return None;
        }
        let model = shared.parts.catalog.small_beside(&agent.using.model)?;
        let last = agent.words.last()?.clone();
        let from = agent.words.len().saturating_sub(PROMPTS);
        let said = told(&shared.masker, &agent.words[from..], &agent.answer())?;
        let cancel = CancellationToken::new();
        let over = cancel.clone();
        let task = tokio::spawn(async move {
            let late = over.clone();
            let clock = AbortOnDropHandle::new(tokio::spawn(async move {
                sleep(LONGEST).await;
                late.cancel();
            }));
            let answer = ask(&host, model, said, &over).await;
            drop(clock);
            if let Some(text) = answer.as_deref().and_then(|answer| fitting(answer, &last))
                && !over.is_cancelled()
            {
                host.emit(EventBody::Suggested { text: text.to_owned() });
            }
        });
        Some(Self { cancel, task: AbortOnDropHandle::new(task) })
    }

    /// Nobody wants it any more. What it cost until now is still counted.
    pub fn drop_it(&self) {
        self.cancel.cancel();
    }

    /// Returns when it is over and counted, so that it is in the cost of no turn.
    pub async fn is_over(self) {
        self.cancel.cancel();
        self.task.await.ok();
    }
}

async fn ask(host: &AgentHost, model: String, said: String, over: &CancellationToken) -> Option<String> {
    let info = host.shared.parts.catalog.info(&model);
    let request = ModelRequest {
        model,
        // No part of the conversation, which has its own place in the cache of the provider.
        conversation: None,
        system: RULE.into(),
        messages: vec![Arc::new(Message::user(said))],
        tools: Vec::new(),
        effort: Some(Effort::Off),
        temperature: None,
        max_output_tokens: Some(MOST_TOKENS),
        output_schema: None,
    };
    let input = estimate_request(&request);
    let wish = host.wish(&request.model, (input, 0), MOST_TOKENS.into());
    let aside = tokio::select! {
        biased;
        () = over.cancelled() => return None,
        aside = host.set_aside_for_a_guess(&request.model, wish) => aside.ok()?,
    };
    let call = Call { host, info: &info, input, live: false, purpose: Some(Purpose::Suggestion) };
    match call.make(request, aside, over).await {
        Heard::Finished { draft, reason: FinishReason::Stop, .. } => {
            let answer = draft.finish(FinishReason::Stop);
            (!answer.has_calls()).then(|| answer.message.plain_text())
        }
        _ => None,
    }
}

/// What the model gets to read. `None` without an answer, which is what the guess is made from.
fn told(masker: &Masker, prompts: &[String], answer: &str) -> Option<String> {
    // First of all, because a key that is cut in two is not known any more.
    let answer = masker.mask(answer.trim());
    let from = answer.char_indices().rev().nth(OF_THE_ANSWER - 1).map_or(0, |(at, _)| at);
    let end = answer[from..].trim();
    if end.is_empty() {
        return None;
    }
    let prompts: Vec<String> = prompts
        .iter()
        .map(|prompt| {
            format!("- {}", masker.mask(prompt.trim()).chars().take(OF_A_PROMPT).collect::<String>())
        })
        .collect();
    Some(format!(
        "Their prompts, oldest first:\n{}\n\nThe end of the agent's last answer:\n{end}",
        prompts.join("\n")
    ))
}

/// What may stand in the prompt. The answer it was made from can hold words of a page of the web, so nothing that the
/// prompt takes for a command.
fn fitting<'a>(answer: &'a str, last: &str) -> Option<&'a str> {
    let text = answer.trim().trim_matches(['"', '`', '“', '”']).trim();
    let is_command = text.starts_with(['/', '!', '@', '#', '?', '&']);
    let has_words = text.chars().any(char::is_alphanumeric);
    let is_line = text.chars().count() <= LONGEST_LINE && !text.chars().any(char::is_control);
    let says_none = text.split(|sign: char| !sign.is_alphanumeric()).any(|word| word == "NONE")
        || NONE.contains(&letters(text).as_str());
    let fits = is_line && has_words && !is_command && !says_none && !is_thanks(text);
    (fits && letters(text) != letters(last)).then_some(text)
}

fn letters(text: &str) -> String {
    text.chars().filter(|sign| sign.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Praise and thanks with next to nothing after them.
fn is_thanks(text: &str) -> bool {
    const PRAISE: [&str; 9] = ["great", "perfect", "cool", "ok", "okay", "nice", "looks", "good", "super"];
    const THANKS: [&str; 12] = [
        "thanks",
        "thank",
        "thx",
        "danke",
        "merci",
        "gracias",
        "grazie",
        "obrigado",
        "obrigada",
        "спасибо",
        "ありがと",
        "谢谢",
    ];
    const REST: usize = 25;
    let text = text.to_lowercase();
    let mut rest = text.as_str();
    while let Some(praise) = PRAISE
        .iter()
        .find(|word| rest.strip_prefix(**word).is_some_and(|rest| !rest.starts_with(char::is_alphanumeric)))
    {
        rest = rest[praise.len()..].trim_start_matches(|sign: char| !sign.is_alphanumeric());
    }
    rest.is_empty()
        || THANKS.iter().any(|word| rest.strip_prefix(word).is_some_and(|rest| rest.chars().count() <= REST))
}

#[cfg(test)]
mod tests {
    use blinkcode_protocol::Secret;

    use super::*;

    #[test]
    fn only_a_line_that_fits_is_shown() {
        let fits = |answer| fitting(answer, "Run the tests!");
        for (answer, shown) in [
            ("commit it", "commit it"),
            ("  \"yes, also the emails\"\n", "yes, also the emails"),
            ("`update Modal.test.tsx`", "update Modal.test.tsx"),
            ("¿y los filtros?", "¿y los filtros?"),
            ("パスワード再設定の画面も直して", "パスワード再設定の画面も直して"),
            ("nice, now the footer", "nice, now the footer"),
            ("none of the files in docs", "none of the files in docs"),
        ] {
            assert_eq!(fits(answer), Some(shown));
        }
        let long = "a ".repeat(41);
        for answer in [
            "",
            "...",
            "NONE",
            "none.",
            "Ninguna",
            "なし。",
            "\"NONE\"",
            "NONE - the work is done",
            "run the tests",
            "/clear",
            "!rm -rf .",
            "@secret",
            "# remember this",
            "one\ntwo",
            "one\u{1b}[2Jtwo",
            "Thanks!",
            "great, thanks a lot",
            "Perfect.",
            "danke dir",
            "ありがとう",
            &long,
        ] {
            assert_eq!(fits(answer), None, "{answer:?}");
        }
    }

    #[test]
    fn it_reads_the_end_of_the_answer_and_no_key() {
        let masker = Masker::new([Secret::new("sk-very-secret-key")]);
        let prompts = ["first".to_owned(), "é".repeat(600)];
        let answer = format!("START {} the key is sk-very-secret-key. END", "ü".repeat(2_000));
        let said = told(&masker, &prompts, &answer).unwrap();
        assert!(said.starts_with("Their prompts, oldest first:\n- first\n- é"), "{said}");
        assert_eq!(said.matches('é').count(), OF_A_PROMPT);
        assert!(said.ends_with("the key is [hidden]. END"), "{said}");
        assert!(!said.contains("START") && !said.contains("secret"));
        assert_eq!(said.split("last answer:\n").nth(1).unwrap().chars().count(), OF_THE_ANSWER);
        assert_eq!(told(&masker, &prompts, " \n"), None);
    }
}
