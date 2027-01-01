//! What was spent in a period, read from the session files. No network, and nothing is estimated:
//! each model call counts once, with the price it was recorded with.

use std::collections::{BTreeMap, HashMap};

use blinkcode_config::Paths;
use blinkcode_protocol::{EventBody, Part, Role, Usage};
use blinkcode_store::{SessionReader, Store};
use blinkcode_tui::{
    format::{Receivers, Spent as Paid, records_who_paid},
    usage::Week,
};
use clap::ValueEnum;
use jiff::{Timestamp, ToSpan, ZonedDateTime, tz::TimeZone};
use serde_json::{Value, json};

use crate::{account::Failure, exit::Exit, out};

/// The part of a call that no tool asked for: an answer, or a summary of the conversation.
const NO_TOOL: &str = "(no tool)";

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum By {
    Day,
    Project,
    Model,
    Tool,
}

impl By {
    fn name(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Project => "project",
            Self::Model => "model",
            Self::Tool => "tool",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Sum {
    usage: Usage,
    usd: f64,
    /// Calls whose price nobody told. They are in the tokens and not in the dollars.
    without_price: u64,
    /// The credits of a plan that paid for a part of `usd`, and what was paid in dollars.
    credits: f64,
    in_dollars: f64,
    /// Worth so many dollars, and nobody wrote down who paid.
    unrecorded: f64,
    /// The balance paid a part beside the credits, and nobody told how much.
    has_rest: bool,
}

impl Sum {
    fn add(&mut self, other: &Self) {
        self.usage += other.usage;
        self.usd += other.usd;
        self.without_price += other.without_price;
        self.credits += other.credits;
        self.in_dollars += other.in_dollars;
        self.unrecorded += other.unrecorded;
        self.has_rest |= other.has_rest;
    }

    /// Equal parts that together are the whole again, to the last token.
    fn parts(&self, count: usize) -> Vec<Self> {
        let count = count.max(1) as u64;
        let part = |all: u64, at: u64| all / count + u64::from(at < all % count);
        let of = |at| Self {
            usage: Usage {
                input: part(self.usage.input, at),
                cache_read: part(self.usage.cache_read, at),
                cache_write: part(self.usage.cache_write, at),
                output: part(self.usage.output, at),
                reasoning: part(self.usage.reasoning, at),
            },
            usd: self.usd / count as f64,
            without_price: part(self.without_price, at),
            credits: self.credits / count as f64,
            in_dollars: self.in_dollars / count as f64,
            unrecorded: self.unrecorded / count as f64,
            has_rest: self.has_rest,
        };
        (0..count).map(of).collect()
    }

    fn paid(&self) -> Paid {
        Paid {
            usd: self.usd,
            has_unknown: self.without_price > 0 || self.has_rest,
            credits: self.credits,
            in_dollars: self.in_dollars,
            unrecorded: self.unrecorded,
        }
    }

    fn to_json(self) -> Value {
        json!({
            "usd": self.usd, "input_tokens": self.usage.input, "cached_input_tokens": self.usage.cache_read,
            "output_tokens": self.usage.output, "calls_without_price": self.without_price,
        })
    }
}

#[derive(Default)]
struct Spent {
    total: Sum,
    /// One for each [`By`].
    groups: [BTreeMap<String, Sum>; 4],
    /// Sessions that can't be read, or folders of them. Their part is missing, and that is said.
    unread: usize,
}

impl Spent {
    fn add(&mut self, by: By, key: &str, sum: &Sum) {
        self.groups[by as usize].entry(key.to_owned()).or_default().add(sum);
    }
}

/// Everything that was spent in so many whole days on this computer's clock, today included, with the first
/// day and the last.
fn collect(days: u32) -> Result<(Spent, ZonedDateTime, ZonedDateTime), Failure> {
    let zone = TimeZone::system();
    let today = ZonedDateTime::now().with_time_zone(zone.clone()).start_of_day()?;
    let first = today.checked_sub(i64::from(days.max(1) - 1).days())?.start_of_day()?;
    let since = u64::try_from(first.timestamp().as_millisecond()).unwrap_or_default();
    let store = Store::open(Paths::from_env()?.data)?;
    let mut spent = Spent::default();
    // Archiving or deleting a session doesn't give the money back.
    for session in store.changed_since(since)? {
        match session {
            Ok((project, reader)) => {
                let folder = store.project_path(&project);
                let folder =
                    folder.map_or_else(|| project.as_str().into(), |path| path.display().to_string());
                read(&reader, &folder, since, &zone, &mut spent)?;
            }
            Err(_) => spent.unread += 1,
        }
    }
    Ok((spent, first, today))
}

/// The last 7 days for `/usage`. `None` when nothing was spent in them, or nobody can tell.
pub fn week() -> Option<Week> {
    let (spent, first, _) = collect(7).ok()?;
    let total = &spent.total;
    if total.usage == Usage::default() {
        return None;
    }
    // Without any price the tokens say who used how much.
    let measure =
        |sum: &Sum| if total.usd > 0.0 { sum.usd } else { (sum.usage.input + sum.usage.output) as f64 };
    let days = (0..7).filter_map(|day| {
        let day = first.checked_add(day.days()).ok()?;
        let sum = spent.groups[By::Day as usize].get(&day.date().to_string());
        Some((day.strftime("%a").to_string(), sum.map_or(0.0, measure)))
    });
    let whole = measure(total).max(f64::MIN_POSITIVE);
    let models = spent.groups[By::Model as usize].iter();
    let mut models: Vec<_> = models.map(|(model, sum)| (model.clone(), measure(sum) / whole)).collect();
    models.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut paid = Receivers::default();
    spent.groups[By::Model as usize].iter().for_each(|(model, sum)| paid.add(model, sum.paid()));
    Some(Week { days: days.collect(), spent: paid, models })
}

pub fn run(days: u32, by: Option<By>, json: bool) -> Result<Exit, Failure> {
    let (spent, first, today) = collect(days)?;
    if json {
        let list = |by: By| {
            let rows = spent.groups[by as usize].iter().map(|(key, sum)| {
                let mut row = json!({by.name(): key});
                if let (Some(row), Value::Object(sum)) = (row.as_object_mut(), sum.to_json()) {
                    row.extend(sum);
                }
                row
            });
            rows.collect::<Vec<_>>()
        };
        let all = json!({
            "from": first.date().to_string(), "to": today.date().to_string(), "total": spent.total.to_json(),
            "by_day": list(By::Day), "by_project": list(By::Project), "by_model": list(By::Model),
            "by_tool": list(By::Tool), "sessions_not_read": spent.unread,
        });
        out::line(&all.to_string());
        return Ok(Exit::Done);
    }
    let mut rows: Vec<(&String, &Sum)> = spent.groups[by.unwrap_or(By::Day) as usize].iter().collect();
    if by.is_some_and(|by| by != By::Day) {
        rows.sort_by(|a, b| b.1.usd.total_cmp(&a.1.usd));
    }
    let total = "Total".to_owned();
    rows.push((&total, &spent.total));
    let width = rows.iter().map(|(key, _)| key.chars().count()).max().unwrap_or_default();
    for (key, sum) in rows {
        let Usage { input, output, .. } = sum.usage;
        out::line(&format!(
            "{key:<width$}  {:>9}  {input:>12} in  {output:>10} out",
            format!("${:.2}", sum.usd)
        ));
    }
    out::note(&format!(
        "Spent on this computer from {} to {}, in tokens and dollars.",
        first.date(),
        today.date()
    ));
    if spent.total.without_price > 0 {
        out::note(&format!(
            "Calls without a known price: {}. They are only in the tokens.",
            spent.total.without_price
        ));
    }
    if spent.unread > 0 {
        out::note(&format!("Sessions or folders that can't be read, and are missing here: {}", spent.unread));
    }
    Ok(Exit::Done)
}

/// A call belongs to the tools its answer asked for, in equal parts.
fn read(
    reader: &SessionReader,
    project: &str,
    since: u64,
    zone: &TimeZone,
    spent: &mut Spent,
) -> Result<(), Failure> {
    // The usage of a call comes just before its answer. Each agent has calls of its own.
    let mut waiting: HashMap<Option<String>, Sum> = HashMap::new();
    let first = reader.records(0..1)?;
    let is_recorded = !first.iter().any(|record| {
        matches!(record.known(), Some(EventBody::SessionStarted { version, .. }) if !records_who_paid(version))
    });
    for at in 0..reader.len() {
        use blinkcode_store::EventKind::{Message, Usage as Used};
        if !matches!(reader.kind(at), Some(Message | Used)) {
            continue;
        }
        for record in reader.records(at..at + 1)? {
            // What a copy took over was paid for in the first session.
            if record.seq <= reader.copied() || record.at < since {
                continue;
            }
            match record.known() {
                Some(EventBody::UsageUpdated { model, usage, cost, .. }) => {
                    let without_price = u64::from(cost.is_none());
                    let mut paid = Paid::default();
                    if is_recorded {
                        paid.add(*cost)
                    } else {
                        paid.add_unrecorded(*cost)
                    }
                    let Paid { usd, credits, in_dollars, unrecorded, has_unknown } = paid;
                    let has_rest = has_unknown && cost.is_some();
                    let usage = *usage;
                    let sum = Sum { usage, usd, without_price, credits, in_dollars, unrecorded, has_rest };
                    let time = Timestamp::from_millisecond(i64::try_from(record.at).unwrap_or(i64::MAX))?;
                    let day = time.to_zoned_datetime(zone.clone()).date().to_string();
                    spent.total.add(&sum);
                    spent.add(By::Day, &day, &sum);
                    spent.add(By::Project, project, &sum);
                    spent.add(By::Model, model, &sum);
                    if let Some(alone) = waiting.insert(record.agent_id.clone(), sum) {
                        spent.add(By::Tool, NO_TOOL, &alone);
                    }
                }
                Some(EventBody::MessageAdded { message }) if message.role == Role::Assistant => {
                    let Some(sum) = waiting.remove(&record.agent_id) else { continue };
                    let calls = message.parts.iter().filter_map(|part| match part {
                        Part::ToolCall(call) => Some(call.name.as_str()),
                        _ => None,
                    });
                    let mut tools: Vec<&str> = calls.collect();
                    if tools.is_empty() {
                        tools.push(NO_TOOL);
                    }
                    for (tool, part) in tools.iter().zip(sum.parts(tools.len())) {
                        spent.add(By::Tool, tool, &part);
                    }
                }
                _ => {}
            }
        }
    }
    waiting.values().for_each(|alone| spent.add(By::Tool, NO_TOOL, alone));
    Ok(())
}
