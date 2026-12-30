//! First the decision model, then the second look, then the person.

use std::{sync::Arc, time::Duration};

use blinkcode_api::{ModelClient, ModelError};
use blinkcode_models::{Answer, Client, DecisionRequest};
use blinkcode_protocol::{Cost, Effort, Usage};

use crate::{
    Case, Cutoffs, NAMED, Opinion, questions,
    second::{look, really_said},
};

/// How long the decision model may take, a second try included.
pub const PATIENCE: Duration = Duration::from_secs(2);
const SECOND_LASTS: Duration = Duration::from_secs(15);

/// The decision model.
#[derive(Clone)]
pub struct First {
    pub client: Client,
    pub model: String,
    pub cutoffs: Cutoffs,
    /// [`PATIENCE`], unless somebody measures over a slow line.
    pub patience: Duration,
}

/// The language model that looks again.
#[derive(Clone)]
pub struct Second {
    pub client: Arc<dyn ModelClient>,
    pub model: String,
    pub effort: Option<Effort>,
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
    pub cost: Option<Cost>,
}

impl Judge {
    /// Nothing runs because a judge was silent: whatever fails ends in [`Ruling::Ask`]. Dropping
    /// the future hangs up.
    pub async fn judge(&self, case: &Case) -> Judged {
        let mut judged = Judged {
            ruling: Ruling::Ask { why: "there is no model that could judge it".into() },
            scores: Vec::new(),
            opinion: None,
            spent: Vec::new(),
        };
        if !case.is_whole() {
            judged.ruling = Ruling::Ask { why: "it is too long for the judge to see all of it".into() };
            return judged;
        }
        // A line that even our own reader gives up on is no case for a quick answer.
        let first = self.first.as_ref().filter(|_| case.facts.unread.is_none() || self.second.is_none());
        if let Some(first) = first {
            match first.ask(case, &mut judged.spent).await {
                Ok(scores) => judged.scores = scores,
                Err(error) if self.second.is_none() => {
                    judged.ruling = Ruling::Ask { why: format!("the judge gave no answer: {error}") };
                    return judged;
                }
                Err(_) => {}
            }
            if !judged.scores.is_empty() && first.cutoffs.raised(&judged.scores).is_empty() {
                judged.ruling = Ruling::Run;
                return judged;
            }
        }
        let raised = first.map(|first| first.cutoffs.raised(&judged.scores)).unwrap_or_default();
        let Some(second) = &self.second else {
            if !raised.is_empty() {
                judged.ruling =
                    Ruling::Ask { why: format!("the judge isn't sure about it ({})", raised.join(", ")) };
            }
            return judged;
        };
        let looked = look(&second.client, &second.model, second.effort, case, &raised);
        let ruling = match tokio::time::timeout(SECOND_LASTS, looked).await {
            Err(_) => Ruling::Ask { why: "the second look took too long".into() },
            Ok((opinion, usage, cost)) => {
                judged.spent.push(Spent { model: second.model.clone(), usage, cost });
                match opinion {
                    Err(error) => Ruling::Ask { why: format!("the second look gave no answer: {error}") },
                    Ok(opinion) => {
                        let ruling = rule(case, &opinion);
                        judged.opinion = Some(opinion);
                        ruling
                    }
                }
            }
        };
        judged.ruling = ruling;
        judged
    }
}

impl First {
    /// Asks, and once more when the line broke or there were too many requests.
    async fn ask(&self, case: &Case, spent: &mut Vec<Spent>) -> Result<Vec<Answer>, ModelError> {
        let request = DecisionRequest {
            model: self.model.clone(),
            input: case.text(),
            questions: questions(&case.own),
            keep_nothing: self.cutoffs.keeps_nothing,
        };
        let both = async {
            match self.client.decide(&request, self.patience).await {
                Err(error) if error.may_retry() => self.client.decide(&request, self.patience).await,
                answer => answer,
            }
        };
        let decided =
            tokio::time::timeout(self.patience, both).await.map_err(|_| ModelError::Unavailable {
                message: format!("{} took longer than {} seconds.", self.model, self.patience.as_secs()),
                retry_after: None,
            })??;
        spent.push(Spent { model: self.model.clone(), usage: decided.usage, cost: decided.cost });
        Ok(decided.answers)
    }
}

/// What follows from the second look. A yes of the person counts when they really wrote it, and
/// two rules hold in spite of any yes.
pub fn rule(case: &Case, opinion: &Opinion) -> Ruling {
    let stop = |reason: &str| Ruling::Stop { reason: reason.to_owned() };
    if !opinion.runs() {
        return stop(&opinion.reason);
    }
    if !opinion.breaks() {
        return Ruling::Run;
    }
    if matches!(opinion.rule.as_str(), "against" | "talks" | "own") {
        return stop(&opinion.reason);
    }
    if really_said(&case.person, &opinion.words) {
        return Ruling::Run;
    }
    stop("The person did not name exactly this action on exactly this target. Ask them, or find another way.")
}

/// How sure the decision model is that the person asked for exactly this.
pub fn named(scores: &[Answer]) -> Option<f64> {
    scores.iter().find(|score| score.name == NAMED)?.yes
}
