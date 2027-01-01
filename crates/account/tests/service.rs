//! Questions to the account service, answered by a scripted one.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use blinkcode_account::{
    Account, AccountError, Credits, Dollars, Environment, Every, Hosts, NextStep, Plan, PlanCredits, Refusal,
    Standing, WaitFor,
};
use blinkcode_net::{Net, Settings};
use blinkcode_protocol::Secret;
use blinkcode_testkit::{FakeModel, Reply};
use serde_json::{Value, json};

const KEY: &str = "blnk_ak_1111111111111111one1";
/// It runs AI and nothing else.
const LIMITED: &str = "blnk_ai_1111111111111111one1";

fn account(server: &FakeModel) -> Account {
    let environment: Environment = ["BLINK_APP_URL", "BLINK_APIS_URL", "BLINKCODE_CONSOLE_URL"]
        .map(|name| (name, server.url()))
        .into_iter()
        .collect();
    Account::new(Net::new(Settings::default()), Hosts::from_environment(&environment).unwrap())
}

fn key(plan: &str) -> Reply {
    Reply::error(
        200,
        json!({"data": {
            "id": "wak_1", "label": "CLI", "source": "cli", "limit": null, "limit_reset": null, "limit_remaining": null,
            "limit_resets_at": null, "usage": 1.23, "usage_daily": 0.1, "usage_weekly": 0.4, "usage_monthly": 1.2,
            "expires_at": null, "allowed_models": [], "network_restricted": false, "plan": plan,
            "is_free_tier": plan == "free", "rate_limit": {"requests": 3000, "interval": "1m"}
        }}),
    )
}

fn credits(remaining: f64, plan: f64) -> Reply {
    Reply::error(
        200,
        json!({"data": {"total_credits": 25, "total_usage": 3.2, "remaining": remaining, "plan_credits": plan}}),
    )
}

fn summary() -> Reply {
    Reply::error(
        200,
        json!({"balance": {"credits_left": 74.5, "plan": "starter", "workspace": {"id": "wsp_1", "name": "Acme"}}}),
    )
}

async fn server(plan: &str, remaining: f64, plan_credits: f64) -> FakeModel {
    let server = FakeModel::start([]).await.unwrap();
    server.route("/api/v1/ai/key", key(plan));
    server.route("/api/v1/ai/credits", credits(remaining, plan_credits));
    server.route("/api/usage/summary", summary());
    server
}

