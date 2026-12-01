//! The web app, `clips.hasteclip.com`: signing in (for the desktop app too,
//! see `auth.rs`), the account, and plans. It's a single-page app (`web/`,
//! built into this binary) that talks to the JSON under `/api/` here, with
//! a few steps that have to be the server's own, because they send the
//! browser elsewhere or set its cookie on the way:
//!
//! - `/authorize`: the desktop app asking to be signed in. Into the web
//!   app's sign-in, or "Sign in on this computer?" when already signed in.
//! - `/login/email`: the link in a sign-in email.
//! - `/oauth/<provider>` and its `/callback`: Google and Discord.
//!
//! The signed-in browser's cloud clips are under `/api/cloud/…`, through the
//! same functions the desktop app's `/v1/cloud/…` use (`cloud.rs`): their
//! pictures and videos come decrypted, for the owner only, never kept by
//! Cloudflare.
//!
//! No scripts but our own, nothing tracked. Two cookies, both `HttpOnly`
//! and `SameSite=Lax`, on this host only: the session (`hc_session`), and a
//! random one that ties an emailed sign-in link to the browser that asked
//! for it (`hc_browser`). JSON that changes something is only taken with
//! `Content-Type: application/json` from this site's own `Origin`, which
//! no other site can make a browser send.

use std::sync::Arc;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::auth::{self, After, Checked, Link, Provider, Refused};
use crate::billing::{self, PLANS};
use crate::db::accounts::{self as db, Account, Session};
use crate::{App, ids};

const SESSION: &str = "hc_session";
const BROWSER: &str = "hc_browser";

// Who's visiting.

fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_owned())
}

fn set_cookie(app: &App, res: &mut Response, name: &str, value: &str, days: i64) {
    let secure = if app.config.app_url.starts_with("https://") { "; Secure" } else { "" };
    let c = format!("{name}={value}; Path=/; Max-Age={}; HttpOnly; SameSite=Lax{secure}", days * 24 * 60 * 60);
    if let Ok(v) = HeaderValue::from_str(&c) {
        res.headers_mut().append(header::SET_COOKIE, v);
    }
}

/// The browser's account, if it's signed in.
async fn signed_in(app: &App, headers: &HeaderMap) -> sqlx::Result<Option<(Session, Account)>> {
    let Some(token) = cookie(headers, SESSION) else { return Ok(None) };
    let Some(session) = db::session(&app.db, &ids::token_hash(&token), "web").await? else { return Ok(None) };
    let Some(account) = db::account(&app.db, session.account_id).await? else { return Ok(None) };
    Ok(Some((session, account)))
}

fn user_agent(headers: &HeaderMap) -> &str {
    headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("")
}

/// A path in the web app to go to next: only ever one of ours.
fn safe_next(next: Option<&str>) -> Option<String> {
    let n = next?.trim();
    (n.starts_with('/') && !n.starts_with("//") && !n.contains('\\') && n.len() < 300).then(|| n.to_owned())
}

/// `?a=1&b=2` (or nothing), the values encoded, the empty ones left out.
fn query(pairs: &[(&str, &str)]) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs.iter().filter(|(_, v)| !v.is_empty()) {
        q.append_pair(k, v);
    }
    match q.finish() {
        s if s.is_empty() => s,
        s => format!("?{s}"),
    }
}

// Responses.

