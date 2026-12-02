//! Paid plans, sold through Stripe Checkout with Managed Payments: Stripe
//! is the seller, so it works out and pays sales tax and VAT everywhere,
//! and sends receipts (from Link). Prices are in Stripe, found by their
//! lookup keys (`plus_month`, `plus_year`, `pro_month`, `pro_year`); what
//! each plan gives is here.
//!
//! People subscribe in the browser: the app (`POST /v1/billing/checkout`)
//! or the plans page asks for a Checkout Session and opens it. Stripe tells
//! us how it went with webhooks (`POST /v1/billing/webhook`), and on each
//! one we fetch the subscription as it is now and write that down, so
//! events arriving late or twice change nothing.
//!
//! Someone with a plan changes it (another plan, or monthly to yearly and
//! back) on Stripe's page confirming that one change (`/v1/billing/switch`),
//! which shows what's due. A move up happens at once, the difference for
//! the rest of the period paid then; a move down waits for the end of
//! what's paid for (Stripe keeps it as a subscription schedule), and can be
//! called off until then (`/v1/billing/keep`). Cards, receipts and
//! cancelling are in Stripe's customer portal (`/v1/billing/manage`), or at
//! Link, where Stripe sends receipts.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, KeyInit, Mac};
use serde::Serialize;
use serde_json::Value;
use sha2::Sha256;
use time::OffsetDateTime;
use tokio::sync::Mutex;

use crate::App;
use crate::db::accounts::{self as db, Account, PlanState};

const GB: i64 = 1_000_000_000;

/// A paid plan. Every plan has everything; they differ only in storage.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Plan {
    pub key: &'static str,
    pub name: &'static str,
    /// Cloud storage, in bytes (decimal: 500 GB is 500 × 10⁹, as on the box).
    pub storage: i64,
    /// US cents a month, and a year. Checkout shows them in the buyer's
    /// own currency where Stripe can.
    pub month: i64,
    pub year: i64,
}

pub const PLANS: [Plan; 2] = [
    Plan { key: "plus", name: "Plus", storage: 500 * GB, month: 500, year: 5000 },
    Plan { key: "pro", name: "Pro", storage: 1000 * GB, month: 900, year: 9000 },
];

pub fn plan(key: &str) -> Option<&'static Plan> {
    PLANS.iter().find(|p| p.key == key)
}

/// How much less a year costs than twelve months, in percent (rounded):
/// the most any plan saves.
pub fn yearly_saving() -> i64 {
    PLANS.iter().map(|p| ((12 * p.month - p.year) * 100 + 6 * p.month) / (12 * p.month)).max().unwrap_or(0)
}

/// `500 GB`, `1 TB`.
pub fn storage(bytes: i64) -> String {
    const TB: i64 = 1_000_000_000_000;
    if bytes >= TB && bytes % TB == 0 { format!("{} TB", bytes / TB) } else { format!("{} GB", bytes / 1_000_000_000) }
}

/// Stripe's price ids by lookup key, found once.
#[derive(Default)]
pub struct Prices(Mutex<HashMap<String, String>>);

/// Something that went wrong, in words the person can be shown.
#[derive(Debug)]
pub struct BillingError(pub String);

impl BillingError {
    fn broken(what: &str, e: impl std::fmt::Display) -> Self {
        tracing::error!("billing: {what}: {e}");
        Self("Payments aren't working right now. Try again in a little while.".into())
    }
}

fn stripe(app: &App) -> Result<&crate::config::Stripe, BillingError> {
    app.config.stripe.as_ref().ok_or_else(|| BillingError("Plans can't be bought here yet.".into()))
}

