//! Everything that happens in a session, in order. The session file is these, one per line.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    Access, Cost, Goal, GoalEnd, Keep, Message, Part, PermissionMode, Reach, Receipt, RewindPlan, Schedule,
    SecretUse, SwarmStep, Takeover, TakeoverText, ToolCall, ToolResult, Usage,
    model::Effort,
    report::{CarriedPart, ContextReport, FileCount, UsageReport},
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Counts up by one for each recorded event. A live piece carries the number of the
    /// recorded event before it.
    pub seq: u64,
    /// Milliseconds since 1970.
    pub at: u64,
    /// Absent for the main agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(flatten)]
    pub body: EventBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventBody {
    SessionStarted {
        session_id: String,
        cwd: String,
        model: String,
        permission_mode: PermissionMode,
        /// How long the model thinks, when that was chosen.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<Effort>,
        /// Whose model it is, `blink` for one of the gateway. Files of 0.1.3 and before don't say it of any model.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
        version: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        forked_from: Option<String>,
    },
    TurnStarted {
        turn: u64,
    },
    /// A whole message that is now part of the conversation. Replaying these rebuilds it.
    MessageAdded {
        message: Message,
    },
    /// The turn was interrupted before the model read these, or a hook refused them. They belong to the person
    /// again, and nothing of them is sent.
    PromptsReturned {
        prompts: Vec<Vec<Part>>,
        /// Who refused them and why, in a sentence for the person.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Live text. Never written to the session file: `MessageAdded` holds the result.
    TextDelta {
        text: String,
    },
    ReasoningDelta {
        text: String,
    },
    ToolCallDelta {
        call_id: String,
        name: String,
        arguments: String,
    },
    ToolStarted {
        call: ToolCall,
        access: Access,
        title: String,
    },
    ToolOutputDelta {
        call_id: String,
        text: String,
    },
    /// Comes exactly once for every call, also for one that never started because it was
    /// refused, unreadable or interrupted.
    ToolFinished {
        call_id: String,
        result: ToolResult,
        duration_ms: u64,
        /// For the screen only. The model never sees it. All keys are optional: `summary`, a
        /// few words on what came of it (`12 passed`, `exit 101`); `path` and `diff`, a file
        /// and its change as a unified diff with three lines around each part.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display: Option<Value>,
    },
    PermissionRequested {
        request_id: String,
        call: ToolCall,
        access: Access,
        reason: String,
        /// The rule "always allow" would add. It must cover this very call.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suggested_rule: Option<String>,
        /// It can destroy something. A front end must not let one careless key say yes.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        destructive: bool,
        /// It would run outside the sandbox that is there. A yes takes as much as one to destruction.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        leaves_sandbox: bool,
        /// The command gets secrets of the person.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secret: Option<SecretUse>,
        /// Nobody asks but the mode: no rule, no hook, and nothing about the call itself. A front end that shows
        /// the mode needn't repeat it in `reason`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        by_mode: bool,
    },
    PermissionResolved {
        request_id: String,
        allowed: bool,
        by: String,
    },
    /// A rule refused a call, or it needed a person and nobody was there.
    PermissionDenied {
        call: ToolCall,
        access: Access,
        reason: String,
    },
    QuestionAsked {
        request_id: String,
        questions: Vec<Question>,
    },
    QuestionAnswered {
        request_id: String,
        answers: Vec<String>,
    },
    /// The agent needs a key or a password. The person types it into a hidden field, and it goes
    /// to the session by a call and never as a `Command`: those are written down and sent on.
    /// All texts are words of the model, except for `reach`.
    SecretRequested {
        request_id: String,
        /// Of the variable the command finds it in.
        name: String,
        /// What it is, for people: `Stripe secret key`.
        label: String,
        why: String,
        /// Where the person finds it. An `https` address.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<String>,
        /// The whole command it is for, as it will run. Giving the secret is the yes for it.
        /// Without one, the command is asked about when it comes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        command: Option<String>,
        /// Where it runs. The yes counts for this command in this folder, so it is there with every command.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<PathBuf>,
        /// What that command can reach.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reach: Option<Reach>,
        /// Why the rules ask about that command. The yes on the card answers this too, once.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        /// The command can destroy something. A yes should take more than one careless key.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        destructive: bool,
        /// The choices there are.
        keep: Vec<Keep>,
    },
    /// Closes the request, also after an interrupt.
    SecretAnswered {
        request_id: String,
        name: String,
        given: bool,
    },
    /// In plan mode: this is what the agent wants to do. Nothing happens before the answer.
    PlanProposed {
        request_id: String,
        /// Markdown.
        plan: String,
    },
    PlanAnswered {
        request_id: String,
        approved: bool,
        /// The plan that counts, when the person changed it before their yes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan: Option<String>,
    },
    /// A prompt that will come by itself is new, or has a new time.
    Scheduled {
        schedule: Schedule,
    },
    Unscheduled {
        id: String,
        reason: String,
        /// Somebody stopped it. Otherwise it came to its end or its limit.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        by_person: bool,
    },
    /// A goal was set, or one more round of it has ended.
    Goal {
        goal: Goal,
        /// The person has just set it. Undo goes back to here, and never to one of its rounds.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        begins: bool,
    },
    /// The work on it doesn't go on by itself.
    GoalEnded {
        goal: Goal,
        end: GoalEnd,
        reason: String,
        /// A command showed that it is reached, after the last change.
        proved: bool,
    },
    /// The answer to `Command::Schedule` without words.
    Schedules {
        list: Vec<Schedule>,
    },
    /// The answer to `Command::Beside`. `is_error` when `answer` says why there is none.
    Beside {
        question: String,
        answer: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_error: bool,
    },
    /// The answer to `Command::Context`.
    Context {
        report: ContextReport,
    },
    TodosChanged {
        todos: Vec<Todo>,
    },
    /// What one model call used. The total of a session is the sum of these, over all agents.
    UsageUpdated {
        model: String,
        /// Who was paid for it. The name of the model alone doesn't say that: one of the provider the session began with
        /// goes without. Up to 0.1.4 nobody wrote it down.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
        usage: Usage,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cost: Option<Cost>,
        context_window: u64,
    },
    /// When a call to a model got what, also when it failed. A slow answer can be explained with it:
    /// `id` finds the call again at the provider.
    CallTimed {
        model: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        /// Until the server began to answer. Absent, it never did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        first_byte_ms: Option<u64>,
        /// Until the first word, thought or tool call.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        first_token_ms: Option<u64>,
        duration_ms: u64,
        /// How many connections were opened meanwhile. 0 when there was one already.
        connections: u64,
        /// How long it took to open the one that was used, when it was a new one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        connected_ms: Option<u64>,
    },
    /// A provider refuses every request with the results in this message, so they are not sent any
    /// more. It is named by the number of its event, because ids of calls can come twice.
    Withheld {
        message: u64,
    },
    /// The shell of the main agent is in this folder now. The next command begins there, one of
    /// the person too.
    FolderChanged {
        folder: String,
    },
    /// The person runs a command themselves. What it prints comes as `ToolOutputDelta` with this id.
    OwnStarted {
        id: String,
        command: String,
    },
    OwnFinished {
        id: String,
        how: OwnEnd,
        /// Only when it ended by itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        /// What the model gets to read, cut like the output of its own commands.
        output: String,
        duration_ms: u64,
        /// For the screen only, as in `ToolFinished`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display: Option<Value>,
    },
    /// What of the call before this was there because of a skill or a server.
    Carried {
        parts: Vec<CarriedPart>,
    },
    /// The answer to `Command::Usage`.
    Usage {
        report: UsageReport,
    },
    /// The call failed and is sent again after `delay_ms`. Whatever this answer had streamed so
    /// far is void: the next one starts from the beginning.
    Retrying {
        attempt: u32,
        /// 0 when nobody can say, as without a network: that counts as no attempt.
        max_attempts: u32,
        delay_ms: u64,
        reason: String,
        /// The HTTP status, when the provider answered with one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<u16>,
        /// This computer has no network, so nothing was sent.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        offline: bool,
    },
    /// The next call waits: a running one holds the rest of what may be spent in a day or a month. The reason is for
    /// the person, and absent once the waiting is over.
    WaitsForMoney {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Nothing came back for a call for some seconds. It comes again when `is_connecting` changes.
    Waiting {
        provider: String,
        /// The connection is still being opened. Else the request is on its way or being worked on.
        is_connecting: bool,
    },
    CompactionStarted,
    /// The conversation was made smaller, for the model only: every event stays in the file.
    Compacted {
        before_tokens: u64,
        after_tokens: u64,
        /// What the model wrote about the work so far. Empty when clearing old results was
        /// enough.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        summary: String,
        /// The message that now stands in place of everything before `kept_from`. It holds the
        /// summary, the person's own words and what else must not be lost.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<String>,
        /// Messages from this event on stay as they were. Absent, none before this event does.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kept_from: Option<u64>,
        /// Tool results in messages before this event are replaced, see
        /// [`Message::clear_results`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cleared_before: Option<u64>,
    },
    /// It did not work, and the conversation is as it was.
    CompactionFailed {
        reason: String,
    },
    ModelChanged {
        model: String,
    },
    EffortChanged {
        effort: Effort,
    },
    PermissionModeChanged {
        mode: PermissionMode,
    },
    /// The session went back to just before `to_event`. Undo names a prompt. Redo names the
    /// `Rewound` event it takes back.
    Rewound {
        to_event: u64,
        /// The files that were restored.
        files: Vec<String>,
        /// False when only files went back and the conversation goes on as it was.
        #[serde(default = "yes")]
        conversation: bool,
        /// How many files of the work came back, changed or were removed by it. Absent in older sessions, and
        /// when only the conversation went back.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count: Option<FileCount>,
    },
    /// Another agent left a job half done in this folder. Never written to the session file.
    TakeoverFound {
        takeover: Takeover,
    },
    /// The answer to `ShowTakeover`. Never written to the session file.
    TakeoverShown {
        shown: TakeoverText,
    },
    /// The answer to `PlanRewind`. Never written to the session file.
    RewindPlanned {
        plan: RewindPlan,
    },
    /// An answer to `CountRewinds`: the files that a rewind to this event would bring back. Never written to
    /// the session file.
    RewindCounted {
        to_event: u64,
        files: FileCount,
    },
    /// The answer to `DiffTurn`: each file as it was before `from` and as the last change before `until` left it,
    /// as Git writes it. Without `diff` nothing is known of that time. Never written to the session file.
    TurnDiffed {
        from: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diff: Option<String>,
        /// So many files more changed than `diff` has room for.
        #[serde(default, skip_serializing_if = "crate::report::is_none")]
        more: u64,
    },
    AgentStarted {
        id: String,
        name: String,
        model: String,
        task: String,
        /// The name of its definition, to make the same one again after a restart.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
        /// Where it works, when that is a copy and not the project.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
    },
    AgentFinished {
        id: String,
        ok: bool,
        summary: String,
        /// It was at work when the session ended, and nobody has read that yet.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cut_off: bool,
        /// Somebody stopped it. That it isn't done is no mistake then.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stopped: bool,
    },
    /// A step of the swarm. [`Swarm`](crate::Swarm) is made from them.
    Swarm(SwarmStep),
    HookStarted {
        /// Such as `PreToolUse`.
        event: String,
        /// The command line or address.
        name: String,
        /// The person's own words for it, to show while it runs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<String>,
    },
    HookFinished {
        event: String,
        name: String,
        outcome: HookOutcome,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        /// Why it blocked, or what went wrong with it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        duration_ms: u64,
    },
    /// A command that goes on after its tool call returned.
    BackgroundStarted {
        id: String,
        title: String,
        /// Nobody sent it there: its time was up, or it left something behind that runs. A run without a
        /// person doesn't wait for it: the first ends with the run, the second goes on.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        late: bool,
    },
    BackgroundFinished {
        id: String,
        /// Empty for one that ended with an earlier program.
        note: String,
    },
    /// A run ended and left this command running on purpose, as a shell would. Nobody watches it any more.
    BackgroundLeft {
        id: String,
    },
    Notice {
        text: String,
    },
    Error {
        kind: ErrorKind,
        message: String,
        /// Where the person can solve it, such as the page that adds money.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
    },
    /// Comes just before the `TurnFinished` of a turn that wasn't stopped.
    TurnReceipt {
        turn: u64,
        receipt: Receipt,
        /// The whole answer, when it is more than the last message: a check was asked for after it, and what that
        /// showed was only added.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<String>,
    },
    TurnFinished {
        turn: u64,
        outcome: TurnOutcome,
        duration_ms: u64,
    },
}

fn yes() -> bool {
    true
}

impl EventBody {
    /// False for the live pieces a later event repeats in full, and for offers and answers
    /// that mean nothing later.
    pub fn is_recorded(&self) -> bool {
        !matches!(
            self,
            Self::TextDelta { .. }
                | Self::ReasoningDelta { .. }
                | Self::ToolCallDelta { .. }
                | Self::ToolOutputDelta { .. }
                | Self::TakeoverFound { .. }
                | Self::TakeoverShown { .. }
                | Self::RewindPlanned { .. }
                | Self::Waiting { .. }
                | Self::RewindCounted { .. }
                | Self::TurnDiffed { .. }
        )
    }
}

/// What a front end offers next: signing in, adding money, trying again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    SignIn,
    Payment,
    RateLimited,
    ContextTooLong,
    Refused,
    BadRequest,
    Unavailable,
    /// This computer has no network. Nothing was sent, and an empty prompt sends it again.
    Offline,
    /// The model said nothing, more than once.
    EmptyAnswer,
    /// The session could not be saved.
    Storage,
    Internal,
}

impl ErrorKind {
    /// Whether sending the same thing again later can work.
    pub fn may_pass(self) -> bool {
        matches!(
            self,
            Self::RateLimited | Self::Unavailable | Self::Offline | Self::EmptyAnswer | Self::Storage
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnOutcome {
    Done,
    Interrupted,
    Failed,
    TurnLimit,
    BudgetLimit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookOutcome {
    Success,
    /// It said no.
    Blocked,
    /// The hook itself did not work. The action went on, unless the hook is set to block then.
    Failed,
}

/// How a command of the person came to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnEnd {
    /// By itself. Without an exit code it could not be started, and the output says why.
    Ended,
    Stopped,
    /// It goes on, and is listed with the background commands of the session.
    InBackground,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub question: String,
    pub header: String,
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub multi_select: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionOption {
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Todo {
    pub text: String,
    pub status: TodoStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    Pending,
    InProgress,
    Done,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Role, report::Check};

    fn round_trip(body: EventBody) -> serde_json::Value {
        let event = Event { seq: 7, at: 1, agent_id: None, body };
        let line = serde_json::to_string(&event).unwrap();
        assert!(!line.contains('\n'), "an event is one line");
        assert_eq!(serde_json::from_str::<Event>(&line).unwrap(), event);
        serde_json::from_str(&line).unwrap()
    }

    #[test]
    fn a_message_survives_the_session_file() {
        let message = Message {
            role: Role::Assistant,
            parts: vec![
                Part::Reasoning { text: "hm".into(), opaque: Some(serde_json::json!({"sig": "x"})) },
                Part::Text { text: "two\nlines".into() },
                Part::ToolCall(ToolCall {
                    id: "c1".into(),
                    name: "read".into(),
                    arguments: "{broken".into(),
                }),
            ],
        };
        let json = round_trip(EventBody::MessageAdded { message });
        assert_eq!(json["type"], "message_added");
        assert_eq!(json["seq"], 7);
        assert_eq!(json["message"]["parts"][2]["arguments"], "{broken");
        assert!(json.get("agent_id").is_none());
    }

    #[test]
    fn a_tool_result_survives_the_session_file() {
        round_trip(EventBody::ToolFinished {
            call_id: "c1".into(),
            result: ToolResult::error("c1", "no such file"),
            duration_ms: 3,
            display: None,
        });
    }

    #[test]
    fn a_rewind_says_whether_the_conversation_went_back() {
        let json =
            round_trip(EventBody::Rewound { to_event: 3, files: vec![], conversation: false, count: None });
        assert_eq!(json["conversation"], false);
        let old = r#"{"seq":1,"at":1,"type":"rewound","to_event":3,"files":[]}"#;
        let event: Event = serde_json::from_str(old).unwrap();
        assert!(matches!(event.body, EventBody::Rewound { conversation: true, .. }));
    }

    #[test]
    fn a_receipt_survives_the_session_file() {
        let receipt = Receipt {
            checks: vec![Check {
                command: "make test".into(),
                exit_code: 0,
                summary: None,
                duration_ms: None,
            }],
            unproved: vec!["the Windows build".into()],
            ..Receipt::default()
        };
        let json = round_trip(EventBody::TurnReceipt { turn: 1, receipt, answer: None });
        assert_eq!(json["receipt"]["checks"][0]["exit_code"], 0);
        assert!(json["receipt"].get("review").is_none());
    }

    #[test]
    fn live_pieces_are_not_recorded() {
        assert!(!EventBody::RewindPlanned { plan: RewindPlan::default() }.is_recorded());
        assert!(!EventBody::TextDelta { text: "a".into() }.is_recorded());
        assert!(EventBody::Notice { text: "a".into() }.is_recorded());
    }
}