/// Send the browser on: into the web app, or to another site.
fn see(to: &str) -> Response {
    let mut res = StatusCode::SEE_OTHER.into_response();
    if let Ok(v) = HeaderValue::from_str(to) {
        res.headers_mut().insert(header::LOCATION, v);
    }
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// The web app's page saying why signing in didn't go on (`why`, and the
/// provider it was about, if any).
fn problem(why: &str, provider: Option<Provider>) -> Response {
    see(&format!("/problem{}", query(&[("why", why), ("provider", provider.map_or("", |p| p.key()))])))
}

/// An answer the web app shows as it is: `{"error": "…"}`.
fn error(status: StatusCode, message: &str) -> Response {
    let mut res = (status, Json(json!({ "error": message }))).into_response();
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

fn broken(e: impl std::fmt::Display) -> Response {
    tracing::error!("web: {e}");
    error(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on our side. Try again in a bit.")
}

fn signed_out() -> Response {
    error(StatusCode::UNAUTHORIZED, "You're signed out.")
}

fn json<T: Serialize>(value: &T) -> Response {
    let mut res = Json(value).into_response();
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// JSON that changes something: from this site's own pages, as JSON.
/// A form on another site can't send `application/json`, and a script on
/// one can't without our say-so (CORS), so this is all CSRF needs.
fn from_us(app: &App, headers: &HeaderMap) -> bool {
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    let json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("application/json"));
    origin.is_some_and(|o| o.trim_end_matches('/') == app.config.app_url) && json
}

fn forbidden() -> Response {
    error(StatusCode::FORBIDDEN, "Use the buttons on this site to do that.")
}

/// A new session for this browser, and where to go now that it's signed
/// in: the desktop app waiting on it (its address on this computer, with
/// its one-time code), or a page here. A request that took too long goes
/// to the page saying so.
async fn sign_in_browser(
    app: &App,
    account: &Account,
    after: After,
    headers: &HeaderMap,
) -> Result<(String, String), Box<Response>> {
    let token = auth::web_session(app, account.id, user_agent(headers)).await.map_err(|e| Box::new(broken(e)))?;
    let to = match after.request {
        Some(r) => match db::request(&app.db, &r).await.map_err(|e| Box::new(broken(e)))? {
            Some(request) => auth::grant(app, account.id, &request).await.map_err(|e| Box::new(broken(e)))?,
            None => "/problem?why=request-expired".to_owned(),
        },
        None => safe_next(after.next.as_deref()).unwrap_or_else(|| "/".into()),
    };
    Ok((token, to))
}

// The server's own steps.

#[derive(Deserialize)]
pub struct AuthorizeQuery {
    redirect_uri: String,
    code_challenge: String,
    code_challenge_method: Option<String>,
    state: String,
    device: Option<String>,
}

/// Where the desktop app sends the browser to sign in: into the web app's
/// sign-in, or its "Sign in on this computer?" when already signed in.
pub async fn authorize(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<AuthorizeQuery>) -> Response {
    let fine = auth::loopback(&q.redirect_uri)
        && q.code_challenge_method.as_deref().is_none_or(|m| m == "S256")
        && q.code_challenge.len() == 43
        && !q.state.is_empty()
        && q.state.len() <= 200;
    if !fine {
        return problem("bad-request", None);
    }
    let request = db::Request {
        id: auth::random(24),
        redirect_uri: q.redirect_uri,
        code_challenge: q.code_challenge,
        state: q.state,
        device: auth::device_name(q.device.as_deref().unwrap_or("")),
    };
    if let Err(e) = db::add_request(&app.db, &request).await {
        tracing::error!("web: {e}");
        return problem("broken", None);
    }
    match signed_in(&app, &headers).await {
        Ok(Some(_)) => see(&format!("/authorize/{}", request.id)),
        Ok(None) => see(&format!("/login{}", query(&[("r", &request.id)]))),
        Err(e) => {
            tracing::error!("web: {e}");
            problem("broken", None)
        }
    }
}

#[derive(Deserialize)]
pub struct LinkQuery {
    t: String,
}

/// The link in a sign-in email: signs in the browser that asked for it.
pub async fn email_link(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<LinkQuery>) -> Response {
    match auth::follow_link(&app, &q.t, cookie(&headers, BROWSER).as_deref()).await {
        Ok(Link::SignedIn(account, after)) => match sign_in_browser(&app, &account, after, &headers).await {
            Ok((token, to)) => {
                let mut res = see(&to);
                set_cookie(&app, &mut res, SESSION, &token, i64::from(db::WEB_SESSION_DAYS));
                res
            }
            Err(_) => problem("broken", None),
        },
        Ok(Link::Elsewhere) => problem("link-elsewhere", None),
        Ok(Link::Expired) => problem("link-expired", None),
        Err(e) => {
            tracing::error!("web: {e}");
            problem("broken", None)
        }
    }
}

#[derive(Deserialize)]
pub struct OauthQuery {
    r: Option<String>,
    next: Option<String>,
    link: Option<String>,
}

pub async fn oauth_start(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(provider): Path<String>,
    Query(q): Query<OauthQuery>,
) -> Response {
    let Some(p) = Provider::from_key(&provider).filter(|p| p.app(&app).is_some()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let link_to = if q.link.is_some() {
        match signed_in(&app, &headers).await {
            Ok(Some((_, a))) => Some(a.id),
            Ok(None) => return see("/login"),
            Err(_) => return problem("broken", Some(p)),
        }
    } else {
        None
    };
    let (browser, new_browser) = match cookie(&headers, BROWSER) {
        Some(b) => (b, false),
        None => (auth::random(32), true),
    };
    let state = auth::random(32);
    let verifier = auth::random(64);
    let saved = db::add_oauth_state(
        &app.db,
        &state,
        &db::OauthState {
            provider: p.key().into(),
            verifier: verifier.clone(),
            request_id: q.r.filter(|r| !r.is_empty()),
            next: safe_next(q.next.as_deref()),
            link_to,
            browser_hash: ids::token_hash(&browser),
        },
    )
    .await;
    if saved.is_err() {
        return problem("broken", Some(p));
    }
    let Some(to) = p.authorize_url(&app, &state, &verifier) else { return StatusCode::NOT_FOUND.into_response() };
    let mut res = see(&to);
    if new_browser {
        set_cookie(&app, &mut res, BROWSER, &browser, 365);
    }
    res
}

#[derive(Deserialize)]
pub struct OauthBack {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

pub async fn oauth_back(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(provider): Path<String>,
    Query(q): Query<OauthBack>,
) -> Response {
    let Some(p) = Provider::from_key(&provider) else { return StatusCode::NOT_FOUND.into_response() };
    let start_again = || problem("oauth-unfinished", Some(p));
    let (Some(code), Some(state)) = (q.code, q.state) else {
        if q.error.is_some() {
            return start_again();
        }
        return StatusCode::BAD_REQUEST.into_response();
    };
    let saved = match db::take_oauth_state(&app.db, &state).await {
        Ok(Some(s)) if s.provider == p.key() => s,
        Ok(_) => return start_again(),
        Err(_) => return problem("broken", Some(p)),
    };
    // Back in another browser than the one that left: not signed in here.
    if cookie(&headers, BROWSER).is_none_or(|b| ids::token_hash(&b) != saved.browser_hash) {
        return start_again();
    }
    let person = match p.person(&app, &code, &saved.verifier).await {
        Ok(person) => person,
        Err(e) => {
            tracing::warn!("signing in with {}: {e}", p.name());
            return start_again();
        }
    };
    let account_id = match auth::provider_account(&app, p, &person, saved.link_to).await {
        Ok(id) => id,
        Err(Refused::Unverified) => return problem("unverified", Some(p)),
        Err(Refused::Taken) => return problem("taken", Some(p)),
        Err(Refused::Broken) => return problem("broken", Some(p)),
    };
    // Linking from the account page: back there, still signed in as before.
    if saved.link_to.is_some() {
        return see("/account?linked=1");
    }
    match db::account(&app.db, account_id).await {
        Ok(Some(account)) if account.banned_at.is_none() => {
            let after = After { request: saved.request_id, next: saved.next };
            match sign_in_browser(&app, &account, after, &headers).await {
                Ok((token, to)) => {
                    let mut res = see(&to);
                    set_cookie(&app, &mut res, SESSION, &token, i64::from(db::WEB_SESSION_DAYS));
                    res
                }
                Err(_) => problem("broken", Some(p)),
            }
        }
        Ok(Some(_)) => problem("banned", None),
        Ok(None) => start_again(),
        Err(_) => problem("broken", Some(p)),
    }
}

// The JSON the web app reads.

#[derive(Serialize)]
struct Config {
    /// Google and Discord, where they're set up.
    providers: Vec<ProviderInfo>,
    plans: &'static [billing::Plan],
    /// How much less a year costs than twelve months, in percent.
    yearly_saving: i64,
    /// Whether plans can be bought here now.
    buyable: bool,
    /// How long a clip stays in Recently deleted, in days.
    deleted_days: i32,
    /// How long an unwatched link stays up without a plan, in days (`None`:
    /// for good).
    link_days: Option<i32>,
    /// How long an emailed sign-in code works, in minutes.
    code_minutes: i32,
}

#[derive(Serialize)]
struct ProviderInfo {
    key: &'static str,
    name: &'static str,
}

fn providers(app: &App) -> Vec<ProviderInfo> {
    [Provider::Google, Provider::Discord]
        .into_iter()
        .filter(|p| p.app(app).is_some())
        .map(|p| ProviderInfo { key: p.key(), name: p.name() })
        .collect()
}

/// What the web app needs before anyone's signed in.
pub async fn config(State(app): State<Arc<App>>) -> Response {
    json(&Config {
        providers: providers(&app),
        plans: &PLANS,
        yearly_saving: billing::yearly_saving(),
        buyable: app.config.stripe.is_some(),
        deleted_days: crate::db::cloud::DELETED_DAYS,
        link_days: app.config.retention_days,
        code_minutes: db::CODE_MINUTES,
    })
}

#[derive(Serialize)]
struct AccountInfo {
    email: String,
    plan: Option<PlanInfo>,
    /// When the last plan ended (its links get 90 days from then).
    plan_ended_at: Option<String>,
    /// They've been to Checkout: there's a plan, cards and receipts to manage.
    manageable: bool,
    sessions: Vec<SessionInfo>,
    identities: Vec<IdentityInfo>,
    /// Shared links that stop working if the account is deleted.
    links: usize,
}

#[derive(Serialize)]
struct PlanInfo {
    key: &'static str,
    name: &'static str,
    /// `month` or `year`.
    interval: String,
    storage: i64,
    month: i64,
    year: i64,
    period_end: Option<String>,
    cancels: bool,
    past_due: bool,
    /// A change waiting for the end of what's paid for.
    next: Option<NextInfo>,
}

#[derive(Serialize)]
struct NextInfo {
    key: &'static str,
    name: &'static str,
    interval: String,
    at: String,
}

#[derive(Serialize)]
struct SessionInfo {
    id: i64,
    /// HasteClip on a computer (else a browser).
    app: bool,
    name: String,
    last_used: Option<String>,
    /// This browser.
    current: bool,
}

#[derive(Serialize)]
struct IdentityInfo {
    key: &'static str,
    name: &'static str,
    /// The email it gave, when it's linked.
    email: Option<String>,
    /// Whether it can be linked here (it's set up).
    can_link: bool,
}

fn rfc3339(t: Option<OffsetDateTime>) -> Option<String> {
    t.and_then(|t| t.format(&Rfc3339).ok())
}

/// The signed-in browser's account, for its page.
pub async fn account(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let (session, a) = match signed_in(&app, &headers).await {
        Ok(Some(s)) => s,
        Ok(None) => return signed_out(),
        Err(e) => return broken(e),
    };
    let (sessions, identities, clips) = match tokio::try_join!(
        db::sessions_of(&app.db, a.id),
        db::identities_of(&app.db, a.id),
        crate::db::clips_of_account(&app.db, a.id)
    ) {
        Ok(x) => x,
        Err(e) => return broken(e),
    };
    let plan = a.plan().and_then(billing::plan).map(|p| PlanInfo {
        key: p.key,
        name: p.name,
        interval: a.plan_interval.clone().unwrap_or_default(),
        storage: p.storage,
        month: p.month,
        year: p.year,
        period_end: rfc3339(a.plan_period_end),
        cancels: a.plan_cancels,
        past_due: a.plan_status.as_deref() == Some("past_due"),
        next: a.plan_next.as_deref().and_then(billing::plan).zip(a.plan_next_at).map(|(n, at)| NextInfo {
            key: n.key,
            name: n.name,
            interval: a.plan_next_interval.clone().unwrap_or_default(),
            at: rfc3339(Some(at)).unwrap_or_default(),
        }),
    });
    let identities = [Provider::Google, Provider::Discord]
        .into_iter()
        .filter_map(|p| {
            let email = identities.iter().find(|i| i.provider == p.key()).map(|i| i.email.clone());
            let can_link = p.app(&app).is_some();
            (email.is_some() || can_link).then_some(IdentityInfo { key: p.key(), name: p.name(), email, can_link })
        })
        .collect();
    let mut res = json(&AccountInfo {
        plan,
        plan_ended_at: rfc3339(a.plan_ended_at),
        manageable: a.stripe_customer_id.is_some(),
        sessions: sessions
            .into_iter()
            .map(|s| SessionInfo {
                current: s.id == session.id,
                app: s.kind == "app",
                id: s.id,
                name: s.device,
                last_used: rfc3339(Some(s.last_used_at)),
            })
            .collect(),
        identities,
        links: clips.iter().filter(|c| c.is_ready()).count(),
        email: a.email,
    });
    // The page asks for this whenever it opens: the cookie gets its days
    // again, as the session does while it's used (else someone in every
    // day is signed out once the first ones run out).
    if let Some(token) = cookie(&headers, SESSION) {
        set_cookie(&app, &mut res, SESSION, &token, i64::from(db::WEB_SESSION_DAYS));
    }
    res
}

/// A desktop app's request to sign in: which computer it's on, while it's
/// still waiting.
pub async fn request(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    match db::request(&app.db, &id).await {
        Ok(Some(r)) => json(&json!({ "device": r.device })),
        Ok(None) => {
            error(StatusCode::NOT_FOUND, "Sign-in took too long. Go back to HasteClip and click Sign in again.")
        }
        Err(e) => broken(e),
    }
}

/// "Sign in on this computer?" Yes: where to send the browser (the desktop
/// app's own address, with its one-time code).
pub async fn allow(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let account = match signed_in(&app, &headers).await {
        Ok(Some((_, a))) => a,
        Ok(None) => return signed_out(),
        Err(e) => return broken(e),
    };
    match db::request(&app.db, &id).await {
        Ok(Some(request)) => match auth::grant(&app, account.id, &request).await {
            Ok(to) => json(&json!({ "to": to })),
            Err(e) => broken(e),
        },
        Ok(None) => {
            error(StatusCode::NOT_FOUND, "Sign-in took too long. Go back to HasteClip and click Sign in again.")
        }
        Err(e) => broken(e),
    }
}

#[derive(Deserialize)]
pub struct EmailForm {
    email: String,
    #[serde(default)]
    request: String,
    #[serde(default)]
    next: String,
}

/// Email a sign-in code (and its link). The browser gets its `hc_browser`
/// cookie now if it has none, so the link works here.
pub async fn send_code(State(app): State<Arc<App>>, headers: HeaderMap, Json(f): Json<EmailForm>) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let Some(email) = auth::email(&f.email) else {
        return error(StatusCode::BAD_REQUEST, "That doesn't look like an email address.");
    };
    let (browser, new_browser) = match cookie(&headers, BROWSER) {
        Some(b) => (b, false),
        None => (auth::random(32), true),
    };
    let request = Some(f.request.as_str()).filter(|r| !r.is_empty());
    let next = safe_next(Some(&f.next));
    if let Err(e) = auth::send_code(&app, &email, &browser, request, next.as_deref()).await {
        return error(StatusCode::TOO_MANY_REQUESTS, &e);
    }
    let mut res = json(&json!({ "email": email }));
    if new_browser {
        set_cookie(&app, &mut res, BROWSER, &browser, 365);
    }
    res
}

#[derive(Deserialize)]
pub struct CodeForm {
    email: String,
    code: String,
}

/// A typed code. Right: this browser's signed in, and where to go now.
pub async fn check_code(State(app): State<Arc<App>>, headers: HeaderMap, Json(f): Json<CodeForm>) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let Some(email) = auth::email(&f.email) else {
        return error(StatusCode::BAD_REQUEST, "Start again with your email address.");
    };
    let wrong = |m: &str| error(StatusCode::UNPROCESSABLE_ENTITY, m);
    match auth::check_code(&app, &email, &f.code).await {
        Ok(Checked::Right(account, after)) => {
            if account.banned_at.is_some() {
                return error(
                    StatusCode::FORBIDDEN,
                    "This account can't sign in: it was closed for breaking HasteClip's rules.",
                );
            }
            match sign_in_browser(&app, &account, after, &headers).await {
                Ok((token, to)) => {
                    let mut res = json(&json!({ "to": to }));
                    set_cookie(&app, &mut res, SESSION, &token, i64::from(db::WEB_SESSION_DAYS));
                    res
                }
                Err(res) => *res,
            }
        }
        Ok(Checked::Wrong { left }) => wrong(&match left {
            1 => "That code isn't right. One more try, then you'll need a new code.".to_owned(),
            n => format!("That code isn't right. {n} tries left."),
        }),
        Ok(Checked::Expired) => wrong("That code doesn't work anymore. Send a new one below."),
        Ok(Checked::Locked) => wrong(
            "Too many wrong codes for this address today. Use the link in the newest email (in this browser), or try \
             again tomorrow.",
        ),
        Err(e) => broken(e),
    }
}

/// Sign this browser out.
pub async fn sign_out(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    if let Some(token) = cookie(&headers, SESSION)
        && let Err(e) = db::delete_session_by_token(&app.db, &ids::token_hash(&token)).await
    {
        return broken(e);
    }
    let mut res = StatusCode::NO_CONTENT.into_response();
    set_cookie(&app, &mut res, SESSION, "", 0);
    res
}

/// Sign out one of the account's apps or browsers (this one too).
pub async fn sign_out_session(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<i64>) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let (session, account) = match signed_in(&app, &headers).await {
        Ok(Some(s)) => s,
        Ok(None) => return signed_out(),
        Err(e) => return broken(e),
    };
    if let Err(e) = db::delete_session(&app.db, account.id, id).await {
        return broken(e);
    }
    let mut res = StatusCode::NO_CONTENT.into_response();
    if id == session.id {
        set_cookie(&app, &mut res, SESSION, "", 0);
    }
    res
}

/// Unlink Google or Discord. Codes to their email always work, so it never
/// locks anyone out.
pub async fn unlink(State(app): State<Arc<App>>, headers: HeaderMap, Path(provider): Path<String>) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let Some(p) = Provider::from_key(&provider) else {
        return error(StatusCode::NOT_FOUND, "There's no such thing to unlink.");
    };
    match signed_in(&app, &headers).await {
        Ok(Some((_, account))) => match db::remove_identity(&app.db, account.id, p.key()).await {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(e) => broken(e),
        },
        Ok(None) => signed_out(),
        Err(e) => broken(e),
    }
}

#[derive(Deserialize)]
pub struct Buy {
    plan: String,
    interval: String,
}

/// A Checkout page to open, to buy a plan. Someone with one already is
/// told to change it under Manage plan, so nobody pays for two.
pub async fn checkout(State(app): State<Arc<App>>, headers: HeaderMap, Json(b): Json<Buy>) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let account = match signed_in(&app, &headers).await {
        Ok(Some((_, a))) => a,
        Ok(None) => return signed_out(),
        Err(e) => return broken(e),
    };
    let Some(plan) = billing::plan(&b.plan) else { return error(StatusCode::BAD_REQUEST, "There's no such plan.") };
    match billing::checkout(&app, &account, plan, &b.interval).await {
        Ok(url) => json(&json!({ "url": url })),
        Err(e) => error(StatusCode::CONFLICT, &e.0),
    }
}