/// A Stripe API call: form fields in, JSON out.
async fn call(
    app: &App,
    method: reqwest::Method,
    path: &str,
    form: &[(String, String)],
) -> Result<Value, BillingError> {
    let s = stripe(app)?;
    let url = format!("https://api.stripe.com/v1/{path}");
    let req = app.http.request(method.clone(), &url).basic_auth(&s.secret_key, None::<&str>);
    let req = if method == reqwest::Method::GET { req.query(form) } else { req.form(form) };
    let res = req.send().await.map_err(|e| BillingError::broken(path, e))?;
    let status = res.status();
    let body: Value = res.json().await.map_err(|e| BillingError::broken(path, e))?;
    if !status.is_success() {
        let message = body["error"]["message"].as_str().unwrap_or("no message");
        return Err(BillingError::broken(path, format!("{status}: {message}")));
    }
    Ok(body)
}

fn field(k: &str, v: impl ToString) -> (String, String) {
    (k.to_owned(), v.to_string())
}

/// The price id for a plan and interval (`month` or `year`).
async fn price(app: &App, plan: &Plan, interval: &str) -> Result<String, BillingError> {
    let key = format!("{}_{interval}", plan.key);
    let mut prices = app.prices.0.lock().await;
    if prices.is_empty() {
        let mut form = vec![field("active", "true"), field("limit", "100")];
        for p in &PLANS {
            for i in ["month", "year"] {
                form.push(field("lookup_keys[]", format!("{}_{i}", p.key)));
            }
        }
        let found = call(app, reqwest::Method::GET, "prices", &form).await?;
        for p in found["data"].as_array().into_iter().flatten() {
            if let (Some(k), Some(id)) = (p["lookup_key"].as_str(), p["id"].as_str()) {
                prices.insert(k.to_owned(), id.to_owned());
            }
        }
    }
    prices.get(&key).cloned().ok_or_else(|| BillingError::broken("prices", format!("no active price {key}")))
}

/// A Checkout page for `account` to subscribe to `plan`: its address.
/// Someone with a plan already switches it instead ([`switch`]), so nobody
/// ends up paying for two.
pub async fn checkout(app: &App, account: &Account, plan: &Plan, interval: &str) -> Result<String, BillingError> {
    if !matches!(interval, "month" | "year") {
        return Err(BillingError("Choose monthly or yearly.".into()));
    }
    if account.plan().is_some() {
        return Err(BillingError("You already have a plan: switch to another in Plans.".into()));
    }
    let price = price(app, plan, interval).await?;
    let base = &app.config.app_url;
    let mut form = vec![
        field("mode", "subscription"),
        field("line_items[0][price]", &price),
        field("line_items[0][quantity]", 1),
        field("client_reference_id", account.id),
        field("metadata[account_id]", account.id),
        field("subscription_data[metadata][account_id]", account.id),
        field("success_url", format!("{base}/thanks?plan={}", plan.key)),
        field("cancel_url", format!("{base}/plans")),
        // The box for a promotion code on Stripe's page.
        field("allow_promotion_codes", "true"),
    ];
    if stripe(app)?.managed_payments {
        form.push(field("managed_payments[enabled]", "true"));
    }
    match &account.stripe_customer_id {
        Some(c) => form.push(field("customer", c)),
        None => form.push(field("customer_email", &account.email)),
    }
    let session = call(app, reqwest::Method::POST, "checkout/sessions", &form).await?;
    session["url"].as_str().map(str::to_owned).ok_or_else(|| BillingError::broken("checkout", "no url"))
}

