//! Many agents at once spend much at once. The person hears how many and at what price before
//! any of them starts.

use std::sync::atomic::Ordering;

use blinkcode_api::SessionHost;
use blinkcode_protocol::{Question, QuestionOption};

use super::TASK;
use crate::{calls::Plan, host::AgentHost, lock, meter::dollars};

const YES: &str = "Start them";
/// Names of agents in the question.
const NAMED: usize = 5;

impl AgentHost {
    /// Asks once when an answer starts more agents than the person wants to run without being
    /// asked. After a no, as many start as are allowed anyway, and the model hears why the
    /// others don't.
    pub(crate) async fn ask_about_many(&self, plans: &mut [Plan]) {
        let crew = &self.shared.crew;
        let Some(limit) = crew.limits.ask_above else { return };
        let mut new: Vec<&mut Plan> = plans.iter_mut().filter(|plan| starts_agent(plan)).collect();
        let busy = lock(&crew.members).values().filter(|member| member.busy && member.counted).count();
        let all = busy + new.len();
        if new.is_empty() || all <= limit.max(crew.approved.load(Ordering::Relaxed)) {
            return;
        }
        let why = if let Some(why) = self.shared.parts.permissions.refuses_questions() {
            format!("Running more than {limit} agents at once needs approval, and {why}.")
        } else if self.shared.is_attended() {
            // One question at a time, whoever starts them. The one before may have settled it.
            let _turn = crew.question.lock().await;
            if all <= crew.approved.load(Ordering::Relaxed) || self.agree_to(&new, all, limit).await {
                crew.approved.fetch_max(all, Ordering::Relaxed);
                return;
            }
            format!("This session is limited to {limit} agents at a time.")
        } else {
            format!("Running more than {limit} agents at once needs approval, and this run can't ask for it.")
        };
        for plan in new.iter_mut().skip(limit.saturating_sub(busy)) {
            **plan = Plan::Refused(format!(
                "{why} This agent didn't start, so do its work yourself or start it when another finishes."
            ));
        }
    }

    async fn agree_to(&self, new: &[&mut Plan], all: usize, limit: usize) -> bool {
        let titles: Vec<&str> = new.iter().filter_map(|plan| about(plan)).collect();
        let mut names = titles.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
        if titles.len() > NAMED {
            names.push_str(&format!(" and {} more", titles.len() - NAMED));
        }
        let question = Question {
            question: format!("Let {all} agents work at the same time? {names}. {}", self.price_of(new)),
            header: "Agents".into(),
            options: vec![
                QuestionOption { label: YES.into(), description: format!("Run all {all} at once") },
                QuestionOption {
                    label: format!("At most {limit}"),
                    description: "Save the rest for later or let the main agent handle them".into(),
                },
            ],
            multi_select: false,
        };
        self.ask(vec![question])
            .await
            .is_ok_and(|answers| answers.first().is_some_and(|answer| answer == YES))
    }

    /// From what agents of this session have cost, or else the price of the model.
    fn price_of(&self, new: &[&mut Plan]) -> String {
        let paid: Vec<f64> = lock(&self.shared.crew.members)
            .values()
            .filter(|member| !member.busy && member.counted)
            .map(|member| member.host.purses.spent().usd)
            .filter(|usd| *usd > 0.0)
            .collect();
        if !paid.is_empty() {
            let each = paid.iter().sum::<f64>() / paid.len() as f64;
            let together = dollars(each * new.len() as f64);
            return format!(
                "Agents have averaged {} each so far. Estimated total for these agents: {together}.",
                dollars(each)
            );
        }
        let ours = lock(&self.wanted).model.clone();
        let model = new.first().and_then(|plan| {
            let Plan::Run(ready) = plan else { return None };
            let kind = self.shared.crew.definition(ready.input["subagent_type"].as_str()).ok()?;
            self.model_for(kind, ready.input["model"].as_str(), &ours).ok()
        });
        let model = model.unwrap_or(ours);
        match self.shared.parts.catalog.info(&model).price {
            Some(price) => format!(
                "Each uses {model} at ${} per million input tokens and ${} per million output tokens.",
                price.input, price.output
            ),
            None => format!("Each uses {model}. Its price is unknown."),
        }
    }
}

fn starts_agent(plan: &Plan) -> bool {
    matches!(plan, Plan::Run(ready) if ready.call.name == TASK && ready.input["resume"].as_str().is_none_or(str::is_empty))
}

fn about<'a>(plan: &'a &mut Plan) -> Option<&'a str> {
    match &**plan {
        Plan::Run(ready) => ready.input["description"].as_str(),
        _ => None,
    }
}