/// Change plan (or monthly to yearly, or back): Stripe's page confirming
/// it.
pub async fn switch(State(app): State<Arc<App>>, headers: HeaderMap, Json(b): Json<Buy>) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let account = match signed_in(&app, &headers).await {
        Ok(Some((_, a))) => a,
        Ok(None) => return signed_out(),
        Err(e) => return broken(e),
    };
    let Some(plan) = billing::plan(&b.plan) else { return error(StatusCode::BAD_REQUEST, "There's no such plan.") };
    match billing::switch(&app, &account, plan, &b.interval).await {
        Ok(url) => json(&json!({ "url": url })),
        Err(e) => error(StatusCode::CONFLICT, &e.0),
    }
}

/// Call off a change waiting for the end of the period.
pub async fn keep(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let account = match signed_in(&app, &headers).await {
        Ok(Some((_, a))) => a,
        Ok(None) => return signed_out(),
        Err(e) => return broken(e),
    };
    match billing::keep(&app, &account).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => error(StatusCode::CONFLICT, &e.0),
    }
}

/// Stripe's customer portal: card, receipts, cancelling.
pub async fn manage(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let account = match signed_in(&app, &headers).await {
        Ok(Some((_, a))) => a,
        Ok(None) => return signed_out(),
        Err(e) => return broken(e),
    };
    match billing::portal(&app, &account).await {
        Ok(url) => json(&json!({ "url": url })),
        Err(e) => error(StatusCode::CONFLICT, &e.0),
    }
}

