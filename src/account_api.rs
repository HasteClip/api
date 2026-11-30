//! What the app calls about its account (see `auth.rs` for signing in):
//!
//! - `POST /v1/auth/token`: its one-time code (and PKCE secret) for its
//!   token. Its old uploader token comes along, so its shared clips join
//!   the account.
//! - `POST /v1/auth/sign-out`: forget this token.
//! - `GET /v1/me`: who it's signed in as, the plan, the links' room.
//! - `GET /v1/plans`: the plans, for the app's plans page (no token).
//! - `POST /v1/billing/checkout`, `/v1/billing/manage`: a Stripe page to
//!   open in the browser, to buy a plan or manage it.
//! - `POST /v1/billing/webhook`: Stripe, telling us about subscriptions.

use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::api::ApiError;
use crate::billing::{self, PLANS, Plan};
use crate::db::accounts::{self as db, Account, Session};
use crate::{App, auth, ids};

/// An app signed in to an account, from its token.
pub struct Signed {
    pub session: Session,
    pub account: Account,
}

impl FromRequestParts<Arc<App>> for Signed {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, ApiError> {
        let out = || ApiError::new(StatusCode::UNAUTHORIZED, "You're signed out. Sign in again.");
        let token = bearer(parts).ok_or_else(out)?;
        let session = db::session(&app.db, &ids::token_hash(token), "app").await?.ok_or_else(out)?;
        let account = db::account(&app.db, session.account_id).await?.ok_or_else(out)?;
        Ok(Self { session, account })
    }
}

pub fn bearer(parts: &Parts) -> Option<&str> {
    parts
        .headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
}

#[derive(Deserialize)]
pub struct TokenRequest {
    code: String,
    code_verifier: String,
    redirect_uri: String,
    /// The token the app shared clips with before it signed in, if any.
    uploader_token: Option<String>,
}

#[derive(Serialize)]
pub struct Token {
    token: String,
    email: String,
}

pub async fn token(State(app): State<Arc<App>>, Json(t): Json<TokenRequest>) -> Result<Json<Token>, ApiError> {
    match auth::exchange(&app, &t.code, &t.code_verifier, &t.redirect_uri, t.uploader_token.as_deref()).await? {
        Some((token, account)) => {
            tracing::info!(account = account.id, "an app signed in");
            Ok(Json(Token { token, email: account.email }))
        }
        None => Err(ApiError::new(StatusCode::BAD_REQUEST, "Signing in didn't finish in time. Click Sign in again.")),
    }
}