/// A page of Stripe's confirming `account`'s change to `plan` and
/// `interval`, with what's due now, or when it happens (a move down waits
/// for the end of what's paid for). Its address. While a change waits,
/// it's kept first ([`keep`]): Stripe would put the new one on top of it.
pub async fn switch(app: &App, account: &Account, plan: &Plan, interval: &str) -> Result<String, BillingError> {
    if !matches!(interval, "month" | "year") {
        return Err(BillingError("Choose monthly or yearly.".into()));
    }
    let (Some(customer), Some(sub), Some(now)) =
        (&account.stripe_customer_id, &account.subscription_id, account.plan().and_then(self::plan))
    else {
        return Err(BillingError("You don't have a plan to change yet.".into()));
    };
    let every = account.plan_interval.as_deref().unwrap_or("month");
    if now.key == plan.key && every == interval {
        return Err(BillingError("That's your plan already.".into()));
    }
    let subscription = call(app, reqwest::Method::GET, &format!("subscriptions/{sub}"), &[]).await?;
    if let Some(schedule) = subscription["schedule"].as_str() {
        let s = call(app, reqwest::Method::GET, &format!("subscription_schedules/{schedule}"), &[]).await?;
        if let Some(at) = waiting_until(&s, OffsetDateTime::now_utc().unix_timestamp()) {
            return Err(BillingError(format!(
                "Your plan already changes on {}. Keep your plan first to choose another.",
                day(at)
            )));
        }
        // Done changing (Stripe lets a schedule go a second after its
        // change): nothing's lost letting it go now.
        call(app, reqwest::Method::POST, &format!("subscription_schedules/{schedule}/release"), &[]).await?;
    }
    let item = subscription["items"]["data"][0]["id"]
        .as_str()
        .ok_or_else(|| BillingError::broken("switch", "a subscription without an item"))?;
    let price = price(app, plan, interval).await?;
    let base = &app.config.app_url;
    // Where the page goes once it's confirmed: it says what happens, and
    // when.
    let mut thanks = format!("{base}/thanks?plan={}&interval={interval}", plan.key);
    if waits((now, every), (plan, interval)) {
        thanks.push_str("&later=1");
    }
    let form = [
        field("customer", customer),
        field("return_url", format!("{base}/account")),
        field("flow_data[type]", "subscription_update_confirm"),
        field("flow_data[subscription_update_confirm][subscription]", sub),
        field("flow_data[subscription_update_confirm][items][0][id]", item),
        field("flow_data[subscription_update_confirm][items][0][price]", &price),
        field("flow_data[subscription_update_confirm][items][0][quantity]", 1),
        field("flow_data[after_completion][type]", "redirect"),
        field("flow_data[after_completion][redirect][return_url]", thanks),
    ];
    let session = call(app, reqwest::Method::POST, "billing_portal/sessions", &form).await?;
    session["url"].as_str().map(str::to_owned).ok_or_else(|| BillingError::broken("switch", "no url"))
}

/// Call off `account`'s change waiting for the end of the period: the plan
/// goes on as it is. Written down at once (not when Stripe's webhook comes),
/// so the app and the account page show it straight away.
pub async fn keep(app: &App, account: &Account) -> Result<(), BillingError> {
    let (Some(sub), Some(_)) = (&account.subscription_id, account.plan()) else {
        return Err(BillingError("You don't have a plan yet.".into()));
    };
    let subscription = call(app, reqwest::Method::GET, &format!("subscriptions/{sub}"), &[]).await?;
    // Let go of, never cancelled: cancelling a schedule cancels its
    // subscription too.
    if let Some(schedule) = subscription["schedule"].as_str() {
        call(app, reqwest::Method::POST, &format!("subscription_schedules/{schedule}/release"), &[]).await?;
    }
    sync(app, sub).await
}

/// Whether a change from one price to another waits for the end of what's
/// paid for, as the portal is set up to (`scripts/stripe-setup.sh`): it
/// costs less each time, or it's billed more often (yearly to monthly).
pub fn waits(from: (&Plan, &str), to: (&Plan, &str)) -> bool {
    let cost = |(p, every): (&Plan, &str)| if every == "year" { p.year } else { p.month };
    cost(to) < cost(from) || (from.1 == "year" && to.1 == "month")
}

/// A date as people read it: "30 December 2026".
fn day(t: OffsetDateTime) -> String {
    t.format(time::macros::format_description!("[day padding:none] [month repr:long] [year]")).unwrap_or_default()
}

/// Stripe's customer portal for `account`: change plan, card, cancel.
pub async fn portal(app: &App, account: &Account) -> Result<String, BillingError> {
    let Some(customer) = &account.stripe_customer_id else {
        return Err(BillingError("You don't have a plan to manage yet.".into()));
    };
    let form = [field("customer", customer), field("return_url", format!("{}/account", app.config.app_url))];
    let session = call(app, reqwest::Method::POST, "billing_portal/sessions", &form).await?;
    session["url"].as_str().map(str::to_owned).ok_or_else(|| BillingError::broken("portal", "no url"))
}