/// Delete the signed-in account.
pub async fn delete(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let account = match signed_in(&app, &headers).await {
        Ok(Some((_, a))) => a,
        Ok(None) => return signed_out(),
        Err(e) => return broken(e),
    };
    if let Err(e) = delete_account(&app, &account).await {
        return broken(e);
    }
    let mut res = StatusCode::NO_CONTENT.into_response();
    set_cookie(&app, &mut res, SESSION, "", 0);
    res
}

/// Delete an account: its plan ends now, its shared clips are taken down,
/// and everything about it goes.
pub async fn delete_account(app: &App, account: &Account) -> Result<(), String> {
    billing::cancel_now(app, account).await.map_err(|e| e.0)?;
    let clips = crate::db::clips_of_account(&app.db, account.id).await.map_err(|e| e.to_string())?;
    for clip in &clips {
        crate::cleanup::remove(app, clip).await?;
    }
    // Its cloud storage too: the files, not only their rows (which go with
    // the account, and would leave the files with nothing pointing at them).
    let cloud = crate::db::cloud::of_account(&app.db, account.id).await.map_err(|e| e.to_string())?;
    for clip in &cloud {
        crate::cloud::purge(app, clip).await?;
    }
    db::delete_account(&app.db, account.id).await.map_err(|e| e.to_string())?;
    tracing::info!(account = account.id, clips = clips.len(), cloud = cloud.len(), "account deleted");
    Ok(())
}

