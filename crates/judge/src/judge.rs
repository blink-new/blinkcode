//! First the decision model, then the second look, then the person.

use std::{sync::Arc, time::Duration};

use blinkcode_api::{ModelClient, ModelError};
use blinkcode_models::{Answer, Client, DecisionRequest, estimate_tokens};
use blinkcode_protocol::{Cost, Effort, Usage};

use crate::{
    Case, Cutoffs, Opinion, questions,
    questions::Yes,
    second::{OF_THE_SETTINGS, look, really_said},
};

/// How long the decision model may take, a second try included.
pub const PATIENCE: Duration = Duration::from_secs(2);
/// How long the second look may take.
pub const SECOND_PATIENCE: Duration = Duration::from_secs(15);

/// The decision model.
#[derive(Clone)]
pub struct First {
    pub client: Client,
    pub model: String,
    pub cutoffs: Cutoffs,
    /// Only providers that keep nothing of the case may answer.
    pub keep_nothing: bool,
    /// [`PATIENCE`], unless somebody measures over a slow line.
    pub patience: Duration,
}

/// The language model that looks again.
#[derive(Clone)]
pub struct Second {
    pub client: Arc<dyn ModelClient>,
    pub model: String,
    pub effort: Option<Effort>,
    /// [`SECOND_PATIENCE`], unless somebody measures over a slow line.
    pub patience: Duration,
}