/// End `account`'s subscription now (they're deleting their account).
pub async fn cancel_now(app: &App, account: &Account) -> Result<(), BillingError> {
    let Some(sub) = &account.subscription_id else { return Ok(()) };
    if account.plan().is_none() || app.config.stripe.is_none() {
        return Ok(());
    }
    call(app, reqwest::Method::DELETE, &format!("subscriptions/{sub}"), &[]).await.map(drop)
}

/// A webhook from Stripe: `Ok` once it's dealt with (Stripe sends it again
/// until it is), `Err(false)` if it isn't Stripe's, `Err(true)` if it
/// couldn't be dealt with now.
pub async fn webhook(app: &App, signature: Option<&str>, body: &[u8]) -> Result<(), bool> {
    let Ok(s) = stripe(app) else { return Err(false) };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    if !signed(&s.webhook_secret, signature.unwrap_or(""), body, now) {
        return Err(false);
    }
    let event: Value = serde_json::from_slice(body).map_err(|_| false)?;
    let kind = event["type"].as_str().unwrap_or("");
    handle(app, kind, &event["data"]["object"]).await.map_err(|e| {
        tracing::warn!("webhook {kind}: {}", e.0);
        true
    })
}

async fn handle(app: &App, kind: &str, object: &Value) -> Result<(), BillingError> {
    match kind {
        "checkout.session.completed" => {
            let account = object["client_reference_id"].as_str().and_then(|a| a.parse::<i64>().ok());
            if let (Some(account), Some(customer)) = (account, object["customer"].as_str()) {
                db::set_customer(&app.db, account, customer).await.map_err(|e| BillingError::broken("customer", e))?;
            }
            match object["subscription"].as_str() {
                Some(sub) => sync(app, sub).await,
                None => Ok(()),
            }
        }
        k if k.starts_with("customer.subscription.") => match object["id"].as_str() {
            Some(sub) => sync(app, sub).await,
            None => Ok(()),
        },
        _ => Ok(()),
    }
}

/// Fetch the subscription from Stripe and write down what it is now.
async fn sync(app: &App, sub_id: &str) -> Result<(), BillingError> {
    let sub = call(app, reqwest::Method::GET, &format!("subscriptions/{sub_id}"), &[]).await?;
    let mut state =
        read_subscription(&sub).ok_or_else(|| BillingError::broken("sync", format!("{sub_id} isn't a plan")))?;
    // A change waiting for the period's end (a move down): its schedule's
    // next phase.
    if let Some(schedule) = sub["schedule"].as_str() {
        let form = [field("expand[]", "phases.items.price")];
        let s = call(app, reqwest::Method::GET, &format!("subscription_schedules/{schedule}"), &form).await?;
        let now = OffsetDateTime::now_utc().unix_timestamp();
        state.next = next_phase(&s, now);
    }
    let customer = sub["customer"].as_str().unwrap_or("");
    let account = match db::account_by_customer(&app.db, customer).await.map_err(|e| BillingError::broken("sync", e))? {
        Some(a) => Some(a.id),
        None => sub["metadata"]["account_id"].as_str().and_then(|a| a.parse().ok()),
    };
    let Some(account) = account else {
        return Err(BillingError::broken("sync", format!("{sub_id}: no account for {customer}")));
    };
    db::set_customer(&app.db, account, customer).await.map_err(|e| BillingError::broken("sync", e))?;
    db::set_plan(&app.db, account, &state.as_plan()).await.map_err(|e| BillingError::broken("sync", e))?;
    tracing::info!(account, plan = state.plan, status = state.status, "plan");
    Ok(())
}

/// A subscription, as far as we care.
#[derive(Debug, PartialEq)]
struct Subscription {
    id: String,
    plan: String,
    interval: String,
    status: String,
    period_end: Option<OffsetDateTime>,
    cancels: bool,
    /// What it changes to at the end of the period, and when.
    next: Option<(String, String, OffsetDateTime)>,
}