// Cloud clips.

/// The signed-in browser's account, or the answer that it isn't.
async fn account_of(app: &App, headers: &HeaderMap) -> Result<Account, Box<Response>> {
    match signed_in(app, headers).await {
        Ok(Some((_, a))) => Ok(a),
        Ok(None) => Err(Box::new(signed_out())),
        Err(e) => Err(Box::new(broken(e))),
    }
}

/// Someone's own clip or picture: Cloudflare never keeps it (it's
/// already `Cache-Control: private` for browsers).
fn own_file(mut res: Response) -> Response {
    res.headers_mut().insert("cdn-cache-control", HeaderValue::from_static("no-store"));
    res
}

pub async fn cloud_storage(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    match crate::cloud::storage_of(&app, &account).await {
        Ok(s) => json(&s),
        Err(e) => e.into_response(),
    }
}

pub async fn cloud_clips(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    match crate::cloud::list_of(&app, &account, None).await {
        Ok(l) => json(&l),
        Err(e) => e.into_response(),
    }
}

pub async fn cloud_thumb(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    match crate::cloud::picture(&app, &account, &id).await {
        Ok(r) => own_file(r),
        Err(e) => e.into_response(),
    }
}

/// A game folder's icon, as the desktop app shows it (Discord's, passed on:
/// see `games.rs`). Only for someone signed in: it isn't a way for anyone
/// to reach Discord through us.
pub async fn game_icon(State(app): State<Arc<App>>, headers: HeaderMap, Path(folder): Path<String>) -> Response {
    if let Err(res) = account_of(&app, &headers).await {
        return *res;
    }
    match app.games.icon(&app, &folder).await {
        Some(png) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "private, max-age=86400"),
                (header::HeaderName::from_static("cdn-cache-control"), "no-store"),
            ],
            png,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