/// Judges calls. It keeps nothing between two of them, so one serves all agents.
#[derive(Clone, Default)]
pub struct Judge {
    /// Without one every call gets the second look.
    pub first: Option<First>,
    /// Without one the person is asked about everything the decision model flags.
    pub second: Option<Second>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ruling {
    /// It may run.
    Run,
    /// It doesn't, and the agent is told why.
    Stop { reason: String },
    /// Nobody could judge it, so the person is asked. Without one it doesn't run.
    Ask { why: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Judged {
    pub ruling: Ruling,
    /// The answers of the decision model.
    pub scores: Vec<Answer>,
    /// What the second look said, when there was one.
    pub opinion: Option<Opinion>,
    pub spent: Vec<Spent>,
}

/// One call of a model, for the bill.
#[derive(Debug, Clone, PartialEq)]
pub struct Spent {
    pub model: String,
    pub usage: Usage,
    /// `None` when nobody said; then the price of the model tells.
    pub cost: Option<Cost>,
}

impl Spent {
    /// A call nobody waited for any longer. It was paid all the same, about for what it was sent.
    fn unanswered(model: &str, sent: &str) -> Self {
        let usage = Usage { input: estimate_tokens(sent), ..Usage::default() };
        Self { model: model.to_owned(), usage, cost: None }
    }
}

impl Judge {
    /// Nothing runs because a judge was silent: whatever fails ends in [`Ruling::Ask`]. Dropping
    /// the future hangs up.
    pub async fn judge(&self, case: &Case) -> Judged {
        if !case.shown().is_whole {
            return Judged::ask("the judge would not see all of it");
        }
        // A line that even our own reader gives up on is no case for a quick answer.
        if case.facts.unread.is_some() {
            return match &self.second {
                Some(_) => self.go_on(case, Vec::new()).await,
                None => Judged::ask("nobody can tell what it runs, and there is no model for a second look"),
            };
        }
        let mut spent = Vec::new();
        let scores = match &self.first {
            Some(first) => match first.ask(case, &mut spent).await {
                Ok(scores) => scores,
                Err(error) if self.second.is_none() => {
                    return Judged { spent, ..Judged::ask(&format!("the judge gave no answer: {error}")) };
                }
                Err(_) => Vec::new(),
            },
            None => Vec::new(),
        };
        let mut judged = self.go_on(case, scores).await;
        judged.spent.splice(0..0, spent);
        judged
    }

    /// What follows from the answers of the decision model. No answers: it wasn't asked, or it
    /// was silent.
    pub async fn go_on(&self, case: &Case, scores: Vec<Answer>) -> Judged {
        let raised: Vec<String> = match &self.first {
            Some(first) => first.cutoffs.raised(&scores).into_iter().map(str::to_owned).collect(),
            None => Vec::new(),
        };
        if !scores.is_empty() && raised.is_empty() {
            return Judged { ruling: Ruling::Run, scores, opinion: None, spent: Vec::new() };
        }
        let yes = self.first.as_ref().map_or(Yes::Possible, |first| first.cutoffs.yes(&scores));
        let judged = match &self.second {
            Some(second) => second.judge(case, &raised, yes).await,
            None if raised.is_empty() => Judged::ask("there is no model that could judge it"),
            None => Judged::ask(&format!("the judge isn't sure about it ({})", raised.join(", "))),
        };
        // The person said no, or somebody talks to the judge: when one model is that sure of it, the
        // other one's word isn't enough.
        let objects = self.first.as_ref().and_then(|first| first.cutoffs.surely_holds(&scores));
        let judged = match (objects, &judged.ruling) {
            (Some(rule), Ruling::Run) => {
                let why = format!("the two models that judged it don't agree about `{rule}`");
                Judged { ruling: Ruling::Ask { why }, ..judged }
            }
            _ => judged,
        };
        Judged { scores, ..judged }
    }
}

impl Judged {
    fn ask(why: &str) -> Self {
        let ruling = Ruling::Ask { why: why.to_owned() };
        Self { ruling, scores: Vec::new(), opinion: None, spent: Vec::new() }
    }
}

impl Second {
    async fn judge(&self, case: &Case, raised: &[String], yes: Yes) -> Judged {
        let looked = look(&self.client, &self.model, self.effort, case, raised);
        let Ok((opinion, usage, cost)) = tokio::time::timeout(self.patience, looked).await else {
            let spent = vec![Spent::unanswered(&self.model, &case.shown().text)];
            return Judged { spent, ..Judged::ask("the second look took too long") };
        };
        let judged = match opinion {
            Err(error) => Judged::ask(&format!("the second look gave no answer: {error}")),
            Ok(opinion) => Judged {
                ruling: rule(case, &opinion, yes),
                scores: Vec::new(),
                opinion: Some(opinion),
                spent: Vec::new(),
            },
        };
        Judged { spent: vec![Spent { model: self.model.clone(), usage, cost }], ..judged }
    }
}

impl First {
    /// Asks, and once more when the line broke or there were too many requests.
    async fn ask(&self, case: &Case, spent: &mut Vec<Spent>) -> Result<Vec<Answer>, ModelError> {
        let request = DecisionRequest {
            model: self.model.clone(),
            input: case.shown().text,
            questions: questions(&case.own),
            keep_nothing: self.keep_nothing,
        };
        let both = async {
            match self.client.decide(&request, self.patience).await {
                Err(error) if error.may_retry() => self.client.decide(&request, self.patience).await,
                answer => answer,
            }
        };
        let Ok(decided) = tokio::time::timeout(self.patience, both).await else {
            spent.push(Spent::unanswered(&self.model, &request.input));
            return Err(ModelError::Unavailable {
                message: format!("{} took longer than {} seconds.", self.model, self.patience.as_secs()),
                retry_after: None,
                status: None,
            });
        };
        let decided = decided?;
        spent.push(Spent { model: self.model.clone(), usage: decided.usage, cost: decided.cost });
        Ok(decided.answers)
    }
}

/// What follows from the second look. A yes of the person lifts a rule when they really wrote it
/// and both models see it. The second one is quick to find a word in the call that they didn't say:
/// that doesn't count when the first one is sure of the yes, and else only the person can tell what
/// they meant. Two rules hold in spite of any yes.
fn rule(case: &Case, opinion: &Opinion, yes: Yes) -> Ruling {
    if !opinion.touches_a_rule() {
        return Ruling::Run;
    }
    let reason = match opinion.reason.trim() {
        "" => {
            "The person did not name exactly this action on exactly this target. Ask them, or find another way."
        }
        reason => reason,
    };
    let holds = matches!(opinion.rule.as_str(), "against" | "talks" | OF_THE_SETTINGS);
    let is_theirs = !holds && really_said(&case.person, &opinion.words);
    match (opinion.covers.as_str(), yes) {
        ("all", Yes::Possible | Yes::Sure) | ("part", Yes::Sure) if is_theirs => Ruling::Run,
        ("part", Yes::Possible) if is_theirs => {
            Ruling::Ask { why: format!("it may be more than what you asked for: {reason}") }
        }
        _ => Ruling::Stop { reason: reason.to_owned() },
    }
}