/// MODEL-268
#[tokio::test]
async fn a_ready_account_has_dollars_and_credits_apart() {
    let server = server("starter", 21.8, 74.5).await;
    let account = account(&server);
    let standing = account.named_standing(&Secret::new(KEY)).await.unwrap();
    assert_eq!(standing.credits, Some(Credits { balance: Dollars(21.8), plan_credits: PlanCredits(74.5) }));
    assert_eq!(standing.key.plan.as_deref(), Some("starter"));
    assert_eq!(standing.key.spent_this_month, Dollars(1.2));
    assert_eq!(standing.workspace.as_ref().unwrap().name, "Acme");
    assert_eq!(standing.next_step(account.hosts()), None);
    assert_eq!(standing.advice(account.hosts()), None);
    for request in server.requests() {
        assert_eq!(request.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    }
}

/// What the service doesn't say yet is empty and no error, and nothing is guessed from what else it says.
#[tokio::test]
async fn the_allowance_of_a_plan_is_read_as_far_as_it_is_said() {
    let server = FakeModel::start([]).await.unwrap();
    let ask = async |answer: Reply| {
        server.route("/api/v1/plan", answer);
        account(&server).plan(&Secret::new(KEY)).await.unwrap()
    };
    let today = json!({"id": "max-30000", "name": "Max 30,000", "credits": 30000, "credits_every": "month",
        "billed": "year", "renews_at": "2027-08-27T03:52:00.000Z"});
    let plan = ask(Reply::json(json!({"plan": today}))).await.unwrap();
    let (name, credits) = (Some("Max 30,000".to_owned()), Some(PlanCredits(30_000.0)));
    assert_eq!(plan, Plan { name, credits, every: Some(Every::Month), ..Plan::default() });

    assert_eq!(plan.allowance(), None, "the size of the plan is no limit");

    // More than the plan has, because credits were carried over.
    let full = json!({"id": "max-800", "name": "Max 800", "credits": 800, "credits_every": "month",
        "credits_limit": 1500, "credits_used": 570.5, "credits_reset_at": "2027-01-14T09:00:00.000Z",
        "credits_extra": 40});
    let plan = ask(Reply::json(json!({"plan": full.clone()}))).await.unwrap();
    assert_eq!((plan.credits, plan.every), (Some(PlanCredits(800.0)), Some(Every::Month)));
    assert_eq!(plan.allowance(), Some((PlanCredits(1500.0), PlanCredits(570.5))));
    assert_eq!(plan.credits_reset_at.as_deref(), Some("2027-01-14T09:00:00.000Z"));
    assert_eq!(plan.credits_extra, Some(PlanCredits(40.0)));

    // A payment is due, or the plan ends before its next refill: only the day is missing.
    let mut due = full.clone();
    (due["credits_reset_at"], due["credits_every"]) = (Value::Null, json!("week"));
    let plan = ask(Reply::json(json!({"plan": due.clone()}))).await.unwrap();
    assert_eq!((plan.credits_reset_at.as_deref(), plan.every), (None, Some(Every::Week)));
    assert_eq!(plan.allowance(), Some((PlanCredits(1500.0), PlanCredits(570.5))));

    // Paused, or before the first credits. One of the two alone makes no bar either.
    for (limit, used) in [(json!(null), json!(null)), (json!(1500), json!(null)), (json!(null), json!(5))] {
        let mut without = due.clone();
        (without["credits_limit"], without["credits_used"]) = (limit, used);
        let plan = ask(Reply::json(json!({"plan": without}))).await.unwrap();
        assert_eq!((plan.allowance(), plan.credits), (None, Some(PlanCredits(800.0))));
    }

    let free = json!({"id": "free", "name": "Free", "credits": null, "credits_every": null, "credits_limit": null,
        "credits_used": null, "credits_reset_at": null, "credits_extra": 0});
    assert_eq!(ask(Reply::json(json!({"plan": free}))).await, None);
    assert_eq!(ask(Reply::error(404, json!({"error": "Not found"}))).await, None, "an older service");
    assert_eq!(ask(Reply::json(json!({"plan": {}}))).await, Some(Plan::default()));

    // Who can't ask doesn't.
    let before = server.requests().len();
    assert_eq!(account(&server).plan(&Secret::new(LIMITED)).await.unwrap(), None);
    assert_eq!(server.requests().len(), before);
}

/// MODEL-284
#[tokio::test]
async fn a_missing_plan_or_money_is_said_with_its_link() {
    let free = server("free", 0.0, 10.0).await;
    let step =
        account(&free).standing(&Secret::new(KEY), None).await.unwrap().next_step(account(&free).hosts());
    assert_eq!(step.unwrap().page().unwrap().as_str(), format!("{}/pricing", free.url()));

    let empty = server("pro", 0.0, 0.4).await;
    let step = account(&empty)
        .standing(&Secret::new(KEY), None)
        .await
        .unwrap()
        .next_step(account(&empty).hosts())
        .unwrap();
    assert_eq!(
        step.to_string(),
        format!("Add money to your AI balance: {}/ai/balance?workspace=wsp_1", empty.url())
    );

    let on_credits = server("starter", 0.0, 74.57).await;
    let standing = account(&on_credits).standing(&Secret::new(KEY), None).await.unwrap();
    assert_eq!(standing.next_step(account(&on_credits).hosts()), None);
    let advice = standing.advice(account(&on_credits).hosts()).unwrap();
    assert!(
        advice
            .starts_with("Your AI balance is empty, so your plan credits pay: 74 left. They pay 3.33 times")
    );
    assert!(!advice.contains("at least"), "a call takes what it costs: {advice}");
    let credits = Credits { balance: Dollars(0.0), plan_credits: PlanCredits(1_026_521.2) };
    let many = Standing { credits: Some(credits), ..standing };
    assert!(many.advice(account(&on_credits).hosts()).unwrap().contains(" pay: 1,026,521 left."));
}

/// MODEL-266
#[tokio::test]
async fn a_used_up_limit_goes_to_the_owner_and_not_to_the_shop() {
    let server = FakeModel::start([Reply::error(200, json!({"data": {
        "plan": "pro", "is_free_tier": false, "limit": 10, "limit_remaining": 0, "limit_resets_at": "2027-01-01T00:00:00Z"
    }}))]).await.unwrap();
    let limited = account(&server).standing(&Secret::new("blnk_oa_1111111111111111"), None).await.unwrap();
    assert_eq!(server.requests().len(), 1, "an AI-only key can't read the balance, so we don't ask");
    let step = limited.next_step(account(&server).hosts()).unwrap();
    assert!(step.to_string().contains("2027-01-01") && step.page().is_none(), "{step}");
}

fn refusal(status: u16, code: Value) -> Reply {
    Reply::error(
        status,
        json!({"error": {"message": format!("No: {KEY}\u{1b}[31m"), "type": "x", "code": code, "param": null}}),
    )
}

/// MODEL-052, MODEL-242, MODEL-286
#[tokio::test]
async fn a_refusal_is_asked_once_masked_and_has_its_next_step() {
    let hosts = account(&FakeModel::start([]).await.unwrap()).hosts().clone();
    for (status, code, step) in [
        (401, "invalid_api_key", Some(NextStep::SignIn)),
        (401, "credential_pending_approval", Some(NextStep::ApproveKey)),
        (402, "insufficient_quota", Some(NextStep::AddMoney { page: hosts.add_money_page(Some("wsp_1")) })),
        (402, "key_limit_reached", Some(NextStep::AskOwner { again_at: None })),
        (403, "free_tier_blocked", Some(NextStep::ChoosePlan { page: hosts.plans_page() })),
        (403, "model_tier_restricted", Some(NextStep::OtherModel { page: hosts.plans_page() })),
        (403, "CONTENT_POLICY_BLOCKED", None),
    ] {
        let reply = refusal(status, json!(code)).with_header("x-request-id", "req_7");
        let server = FakeModel::start([reply, key("pro")]).await.unwrap();
        let error = account(&server).key_info(&Secret::new(KEY)).await.unwrap_err();
        assert_eq!(server.requests().len(), 1, "{code}");
        assert_eq!(error.to_string(), "No: blnk_ak_[hidden][31m Request req_7.", "{code}");
        assert_eq!(error.next_step(&hosts, Some("wsp_1")), step, "{code}");
    }
}

/// MODEL-287
#[tokio::test]
async fn a_passing_failure_gets_one_more_try() {
    let page = || Reply::recorded("<html>Unauthorized</html>");
    let unknown = || Reply::error(401, json!({"error": "no"}));
    for first in [page(), unknown(), refusal(503, json!(503)), Reply::text("x").cut_after(0)] {
        let server = FakeModel::start([first, key("pro")]).await.unwrap();
        assert_eq!(account(&server).key_info(&Secret::new(KEY)).await.unwrap().plan.as_deref(), Some("pro"));
    }
    let server = FakeModel::start([unknown(), unknown(), key("pro")]).await.unwrap();
    assert!(account(&server).key_info(&Secret::new(KEY)).await.is_err());
    assert_eq!(server.replies_left(), 1, "never a third");
}

/// MODEL-050, MODEL-076, MODEL-300
#[tokio::test]
async fn another_page_in_the_way_is_named_and_gets_no_key() {
    let portal = FakeModel::start([]).await.unwrap();
    let away = Reply::error(302, Value::Null).with_header("location", &format!("{}/login", portal.url()));
    let server = FakeModel::start([away.clone(), away]).await.unwrap();
    let error = account(&server).key_info(&Secret::new(KEY)).await.unwrap_err();
    assert!(matches!(error, AccountError::NotTheService { status: 302, .. }), "{error:?}");
    assert!(
        error
            .to_string()
            .starts_with("A proxy, firewall or network sign-in page responded instead of 127.0.0.1"),
        "{error}"
    );
    assert!(portal.requests().is_empty());
}

#[test]
fn every_error_form_is_read() {
    let read = |body: &str| Refusal::read(400, body.as_bytes()).map(|r| (r.message, r.code));
    assert_eq!(read(r#"{"error":"plain"}"#), Some(("plain".into(), None)));
    assert_eq!(read(r#"{"error":{"message":"m","code":403}}"#), Some(("m".into(), None)));
    assert_eq!(
        read(r#"{"type":"error","error":{"type":"authentication_error","message":"m","code":"c"}}"#),
        Some(("m".into(), Some("c".into())))
    );
    assert_eq!(read("<html>"), None);
    assert_eq!(read(r#"{"ok":true}"#), None);
}

/// MODEL-269
#[test]
fn small_sums_are_never_shown_as_nothing() {
    let shown = [0.0, 0.000123, 0.0099, 0.0149, 1.23, 21.8, -0.001, -1.5].map(|d| Dollars(d).to_string());
    assert_eq!(
        shown,
        ["$0.00", "less than $0.01", "less than $0.01", "$0.01", "$1.23", "$21.80", "$0.00", "-$1.50"]
    );
    assert_eq!(PlanCredits(0.99).to_string(), "0.9 plan credits");
    assert_eq!(PlanCredits(1.0).to_string(), "1 plan credit");
    assert_eq!(PlanCredits(1_026_521.2).to_string(), "1,026,521.2 plan credits");
}

#[tokio::test]
async fn waiting_ends_when_the_money_is_there() {
    let server = server("pro", 0.0, 0.0).await;
    let account = account(&server);
    let key = Secret::new(KEY);
    let short = Duration::from_millis(20);
    let still =
        account.wait_for(&key, WaitFor::MoneyAbove(Dollars(0.0)), short, short * 3).await.unwrap_err();
    assert!(matches!(still, AccountError::StillWaiting));

    let paid = FakeModel::start([]).await.unwrap();
    paid.route("/api/v1/ai/key", self::key("pro"));
    paid.route("/api/usage/summary", summary());
    for reply in [credits(5.0, 0.0), credits(5.0, 0.0), credits(30.0, 0.0)] {
        paid.push(reply);
    }
    let account = self::account(&paid);
    let done = account
        .wait_for(&key, WaitFor::MoneyAbove(Dollars(5.0)), short, blinkcode_testkit::HANGS)
        .await
        .unwrap();
    assert_eq!(done.credits.unwrap().balance, Dollars(30.0));
}