// Collections (see `collections.rs`).

pub async fn cloud_collections(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    match crate::collections::list_of(&app, &account).await {
        Ok(l) => json(&l),
        Err(e) => e.into_response(),
    }
}

/// Make a collection, or rename it.
pub async fn cloud_collection_put(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(n): Json<crate::collections::Named>,
) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    match crate::collections::put(&app, &account, &id, &n.name).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

/// Delete a collection (its clips stay).
pub async fn cloud_collection_delete(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    match crate::collections::remove(&app, &account, &id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

/// The clip's waveform, for the player.
pub async fn cloud_wave(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    match crate::cloud::wave(&app, &account, &id).await {
        Ok(r) => own_file(r),
        Err(e) => e.into_response(),
    }
}

#[derive(Deserialize)]
pub struct VideoQuery {
    original: Option<String>,
}

#[derive(Deserialize)]
pub struct DownloadQuery {
    /// The recording an edited clip was cut from, instead of the clip.
    recording: Option<String>,
}

/// A clip to watch: its lighter version (the clip itself if it has none),
/// or `?original=1`, the clip itself.
pub async fn cloud_video(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<VideoQuery>,
) -> Response {
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    match crate::cloud::stream(&app, &account, &id, q.original.is_some(), &headers).await {
        Ok(r) => own_file(r),
        Err(e) => e.into_response(),
    }
}

/// The clip itself, to save (or `?recording=1`, the recording an edited clip
/// was cut from).
pub async fn cloud_download(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<DownloadQuery>,
) -> Response {
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    match crate::cloud::download_file(&app, &account, &id, q.recording.is_some(), &headers).await {
        Ok(r) => own_file(r),
        Err(e) => e.into_response(),
    }
}

/// A share link for the clip (made, or the one it has).
pub async fn cloud_link(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    // Shared as one of the account's computers, or (signed in only on the
    // web so far) as an uploader of its own.
    let uploader = match db::uploader_of_account(&app.db, account.id).await {
        Ok(Some(u)) => u,
        Ok(None) => match db::add_account_uploader(&app.db, account.id, &ids::token_hash(&ids::token())).await {
            Ok(u) => u,
            Err(e) => return broken(e),
        },
        Err(e) => return broken(e),
    };
    match crate::cloud::share(&app, &account, uploader, &id).await {
        Ok(l) => json(&l),
        Err(e) => e.into_response(),
    }
}

/// Stop sharing the clip: its link stops working (the clip stays).
pub async fn cloud_unlink(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    let stopped = async {
        let clip = crate::cloud::own(&app, &account, &id).await?;
        if let Some(link) = crate::db::cloud::link_of(&app.db, &clip.id).await?
            && let Some(shared) = crate::db::clip(&app.db, &link).await?
        {
            crate::cleanup::stop(&app, &shared, "unshared")
                .await
                .map_err(|e| crate::api::ApiError::internal("unshare", e))?;
        }
        Ok::<_, crate::api::ApiError>(())
    };
    match stopped.await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

/// The account's cloud change count, once it moves past `?since` (see
/// `changes.rs`): the web app keeps one of these waiting while it's open.
pub async fn cloud_changes(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<crate::changes::Since>,
) -> Response {
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    match crate::changes::wait_for(&app.db, &app.changes, account.id, q.since(), crate::changes::WAIT).await {
        Ok(version) => {
            ([(header::CACHE_CONTROL, "no-store")], Json(crate::changes::Version { version })).into_response()
        }
        Err(e) => crate::api::ApiError::from(e).into_response(),
    }
}

/// Into Recently deleted (everywhere, or `?from=cloud` only from the cloud),
/// or `?now=1` gone for good.
pub async fn cloud_delete(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<crate::cloud::DeleteQuery>,
) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    match crate::cloud::remove(&app, &account, &id, q.deleting()).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

pub async fn cloud_restore(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    match crate::cloud::bring_back(&app, &account, &id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

/// What the web app changes about a clip, each only if it's there.
#[derive(Deserialize, Default, Clone)]
pub struct ClipChange {
    title: Option<String>,
    /// Its game folder; empty: none ("Other").
    folder: Option<String>,
    /// The collections it's in, by name.
    collections: Option<Vec<String>>,
    /// Your markers, in seconds.
    markers: Option<Vec<f64>>,
    /// The version of the details this was made from (`meta_version` in the
    /// list): changed elsewhere since, it's refused (409), and the page
    /// makes its change again on the latest.
    #[serde(default)]
    version: Option<i64>,
}

/// A clip's details changed on the web: its name, folder, collections or
/// markers (the rest as they are). Each computer follows, as it does a
/// change made on another computer.
pub async fn cloud_change(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(c): Json<ClipChange>,
) -> Response {
    if !from_us(&app, &headers) {
        return forbidden();
    }
    let account = match account_of(&app, &headers).await {
        Ok(a) => a,
        Err(res) => return *res,
    };
    let changed = async {
        // Made from the version the page had: refused if they were saved
        // since (the page makes its change again on the latest).
        crate::cloud::change_meta(&app, &account, &id, c.version, |clip, meta| {
            let limit = marker_limit(meta, f64::from(clip.duration_ms) / 1000.0);
            apply_change(meta, c.clone(), limit).map_err(|e| crate::api::ApiError::new(StatusCode::BAD_REQUEST, e))
        })
        .await
    };
    match changed.await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

/// How far into a clip a marker can be, in seconds: they're kept in the
/// recording's time, so an edited clip's go up to its recording's end.
fn marker_limit(meta: &serde_json::Value, clip_length: f64) -> f64 {
    meta["edit"]["recording"].as_f64().filter(|r| r.is_finite()).map_or(clip_length, |r| r.max(clip_length))
}

/// Make `c` in a clip's details (`length`: how far markers go), or say why
/// not.
fn apply_change(meta: &mut serde_json::Value, c: ClipChange, length: f64) -> Result<(), &'static str> {
    if !meta.is_object() {
        *meta = json!({});
    }
    if let Some(title) = c.title {
        let title: String = title.chars().filter(|c| !c.is_control()).take(200).collect();
        let title = title.trim();
        if title.is_empty() {
            return Err("Give it a name.");
        }
        meta["title"] = json!(title);
        // The file's named after it too, as the app names it: each computer
        // renames its copy to match.
        if let Some(file) = meta["file"].as_str().map(str::to_owned) {
            meta["file"] = json!(crate::cloud::file_for_title(&file, title));
        }
    }
    if let Some(folder) = c.folder {
        let folder = folder.trim();
        if folder.is_empty() {
            meta["folder"] = serde_json::Value::Null;
            meta["game"] = serde_json::Value::Null;
        } else {
            if folder.chars().count() > 80 {
                return Err("That folder name is too long.");
            }
            if folder
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
                || folder.ends_with('.')
                || folder.starts_with('.')
            {
                return Err("A folder's name can't have / \\ : * ? \" < > | in it, or start or end with a dot.");
            }
            // A game's folder is named after it, as the app keeps them.
            meta["folder"] = json!(folder);
            meta["game"] = json!(folder);
        }
    }
    if let Some(names) = c.collections {
        let mut kept: Vec<String> = Vec::new();
        for n in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
            if n.chars().count() > 80 {
                return Err("That collection name is too long.");
            }
            if !kept.iter().any(|k| k.to_lowercase() == n.to_lowercase()) {
                kept.push(n.to_owned());
            }
        }
        if kept.len() > 200 {
            return Err("That's too many collections for one clip.");
        }
        meta["collections"] = json!(kept);
    }
    if let Some(mut marks) = c.markers {
        marks.retain(|t| t.is_finite() && *t >= 0.0 && *t <= length + 1.0);
        marks.sort_by(f64::total_cmp);
        marks.dedup_by(|a, b| (*a - *b).abs() < 0.02);
        if marks.len() > 500 {
            return Err("That's too many markers for one clip.");
        }
        if !meta["moments"].is_object() {
            meta["moments"] = json!({ "kills": [], "markers": [] });
        }
        meta["moments"]["markers"] = json!(marks);
    }
    Ok(())
}

/// JSON asked for that isn't there.
pub async fn no_such_api() -> Response {
    error(StatusCode::NOT_FOUND, "There's nothing here.")
}

// The web app's own files.

/// The built web app (`web/dist`): in the binary in release builds, read
/// from the folder in debug ones (so a new `npm run build` shows without
/// building the server again). A server built without it says so.
#[derive(rust_embed::Embed)]
#[folder = "web/dist"]
#[allow_missing = true]
struct Dist;

/// Any other address: a file of the web app's (its scripts and styles,
/// named by their contents, so kept for a year), or its page, which shows
/// the right screen for the address itself.
pub async fn files(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    // The page itself, asked for by name, is the page as any address gets
    // it (its security headers, never kept).
    if !path.is_empty()
        && path != "index.html"
        && let Some(file) = Dist::get(path)
    {
        let cache =
            if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "public, max-age=3600" };
        return (
            [
                (header::CONTENT_TYPE, file.metadata.mimetype().to_owned()),
                (header::CACHE_CONTROL, cache.to_owned()),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
            ],
            Body::from(file.data.into_owned()),
        )
            .into_response();
    }
    // A file that isn't there (an old build's, say) isn't the page.
    if path.starts_with("assets/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(index) = Dist::get("index.html") else {
        return (StatusCode::SERVICE_UNAVAILABLE, "The web app isn't built: run `npm run build` in web/.")
            .into_response();
    };
    let mut res =
        (StatusCode::OK, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], Body::from(index.data.into_owned()))
            .into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; img-src 'self' data:; \
             media-src 'self'; connect-src 'self'; manifest-src 'self'; form-action 'self'; base-uri 'none'; \
             frame-ancestors 'none'",
        ),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // Not `no-referrer`: then browsers send requests here with `Origin:
    // null`, and `from_us` can't tell them from another site's.
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert("x-robots-tag", HeaderValue::from_static("noindex"));
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_stays_on_this_site() {
        assert_eq!(safe_next(Some("/plans?interval=year")).as_deref(), Some("/plans?interval=year"));
        for bad in ["//evil.example", "https://evil.example", "plans", "/\\evil.example", ""] {
            assert_eq!(safe_next(Some(bad)), None, "{bad}");
        }
    }

    #[test]
    fn a_change_from_the_web_is_made_in_the_details() {
        let mut meta = json!({
            "title": "Ace", "file": "clip_2026-11-30_10-00-00 - Ace.mp4", "folder": "CS2", "game": "CS2",
            "collections": ["Best"], "moments": { "kills": [[3.0, "Headshot"]], "markers": [1.0] },
        });
        let change = ClipChange {
            title: Some("Clutch".into()),
            folder: Some("Valorant".into()),
            collections: Some(vec!["Best".into(), " best ".into(), "Funny".into(), "".into()]),
            markers: Some(vec![9.0, 2.0, 2.01, -1.0, f64::NAN, 99.0]),
            version: None,
        };
        apply_change(&mut meta, change, 10.0).unwrap();
        assert_eq!(meta["file"], "clip_2026-11-30_10-00-00 - Clutch.mp4");
        assert_eq!((meta["folder"].as_str(), meta["game"].as_str()), (Some("Valorant"), Some("Valorant")));
        assert_eq!(meta["collections"], json!(["Best", "Funny"]));
        assert_eq!(meta["moments"]["markers"], json!([2.0, 9.0]));
        // Kills stay, and what wasn't asked for isn't touched.
        assert_eq!(meta["moments"]["kills"], json!([[3.0, "Headshot"]]));
        apply_change(&mut meta, ClipChange { folder: Some(" ".into()), ..ClipChange::default() }, 10.0).unwrap();
        assert!(meta["folder"].is_null() && meta["game"].is_null() && meta["title"] == "Clutch");
        for bad in ["a/b", ".hidden", "trailing.", "x:y"] {
            let c = ClipChange { folder: Some(bad.into()), ..ClipChange::default() };
            assert!(apply_change(&mut meta, c, 10.0).is_err(), "{bad}");
        }
        assert!(
            apply_change(&mut meta, ClipChange { title: Some(" ".into()), ..ClipChange::default() }, 10.0).is_err()
        );
    }

    #[test]
    fn an_edited_clips_markers_go_to_its_recordings_end() {
        assert_eq!(marker_limit(&json!({}), 10.0), 10.0);
        assert_eq!(marker_limit(&json!({ "edit": { "parts": [[40.0, 50.0]], "recording": 60.0 } }), 10.0), 60.0);
        let mut meta = json!({ "edit": { "parts": [[40.0, 50.0]], "recording": 60.0 } });
        let c = ClipChange { markers: Some(vec![45.0, 70.0]), ..ClipChange::default() };
        apply_change(&mut meta, c, marker_limit(&json!({ "edit": { "recording": 60.0 } }), 10.0)).unwrap();
        assert_eq!(meta["moments"]["markers"], json!([45.0]));
    }

    #[test]
    fn cookies_are_found_by_name() {
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, HeaderValue::from_static("a=1; hc_session=hct_x; hc_browser=b"));
        assert_eq!(cookie(&h, SESSION).as_deref(), Some("hct_x"));
        assert_eq!(cookie(&h, BROWSER).as_deref(), Some("b"));
        assert_eq!(cookie(&h, "nope"), None);
    }

    #[test]
    fn queries_leave_out_what_is_empty() {
        assert_eq!(query(&[("r", "abc"), ("next", "")]), "?r=abc");
        assert_eq!(query(&[("why", "taken"), ("provider", "google")]), "?why=taken&provider=google");
        assert_eq!(query(&[("r", "")]), "");
        assert_eq!(query(&[("next", "/plans?interval=year")]), "?next=%2Fplans%3Finterval%3Dyear");
    }
}