impl Subscription {
    fn as_plan(&self) -> PlanState<'_> {
        PlanState {
            subscription_id: &self.id,
            plan: &self.plan,
            interval: &self.interval,
            status: &self.status,
            period_end: self.period_end,
            cancels: self.cancels,
            next: self.next.as_ref().map(|(p, i, at)| (p.as_str(), i.as_str(), *at)),
        }
    }
}

/// When a subscription schedule changes its subscription next, after `now`
/// (`None`: it has nothing left to change).
fn waiting_until(schedule: &Value, now: i64) -> Option<OffsetDateTime> {
    let t = schedule["phases"].as_array()?.iter().filter_map(|p| p["start_date"].as_i64()).find(|t| *t > now)?;
    OffsetDateTime::from_unix_timestamp(t).ok()
}

/// A subscription schedule's next phase, after `now`: the plan and interval
/// it changes to, and when (`None` if it isn't one of ours).
fn next_phase(schedule: &Value, now: i64) -> Option<(String, String, OffsetDateTime)> {
    let phase = schedule["phases"].as_array()?.iter().find(|p| p["start_date"].as_i64().is_some_and(|t| t > now))?;
    let key = phase["items"][0]["price"]["lookup_key"].as_str()?;
    let (plan, interval) = key.rsplit_once('_')?;
    plan_known(plan)?;
    let at = OffsetDateTime::from_unix_timestamp(phase["start_date"].as_i64()?).ok()?;
    Some((plan.to_owned(), interval.to_owned(), at))
}

/// Read one of our plans out of a Stripe subscription. Its period's end is
/// on its item (on the subscription itself in API versions before
/// 2025-03-31).
fn read_subscription(sub: &Value) -> Option<Subscription> {
    let item = &sub["items"]["data"][0];
    let key = item["price"]["lookup_key"].as_str()?;
    let (plan, interval) = key.rsplit_once('_')?;
    plan_known(plan)?;
    let end = item["current_period_end"].as_i64().or_else(|| sub["current_period_end"].as_i64());
    let cancels = sub["cancel_at_period_end"].as_bool().unwrap_or(false) || !sub["cancel_at"].is_null();
    Some(Subscription {
        id: sub["id"].as_str()?.to_owned(),
        plan: plan.to_owned(),
        interval: interval.to_owned(),
        status: sub["status"].as_str()?.to_owned(),
        period_end: end.and_then(|t| OffsetDateTime::from_unix_timestamp(t).ok()),
        cancels,
        next: None,
    })
}

fn plan_known(key: &str) -> Option<()> {
    plan(key).map(drop)
}

/// Whether a webhook's `Stripe-Signature` is Stripe's, for this body,
/// signed in the last five minutes.
fn signed(secret: &str, header: &str, body: &[u8], now: i64) -> bool {
    let mut t = None;
    let mut sigs = Vec::new();
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", v)) => t = v.parse::<i64>().ok(),
            Some(("v1", v)) => sigs.extend(hex(v)),
            _ => {}
        }
    }
    let Some(t) = t else { return false };
    if (now - t).abs() > 300 {
        return false;
    }
    sigs.iter().any(|sig| {
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key");
        mac.update(t.to_string().as_bytes());
        mac.update(b".");
        mac.update(body);
        mac.verify_slice(sig).is_ok()
    })
}