pub async fn sign_out(State(app): State<Arc<App>>, signed: Signed) -> Result<StatusCode, ApiError> {
    db::delete_session(&app.db, signed.account.id, signed.session.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub struct Me {
    email: String,
    /// The plan they have now; `None` on Free.
    plan: Option<MyPlan>,
    links: MyLinks,
    /// Whether they've been to Checkout before (so there's a portal).
    manageable: bool,
    /// Where their account page is.
    account_url: String,
}

#[derive(Serialize)]
pub struct MyPlan {
    key: &'static str,
    name: &'static str,
    /// `month` or `year`.
    interval: String,
    storage: i64,
    /// When it renews, or ends if `cancels`.
    period_end: Option<String>,
    cancels: bool,
    /// The last payment failed and Stripe is still trying.
    past_due: bool,
    /// A change waiting for the end of what's paid for.
    next: Option<NextPlan>,
}

#[derive(Serialize)]
pub struct NextPlan {
    key: &'static str,
    name: &'static str,
    interval: String,
    at: String,
}

#[derive(Serialize)]
pub struct MyLinks {
    /// Bytes shared now, from every computer.
    used: i64,
    limit: i64,
    /// Links never stop working (a plan).
    never_expire: bool,
}

fn rfc3339(t: Option<OffsetDateTime>) -> Option<String> {
    t.and_then(|t| t.format(&Rfc3339).ok())
}

pub async fn me(State(app): State<Arc<App>>, signed: Signed) -> Result<Json<Me>, ApiError> {
    let a = signed.account;
    let (used, _) = db::usage(&app.db, a.id).await?;
    let plan = a.plan().and_then(billing::plan);
    Ok(Json(Me {
        plan: plan.map(|p| MyPlan {
            key: p.key,
            name: p.name,
            interval: a.plan_interval.clone().unwrap_or_default(),
            storage: p.storage,
            period_end: rfc3339(a.plan_period_end),
            cancels: a.plan_cancels,
            past_due: a.plan_status.as_deref() == Some("past_due"),
            next: a.plan_next.as_deref().and_then(billing::plan).zip(a.plan_next_at).map(|(n, at)| NextPlan {
                key: n.key,
                name: n.name,
                interval: a.plan_next_interval.clone().unwrap_or_default(),
                at: rfc3339(Some(at)).unwrap_or_default(),
            }),
        }),
        links: MyLinks { used, limit: link_room(&app, plan), never_expire: plan.is_some() },
        manageable: a.stripe_customer_id.is_some(),
        account_url: app.config.app_url.clone(),
        email: a.email,
    }))
}

/// How much an account can have shared at once: the free limit, or its
/// plan's storage.
pub fn link_room(app: &App, plan: Option<&Plan>) -> i64 {
    plan.map_or(app.config.limits.uploader_bytes, |p| p.storage.max(app.config.limits.uploader_bytes))
}

#[derive(Serialize)]
pub struct Plans {
    plans: &'static [Plan],
    /// Whether they can be bought from here now.
    buyable: bool,
    /// Where people sign in (the app opens `/authorize` there).
    account_url: String,
}

pub async fn plans(State(app): State<Arc<App>>) -> Json<Plans> {
    Json(Plans { plans: &PLANS, buyable: app.config.stripe.is_some(), account_url: app.config.app_url.clone() })
}

#[derive(Deserialize)]
pub struct Buy {
    plan: String,
    interval: String,
}

#[derive(Serialize)]
pub struct Page {
    url: String,
}

pub async fn checkout(State(app): State<Arc<App>>, signed: Signed, Json(b): Json<Buy>) -> Result<Json<Page>, ApiError> {
    let plan = billing::plan(&b.plan).ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "There's no such plan."))?;
    billing::checkout(&app, &signed.account, plan, &b.interval)
        .await
        .map(|url| Json(Page { url }))
        .map_err(|e| ApiError::new(StatusCode::CONFLICT, e.0))
}

/// Change plan (or monthly to yearly, or back): Stripe's page confirming
/// it.
pub async fn switch(State(app): State<Arc<App>>, signed: Signed, Json(b): Json<Buy>) -> Result<Json<Page>, ApiError> {
    let plan = billing::plan(&b.plan).ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "There's no such plan."))?;
    billing::switch(&app, &signed.account, plan, &b.interval)
        .await
        .map(|url| Json(Page { url }))
        .map_err(|e| ApiError::new(StatusCode::CONFLICT, e.0))
}

/// Call off a change waiting for the end of the period.
pub async fn keep(State(app): State<Arc<App>>, signed: Signed) -> Result<StatusCode, ApiError> {
    billing::keep(&app, &signed.account)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|e| ApiError::new(StatusCode::CONFLICT, e.0))
}

pub async fn manage(State(app): State<Arc<App>>, signed: Signed) -> Result<Json<Page>, ApiError> {
    billing::portal(&app, &signed.account)
        .await
        .map(|url| Json(Page { url }))
        .map_err(|e| ApiError::new(StatusCode::CONFLICT, e.0))
}

pub async fn webhook(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> StatusCode {
    let signature = headers.get("stripe-signature").and_then(|v| v.to_str().ok());
    match billing::webhook(&app, signature, &body).await {
        Ok(()) => StatusCode::OK,
        Err(false) => StatusCode::BAD_REQUEST,
        // Stripe tries again later.
        Err(true) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}