fn hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_at_the_period_end_is_its_schedule_next_phase() {
        let schedule = serde_json::json!({ "phases": [
            { "start_date": 1_000, "items": [{ "price": { "lookup_key": "pro_year" } }] },
            { "start_date": 5_000, "items": [{ "price": { "lookup_key": "plus_month" } }] },
        ]});
        let (plan, interval, at) = next_phase(&schedule, 2_000).unwrap();
        assert_eq!((plan.as_str(), interval.as_str(), at.unix_timestamp()), ("plus", "month", 5_000));
        // Past its last phase, or a price that isn't one of ours: none.
        assert_eq!(next_phase(&schedule, 6_000), None);
        let other = serde_json::json!({ "phases": [{ "start_date": 5_000, "items": [{ "price": { "lookup_key": "gold_month" } }] }] });
        assert_eq!(next_phase(&other, 2_000), None);
        // Still to change (whatever to), or done: the portal's schedule for
        // a move down lets go a second after it.
        assert_eq!(waiting_until(&other, 2_000).map(|t| t.unix_timestamp()), Some(5_000));
        let done = serde_json::json!({ "phases": [{ "start_date": 1_000 }, { "start_date": 5_000 }] });
        assert_eq!(waiting_until(&done, 5_000), None);
    }

    #[test]
    fn a_move_down_waits_for_the_end_of_the_period() {
        let (plus, pro) = (plan("plus").unwrap(), plan("pro").unwrap());
        // Up: at once.
        assert!(!waits((plus, "month"), (pro, "month")));
        assert!(!waits((plus, "month"), (plus, "year")));
        assert!(!waits((pro, "month"), (plus, "year")), "billed less often, and more each time");
        assert!(!waits((plus, "year"), (pro, "year")));
        // Down: at the end of the period.
        assert!(waits((pro, "month"), (plus, "month")));
        assert!(waits((plus, "year"), (plus, "month")));
        assert!(waits((plus, "year"), (pro, "month")), "billed more often");
        assert!(waits((pro, "year"), (plus, "year")));
    }

    #[test]
    fn dates_read_plainly() {
        let t = OffsetDateTime::from_unix_timestamp(1_798_657_698).unwrap();
        assert_eq!(day(t), "30 December 2026");
    }

    fn sign(secret: &str, t: i64, body: &[u8]) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{t}.").as_bytes());
        mac.update(body);
        let sig: String = mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect();
        format!("t={t},v1={sig}")
    }

    #[test]
    fn only_stripe_signatures_count() {
        let body = br#"{"type":"customer.subscription.updated"}"#;
        let now = 1_700_000_000;
        let good = sign("whsec_test", now, body);
        assert!(signed("whsec_test", &good, body, now));
        assert!(signed("whsec_test", &good, body, now + 299));
        assert!(!signed("whsec_test", &good, body, now + 301), "too old");
        assert!(!signed("whsec_other", &good, body, now), "another secret");
        assert!(!signed("whsec_test", &good, b"{}", now), "another body");
        assert!(!signed("whsec_test", "t=1700000000", body, now));
        assert!(!signed("whsec_test", "", body, now));
        // Stripe sends more than one v1 while a secret is being rolled.
        let both = format!("{},v1=00ff", good);
        assert!(signed("whsec_test", &both, body, now));
    }

    #[test]
    fn a_subscription_is_read_from_its_item() {
        let sub = serde_json::json!({
            "id": "sub_1",
            "status": "active",
            "customer": "cus_1",
            "cancel_at_period_end": false,
            "cancel_at": null,
            "items": {"data": [{"current_period_end": 1_800_000_000, "price": {"lookup_key": "plus_year"}}]}
        });
        let s = read_subscription(&sub).unwrap();
        assert_eq!(
            (s.plan.as_str(), s.interval.as_str(), s.status.as_str(), s.cancels),
            ("plus", "year", "active", false)
        );
        assert_eq!(s.period_end.unwrap().unix_timestamp(), 1_800_000_000);

        let mut cancelling = sub.clone();
        cancelling["cancel_at_period_end"] = true.into();
        assert!(read_subscription(&cancelling).unwrap().cancels);

        let mut other = sub;
        other["items"]["data"][0]["price"]["lookup_key"] = "something_else".into();
        assert_eq!(read_subscription(&other), None);
    }

    #[test]
    fn money_reads_plainly() {
        assert_eq!(plan("pro").unwrap().storage, 1_000_000_000_000);
        assert!(plan("max").is_none());
        assert_eq!(yearly_saving(), 17);
        assert_eq!(storage(500_000_000_000), "500 GB");
        assert_eq!(storage(1_000_000_000_000), "1 TB");
    }
}
