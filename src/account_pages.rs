//! The account site, `account.hasteclip.com`: signing in (for the app too,
//! see `auth.rs`), the account page, the plans, and deleting an account.
//!
//! Like the share pages, no scripts and nothing tracked. It does have two
//! cookies, both `HttpOnly` and `SameSite=Lax`: the session (`hc_session`),
//! and a random one that ties an emailed sign-in link to the browser that
//! asked for it (`hc_browser`). Forms that change something only work from
//! these pages (their `Origin` is checked, besides `SameSite`).

use std::sync::Arc;

use askama::Template;
use axum::Form;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use serde::Deserialize;
use time::OffsetDateTime;
use time::macros::format_description;

use crate::auth::{self, After, Checked, Link, Provider, Refused};
use crate::billing::{self, PLANS};
use crate::db::accounts::{self as db, Account, Session};
use crate::{App, ids};

const SESSION: &str = "hc_session";
const BROWSER: &str = "hc_browser";

// Pages.

#[derive(Template)]
#[template(path = "account/login.html")]
struct LoginPage {
    v: &'static str,
    device: Option<String>,
    providers: Vec<(&'static str, &'static str)>,
    carry: String,
    r: String,
    next: String,
    email: String,
    error: Option<String>,
}

#[derive(Template)]
#[template(path = "account/code.html")]
struct CodePage {
    v: &'static str,
    email: String,
    r: String,
    next: String,
    carry: String,
    error: Option<String>,
    resent: bool,
}

#[derive(Template)]
#[template(path = "account/confirm.html")]
struct ConfirmPage {
    v: &'static str,
    id: String,
    device: String,
    email: String,
}

#[derive(Template)]
#[template(path = "account/notice.html")]
struct Notice {
    v: &'static str,
    title: String,
    text: String,
    button: Option<(String, String)>,
}

#[derive(Template)]
#[template(path = "account/home.html")]
struct Home {
    v: &'static str,
    email: String,
    plan: PlanView,
    waiting_for: Option<String>,
    sessions: Vec<SessionView>,
    methods: Vec<MethodView>,
    notice: Option<String>,
}

struct PlanView {
    name: String,
    lines: Vec<String>,
    manage: bool,
    warn: bool,
}

struct SessionView {
    id: i64,
    name: String,
    detail: String,
}

struct MethodView {
    name: &'static str,
    key: &'static str,
    linked: Option<String>,
    can_link: bool,
}

#[derive(Template)]
#[template(path = "account/plans.html")]
struct PlansPage {
    v: &'static str,
    yearly: bool,
    /// How much less a year costs than twelve months, in percent.
    saving: i64,
    cards: Vec<PlanCard>,
    signed_in: bool,
    current: Option<String>,
    error: Option<String>,
}

struct PlanCard {
    key: &'static str,
    name: &'static str,
    price: String,
    per: &'static str,
    note: String,
    lines: Vec<&'static str>,
}

#[derive(Template)]
#[template(path = "account/delete.html")]
struct DeletePage {
    v: &'static str,
    email: String,
    plan: Option<String>,
    links: usize,
}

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
    let secure = if app.config.account_url.starts_with("https://") { "; Secure" } else { "" };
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

/// Whether a form came from these pages (or a browser that doesn't say).
fn same_origin(app: &App, headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return true };
    origin.trim_end_matches('/') == app.config.account_url
}

/// A path on this site to go to next: only ever one of ours.
fn safe_next(next: Option<&str>) -> Option<String> {
    let n = next?.trim();
    (n.starts_with('/') && !n.starts_with("//") && !n.contains('\\') && n.len() < 300).then(|| n.to_owned())
}

fn code_page_url(query: String, r: &str, next: &str) -> String {
    match carry(r, next) {
        c if c.is_empty() => format!("/login/code?{query}"),
        c => format!("/login/code?{query}&{c}"),
    }
}

/// `r=…&next=…`, to carry from page to page.
fn carry(r: &str, next: &str) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    if !r.is_empty() {
        q.append_pair("r", r);
    }
    if !next.is_empty() {
        q.append_pair("next", next);
    }
    q.finish()
}

// Responses.

fn page(t: &impl Template) -> Response {
    let html = match t.render() {
        Ok(html) => html,
        Err(e) => {
            tracing::error!("template: {e}");
            return (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on our side.").into_response();
        }
    };
    let mut res = Html(html).into_response();
    let h = res.headers_mut();
    // Forms here send people on to the app on this computer, to Stripe, and
    // to Google or Discord.
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; style-src 'self'; font-src 'self'; img-src 'self'; \
             form-action 'self' https: http://127.0.0.1:*; base-uri 'none'; frame-ancestors 'none'",
        ),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // Not `no-referrer`: then browsers send forms here with `Origin: null`,
    // and `same_origin` can't tell them from another site's. Other sites
    // still get nothing (the email link's token is in its address).
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert("x-robots-tag", HeaderValue::from_static("noindex"));
    res
}

/// Send the browser on (after a form, or to another site).
fn see(to: &str) -> Response {
    let mut res = StatusCode::SEE_OTHER.into_response();
    if let Ok(v) = HeaderValue::from_str(to) {
        res.headers_mut().insert(header::LOCATION, v);
    }
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

fn notice(title: &str, text: &str, button: Option<(&str, &str)>) -> Response {
    page(&Notice {
        v: crate::pages::asset_version(),
        title: title.into(),
        text: text.into(),
        button: button.map(|(a, b)| (a.into(), b.into())),
    })
}

fn broken(e: impl std::fmt::Display) -> Response {
    tracing::error!("account pages: {e}");
    let mut res = notice(
        "Something went wrong",
        "Something went wrong on our side. Try again in a bit.",
        Some(("Try again", "/")),
    );
    *res.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
    res
}

fn forbidden() -> Response {
    let mut res = notice("That didn't work", "Use the buttons on this site to do that.", Some(("Your account", "/")));
    *res.status_mut() = StatusCode::FORBIDDEN;
    res
}

fn expired_request() -> Response {
    notice("Sign-in took too long", "Go back to HasteClip and click Sign in again.", None)
}

/// Signed in (a new session for this browser): on to where they were going.
/// `fresh` is true right after they proved who they are, so an app waiting
/// is signed in without asking again.
async fn continue_signed_in(app: &App, account: &Account, after: After, headers: &HeaderMap) -> Response {
    let token = match auth::web_session(app, account.id, user_agent(headers)).await {
        Ok(t) => t,
        Err(e) => return broken(e),
    };
    let mut res = match after.request {
        Some(r) => match db::request(&app.db, &r).await {
            Ok(Some(request)) => match auth::grant(app, account.id, &request).await {
                Ok(to) => see(&to),
                Err(e) => broken(e),
            },
            Ok(None) => expired_request(),
            Err(e) => broken(e),
        },
        None => see(&safe_next(after.next.as_deref()).unwrap_or_else(|| "/".into())),
    };
    set_cookie(app, &mut res, SESSION, &token, i64::from(db::WEB_SESSION_DAYS));
    res
}

// Signing in.

#[derive(Deserialize)]
pub struct LoginQuery {
    r: Option<String>,
    next: Option<String>,
    email: Option<String>,
}

pub async fn login_page(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<LoginQuery>) -> Response {
    let r = q.r.unwrap_or_default();
    let next = safe_next(q.next.as_deref()).unwrap_or_default();
    // Already signed in: there's nothing to do here.
    if r.is_empty()
        && let Ok(Some(_)) = signed_in(&app, &headers).await
    {
        return see(if next.is_empty() { "/" } else { &next });
    }
    let device = if r.is_empty() {
        None
    } else {
        match db::request(&app.db, &r).await {
            Ok(Some(req)) => Some(req.device),
            Ok(None) => return expired_request(),
            Err(e) => return broken(e),
        }
    };
    login_form(&app, &headers, r, next, device, q.email.unwrap_or_default(), None)
}

fn providers(app: &App) -> Vec<(&'static str, &'static str)> {
    [Provider::Google, Provider::Discord]
        .into_iter()
        .filter(|p| p.app(app).is_some())
        .map(|p| (p.key(), p.name()))
        .collect()
}

fn login_form(
    app: &App,
    headers: &HeaderMap,
    r: String,
    next: String,
    device: Option<String>,
    email: String,
    error: Option<String>,
) -> Response {
    let mut res = page(&LoginPage {
        v: crate::pages::asset_version(),
        device,
        providers: providers(app),
        carry: carry(&r, &next),
        r,
        next,
        email,
        error,
    });
    if cookie(headers, BROWSER).is_none() {
        set_cookie(app, &mut res, BROWSER, &auth::random(32), 365);
    }
    res
}

#[derive(Deserialize)]
pub struct LoginForm {
    email: String,
    #[serde(default)]
    r: String,
    #[serde(default)]
    next: String,
}

pub async fn login(State(app): State<Arc<App>>, headers: HeaderMap, Form(f): Form<LoginForm>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden();
    }
    let next = safe_next(Some(&f.next)).unwrap_or_default();
    let device = if f.r.is_empty() { None } else { db::request(&app.db, &f.r).await.ok().flatten().map(|r| r.device) };
    let Some(email) = auth::email(&f.email) else {
        let error = Some("That doesn't look like an email address.".to_owned());
        return login_form(&app, &headers, f.r, next, device, f.email, error);
    };
    // A browser that came straight here (no cookie yet) gets one now; its
    // email link then only works here.
    let (browser, new_browser) = match cookie(&headers, BROWSER) {
        Some(b) => (b, false),
        None => (auth::random(32), true),
    };
    let request = (!f.r.is_empty()).then_some(f.r.as_str());
    let nexting = (!next.is_empty()).then_some(next.as_str());
    if let Err(e) = auth::send_code(&app, &email, &browser, request, nexting).await {
        return login_form(&app, &headers, f.r, next, device, f.email, Some(e));
    }
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("email", &email);
    let mut res = see(&code_page_url(q.finish(), &f.r, &next));
    if new_browser {
        set_cookie(&app, &mut res, BROWSER, &browser, 365);
    }
    res
}

#[derive(Deserialize)]
pub struct CodeQuery {
    email: String,
    r: Option<String>,
    next: Option<String>,
    resent: Option<String>,
}

pub async fn code_page(Query(q): Query<CodeQuery>) -> Response {
    let r = q.r.unwrap_or_default();
    let next = safe_next(q.next.as_deref()).unwrap_or_default();
    page(&CodePage {
        v: crate::pages::asset_version(),
        email: q.email,
        carry: carry(&r, &next),
        r,
        next,
        error: None,
        resent: q.resent.is_some(),
    })
}

#[derive(Deserialize)]
pub struct CodeForm {
    email: String,
    code: String,
    #[serde(default)]
    r: String,
    #[serde(default)]
    next: String,
}

pub async fn code(State(app): State<Arc<App>>, headers: HeaderMap, Form(f): Form<CodeForm>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden();
    }
    let next = safe_next(Some(&f.next)).unwrap_or_default();
    let again = |error: &str| {
        let mut res = page(&CodePage {
            v: crate::pages::asset_version(),
            email: f.email.clone(),
            carry: carry(&f.r, &next),
            r: f.r.clone(),
            next: next.clone(),
            error: Some(error.into()),
            resent: false,
        });
        *res.status_mut() = StatusCode::UNPROCESSABLE_ENTITY;
        res
    };
    let Some(email) = auth::email(&f.email) else { return again("Start again with your email address.") };
    match auth::check_code(&app, &email, &f.code).await {
        Ok(Checked::Right(account, after)) => {
            if account.banned_at.is_some() {
                return notice("This account can't sign in", "It was closed for breaking HasteClip's rules.", None);
            }
            continue_signed_in(&app, &account, after, &headers).await
        }
        Ok(Checked::Wrong { left }) => again(&match left {
            1 => "That code isn't right. One more try, then you'll need a new code.".to_owned(),
            n => format!("That code isn't right. {n} tries left."),
        }),
        Ok(Checked::Expired) => again("That code doesn't work anymore. Send a new one below."),
        Ok(Checked::Locked) => again(
            "Too many wrong codes for this address today. Use the link in the newest email (in this browser), or \
             try again tomorrow.",
        ),
        Err(e) => broken(e),
    }
}

#[derive(Deserialize)]
pub struct ResendForm {
    email: String,
    #[serde(default)]
    r: String,
    #[serde(default)]
    next: String,
}

pub async fn resend(State(app): State<Arc<App>>, headers: HeaderMap, Form(f): Form<ResendForm>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden();
    }
    let Some(email) = auth::email(&f.email) else { return see("/login") };
    let next = safe_next(Some(&f.next)).unwrap_or_default();
    let browser = cookie(&headers, BROWSER).unwrap_or_else(|| auth::random(32));
    let request = (!f.r.is_empty()).then_some(f.r.as_str());
    let nexting = (!next.is_empty()).then_some(next.as_str());
    if let Err(e) = auth::send_code(&app, &email, &browser, request, nexting).await {
        let mut res = page(&CodePage {
            v: crate::pages::asset_version(),
            carry: carry(&f.r, &next),
            email,
            r: f.r,
            next,
            error: Some(e),
            resent: false,
        });
        *res.status_mut() = StatusCode::TOO_MANY_REQUESTS;
        return res;
    }
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("email", &email).append_pair("resent", "1");
    see(&code_page_url(q.finish(), &f.r, &next))
}

#[derive(Deserialize)]
pub struct LinkQuery {
    t: String,
}

/// The link in a sign-in email.
pub async fn email_link(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<LinkQuery>) -> Response {
    match auth::follow_link(&app, &q.t, cookie(&headers, BROWSER).as_deref()).await {
        Ok(Link::SignedIn(account, after)) => continue_signed_in(&app, &account, after, &headers).await,
        Ok(Link::Elsewhere) => notice(
            "Type the code instead",
            "This link signs in only the browser where you asked for the code. Type the 6-digit code from the \
             same email there.",
            None,
        ),
        Ok(Link::Expired) => notice(
            "This link has expired",
            "Sign-in links work for 10 minutes, and only the newest one does. Ask for a new one.",
            Some(("Sign in", "/login")),
        ),
        Err(e) => broken(e),
    }
}

// An app signing in.

#[derive(Deserialize)]
pub struct AuthorizeQuery {
    redirect_uri: String,
    code_challenge: String,
    code_challenge_method: Option<String>,
    state: String,
    device: Option<String>,
}

/// Where the app sends the browser to sign in. Already signed in here:
/// asked to say yes; not yet: signed in first.
pub async fn authorize(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<AuthorizeQuery>) -> Response {
    let fine = auth::loopback(&q.redirect_uri)
        && q.code_challenge_method.as_deref().is_none_or(|m| m == "S256")
        && q.code_challenge.len() == 43
        && !q.state.is_empty()
        && q.state.len() <= 200;
    if !fine {
        let mut res = notice("This sign-in link isn't right", "Go back to HasteClip and click Sign in again.", None);
        *res.status_mut() = StatusCode::BAD_REQUEST;
        return res;
    }
    let request = db::Request {
        id: auth::random(24),
        redirect_uri: q.redirect_uri,
        code_challenge: q.code_challenge,
        state: q.state,
        device: auth::device_name(q.device.as_deref().unwrap_or("")),
    };
    if let Err(e) = db::add_request(&app.db, &request).await {
        return broken(e);
    }
    match signed_in(&app, &headers).await {
        Ok(Some(_)) => see(&format!("/authorize/{}", request.id)),
        Ok(None) => see(&format!("/login?{}", carry(&request.id, ""))),
        Err(e) => broken(e),
    }
}

pub async fn confirm_page(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let request = match db::request(&app.db, &id).await {
        Ok(Some(r)) => r,
        Ok(None) => return expired_request(),
        Err(e) => return broken(e),
    };
    match signed_in(&app, &headers).await {
        Ok(Some((_, account))) => page(&ConfirmPage {
            v: crate::pages::asset_version(),
            id: request.id,
            device: request.device,
            email: account.email,
        }),
        Ok(None) => see(&format!("/login?{}", carry(&id, ""))),
        Err(e) => broken(e),
    }
}

/// They said yes: on to the app, with its code.
pub async fn confirm(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden();
    }
    let account = match signed_in(&app, &headers).await {
        Ok(Some((_, a))) => a,
        Ok(None) => return see(&format!("/login?{}", carry(&id, ""))),
        Err(e) => return broken(e),
    };
    match db::request(&app.db, &id).await {
        Ok(Some(request)) => match auth::grant(&app, account.id, &request).await {
            Ok(to) => see(&to),
            Err(e) => broken(e),
        },
        Ok(None) => expired_request(),
        Err(e) => broken(e),
    }
}

#[derive(Deserialize)]
pub struct DoneQuery {
    failed: Option<String>,
}

/// Where the app sends the browser once it's signed in (or couldn't be).
pub async fn done(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<DoneQuery>) -> Response {
    if q.failed.is_some() {
        return notice(
            "Signing in didn't finish",
            "HasteClip couldn't finish signing in. Go back to it and click Sign in again.",
            None,
        );
    }
    let text = match signed_in(&app, &headers).await {
        Ok(Some((_, a))) => format!("HasteClip is signed in as {}. You can close this tab and go back to it.", a.email),
        _ => "HasteClip is signed in. You can close this tab and go back to it.".to_owned(),
    };
    notice("You're signed in", &text, None)
}

// Google and Discord.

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
            Ok(None) => return see("/login?next=/"),
            Err(e) => return broken(e),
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
    if let Err(e) = saved {
        return broken(e);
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
    let start_again = || {
        notice(
            &format!("Signing in with {} didn't finish", p.name()),
            "Start again, or sign in with a code we email you.",
            Some(("Sign in", "/login")),
        )
    };
    let (Some(code), Some(state)) = (q.code, q.state) else {
        if q.error.is_some() {
            return start_again();
        }
        return StatusCode::BAD_REQUEST.into_response();
    };
    let saved = match db::take_oauth_state(&app.db, &state).await {
        Ok(Some(s)) if s.provider == p.key() => s,
        Ok(_) => return start_again(),
        Err(e) => return broken(e),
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
        Err(Refused::Unverified) => {
            return notice(
                &format!("Your {} email isn't verified", p.name()),
                &format!("Verify {} with {}, or sign in with a code we email you instead.", person.email, p.name()),
                Some(("Sign in with a code", "/login")),
            );
        }
        Err(Refused::Taken) => {
            return notice(
                &format!("That {} account is in use", p.name()),
                "It already signs in to another HasteClip account. Unlink it there first.",
                Some(("Your account", "/")),
            );
        }
        Err(Refused::Broken) => return broken("provider account"),
    };
    // Linking from the account page: back there, still signed in as before.
    if saved.link_to.is_some() {
        return see("/?linked=1");
    }
    match db::account(&app.db, account_id).await {
        Ok(Some(account)) if account.banned_at.is_none() => {
            continue_signed_in(&app, &account, After { request: saved.request_id, next: saved.next }, &headers).await
        }
        Ok(Some(_)) => notice("This account can't sign in", "It was closed for breaking HasteClip's rules.", None),
        Ok(None) => start_again(),
        Err(e) => broken(e),
    }
}

#[derive(Deserialize)]
pub struct ThanksQuery {
    plan: Option<String>,
}

/// Where Checkout sends someone once they've paid: signed in here or not
/// (they often bought from the app), the app switches over by itself.
pub async fn thanks(Query(q): Query<ThanksQuery>) -> Response {
    let name = q.plan.as_deref().and_then(billing::plan).map_or("Your plan", |p| p.name);
    notice(
        "Thanks for supporting HasteClip",
        &format!(
            "{name} is ready. HasteClip switches over by itself on every computer you're signed in on: you can close \
             this tab. Stripe emails your receipt."
        ),
        Some(("Your account", "/")),
    )
}

// The account page.

#[derive(Deserialize)]
pub struct HomeQuery {
    bought: Option<String>,
    linked: Option<String>,
    signed_out: Option<String>,
}

pub async fn home(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<HomeQuery>) -> Response {
    let (session, account) = match signed_in(&app, &headers).await {
        Ok(Some(s)) => s,
        Ok(None) => return see("/login"),
        Err(e) => return broken(e),
    };
    let (sessions, identities) =
        match tokio::try_join!(db::sessions_of(&app.db, account.id), db::identities_of(&app.db, account.id)) {
            Ok(x) => x,
            Err(e) => return broken(e),
        };
    let now = OffsetDateTime::now_utc();
    let sessions = sessions
        .into_iter()
        .map(|s| SessionView {
            id: s.id,
            name: if s.kind == "app" { format!("HasteClip on {}", s.device) } else { s.device.clone() },
            detail: if s.id == session.id {
                "This browser".into()
            } else {
                format!("Last used {}", ago(s.last_used_at, now))
            },
        })
        .collect();
    let methods = [Provider::Google, Provider::Discord]
        .into_iter()
        .filter_map(|p| {
            let linked = identities.iter().find(|i| i.provider == p.key()).map(|i| i.email.clone());
            let can_link = p.app(&app).is_some();
            (linked.is_some() || can_link).then_some(MethodView { name: p.name(), key: p.key(), linked, can_link })
        })
        .collect();
    // Back from Checkout before Stripe's webhook: the page looks again in a
    // moment.
    let waiting_for =
        q.bought.as_deref().and_then(billing::plan).filter(|_| account.plan().is_none()).map(|p| p.name.to_owned());
    let notice = if q.linked.is_some() {
        Some("Linked. You can sign in with it from now on.".to_owned())
    } else if q.signed_out.is_some() {
        Some("Signed out there.".to_owned())
    } else if q.bought.is_some() && waiting_for.is_none() {
        Some("Thanks! Your plan is ready.".to_owned())
    } else {
        None
    };
    page(&Home {
        v: crate::pages::asset_version(),
        plan: plan_view(&account),
        email: account.email,
        waiting_for,
        sessions,
        methods,
        notice,
    })
}

fn plan_view(a: &Account) -> PlanView {
    let Some(plan) = a.plan().and_then(billing::plan) else {
        let mut lines = vec!["Share links stay up as long as someone watches them every 90 days.".to_owned()];
        if let Some(ended) = a.plan_ended_at {
            let end = ended + time::Duration::days(90);
            if end > OffsetDateTime::now_utc() {
                lines.push(format!("Your links from your plan keep working at least until {}.", date(end)));
            }
        }
        return PlanView { name: "Free".into(), lines, manage: a.stripe_customer_id.is_some(), warn: false };
    };
    let yearly = a.plan_interval.as_deref() == Some("year");
    let price = if yearly {
        format!("{} a year", billing::dollars(plan.year))
    } else {
        format!("{} a month", billing::dollars(plan.month))
    };
    let mut lines =
        vec![format!("{} of cloud storage, and links that never stop working. {price}.", storage(plan.storage))];
    let warn = a.plan_status.as_deref() == Some("past_due");
    match a.plan_period_end {
        _ if warn => lines.push(
            "Your last payment didn't go through. Stripe will try again: check your card under Manage plan.".into(),
        ),
        Some(end) if a.plan_cancels => lines.push(format!(
            "It ends on {}. After that you're on Free, and your links get 90 days from then.",
            date(end)
        )),
        Some(end) => lines.push(format!("Renews on {}.", date(end))),
        None => {}
    }
    PlanView { name: plan.name.into(), lines, manage: true, warn }
}

/// `500 GB`, `1 TB`.
pub fn storage(bytes: i64) -> String {
    const TB: i64 = 1_000_000_000_000;
    if bytes >= TB && bytes % TB == 0 { format!("{} TB", bytes / TB) } else { format!("{} GB", bytes / 1_000_000_000) }
}

fn date(t: OffsetDateTime) -> String {
    t.format(format_description!("[day padding:none] [month repr:long] [year]")).unwrap_or_default()
}

fn ago(t: OffsetDateTime, now: OffsetDateTime) -> String {
    let days = (now.date() - t.date()).whole_days();
    match days {
        ..=0 => "today".into(),
        1 => "yesterday".into(),
        2..=30 => format!("{days} days ago"),
        _ => format!("on {}", date(t)),
    }
}

#[derive(Deserialize)]
pub struct NextForm {
    #[serde(default)]
    next: String,
}

/// Sign this browser out.
pub async fn sign_out(State(app): State<Arc<App>>, headers: HeaderMap, Form(f): Form<NextForm>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden();
    }
    if let Some(token) = cookie(&headers, SESSION)
        && let Err(e) = db::delete_session_by_token(&app.db, &ids::token_hash(&token)).await
    {
        return broken(e);
    }
    let mut res = see(&safe_next(Some(&f.next)).unwrap_or_else(|| "/login".into()));
    set_cookie(&app, &mut res, SESSION, "", 0);
    res
}

/// Sign out one of the account's apps or browsers.
pub async fn sign_out_session(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<i64>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden();
    }
    let (session, account) = match signed_in(&app, &headers).await {
        Ok(Some(s)) => s,
        Ok(None) => return see("/login"),
        Err(e) => return broken(e),
    };
    if let Err(e) = db::delete_session(&app.db, account.id, id).await {
        return broken(e);
    }
    if id == session.id {
        let mut res = see("/login");
        set_cookie(&app, &mut res, SESSION, "", 0);
        return res;
    }
    see("/?signed_out=1")
}

pub async fn unlink(State(app): State<Arc<App>>, headers: HeaderMap, Path(provider): Path<String>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden();
    }
    let Some(p) = Provider::from_key(&provider) else { return StatusCode::NOT_FOUND.into_response() };
    match signed_in(&app, &headers).await {
        // Codes to their email always work, so unlinking never locks anyone out.
        Ok(Some((_, account))) => match db::remove_identity(&app.db, account.id, p.key()).await {
            Ok(()) => see("/"),
            Err(e) => broken(e),
        },
        Ok(None) => see("/login"),
        Err(e) => broken(e),
    }
}

// Plans.

#[derive(Deserialize)]
pub struct PlansQuery {
    interval: Option<String>,
}

pub async fn plans_page(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<PlansQuery>) -> Response {
    let account = match signed_in(&app, &headers).await {
        Ok(s) => s.map(|(_, a)| a),
        Err(e) => return broken(e),
    };
    // Monthly, unless asked for yearly or they pay yearly already.
    let yearly = match q.interval.as_deref() {
        Some("year") => true,
        Some(_) => false,
        None => account.as_ref().is_some_and(|a| a.plan().is_some() && a.plan_interval.as_deref() == Some("year")),
    };
    plans(account.as_ref(), yearly, None)
}

fn plans(account: Option<&Account>, yearly: bool, error: Option<String>) -> Response {
    let cards = PLANS
        .iter()
        .map(|p| {
            let (price, per, note) = if yearly {
                (
                    billing::dollars(p.year),
                    "a year",
                    format!("{} a month, billed yearly", billing::dollars((p.year + 6) / 12)),
                )
            } else {
                (billing::dollars(p.month), "a month", "Billed monthly. Cancel any time.".to_owned())
            };
            PlanCard {
                key: p.key,
                name: p.name,
                price,
                per,
                note,
                lines: vec![
                    if p.key == "plus" { "500 GB of cloud storage" } else { "1 TB of cloud storage" },
                    "Links that never stop working",
                    "Links in original quality",
                    "Free up space on your computer",
                ],
            }
        })
        .collect();
    page(&PlansPage {
        v: crate::pages::asset_version(),
        yearly,
        saving: billing::yearly_saving(),
        cards,
        signed_in: account.is_some(),
        current: account.and_then(Account::plan).map(str::to_owned),
        error,
    })
}

#[derive(Deserialize)]
pub struct CheckoutForm {
    plan: String,
    interval: String,
}

pub async fn checkout(State(app): State<Arc<App>>, headers: HeaderMap, Form(f): Form<CheckoutForm>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden();
    }
    let account = match signed_in(&app, &headers).await {
        Ok(Some((_, a))) => a,
        Ok(None) => return see(&format!("/login?next=/plans%3Finterval%3D{}", f.interval)),
        Err(e) => return broken(e),
    };
    let Some(plan) = billing::plan(&f.plan) else { return StatusCode::BAD_REQUEST.into_response() };
    match billing::checkout(&app, &account, plan, &f.interval).await {
        Ok(to) => see(&to),
        Err(e) => plans(Some(&account), f.interval == "year", Some(e.0)),
    }
}

pub async fn manage(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden();
    }
    let account = match signed_in(&app, &headers).await {
        Ok(Some((_, a))) => a,
        Ok(None) => return see("/login"),
        Err(e) => return broken(e),
    };
    match billing::portal(&app, &account).await {
        Ok(to) => see(&to),
        Err(e) => notice("Couldn't open your plan", &e.0, Some(("Your account", "/"))),
    }
}

// Deleting an account.

pub async fn delete_page(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let account = match signed_in(&app, &headers).await {
        Ok(Some((_, a))) => a,
        Ok(None) => return see("/login?next=/delete"),
        Err(e) => return broken(e),
    };
    let links = match crate::db::clips_of_account(&app.db, account.id).await {
        Ok(c) => c.iter().filter(|c| c.is_ready()).count(),
        Err(e) => return broken(e),
    };
    page(&DeletePage {
        v: crate::pages::asset_version(),
        plan: account.plan().and_then(billing::plan).map(|p| p.name.to_owned()),
        email: account.email,
        links,
    })
}

#[derive(Deserialize)]
pub struct DeleteForm {
    sure: Option<String>,
}

pub async fn delete(State(app): State<Arc<App>>, headers: HeaderMap, Form(f): Form<DeleteForm>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden();
    }
    let account = match signed_in(&app, &headers).await {
        Ok(Some((_, a))) => a,
        Ok(None) => return see("/login?next=/delete"),
        Err(e) => return broken(e),
    };
    if f.sure.is_none() {
        return see("/delete");
    }
    if let Err(e) = delete_account(&app, &account).await {
        return broken(e);
    }
    let mut res = notice(
        "Your account is deleted",
        "Its plan, links and sign-ins are gone. HasteClip on your computers keeps working, signed out.",
        Some(("HasteClip", "https://hasteclip.com")),
    );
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
    db::delete_account(&app.db, account.id).await.map_err(|e| e.to_string())?;
    tracing::info!(account = account.id, clips = clips.len(), "account deleted");
    Ok(())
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
    fn cookies_are_found_by_name() {
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, HeaderValue::from_static("a=1; hc_session=hct_x; hc_browser=b"));
        assert_eq!(cookie(&h, SESSION).as_deref(), Some("hct_x"));
        assert_eq!(cookie(&h, BROWSER).as_deref(), Some("b"));
        assert_eq!(cookie(&h, "nope"), None);
    }

    #[test]
    fn storage_and_days_read_plainly() {
        assert_eq!(storage(500_000_000_000), "500 GB");
        assert_eq!(storage(1_000_000_000_000), "1 TB");
        let now = OffsetDateTime::now_utc();
        assert_eq!(ago(now, now), "today");
        assert_eq!(ago(now - time::Duration::days(1), now), "yesterday");
        assert_eq!(ago(now - time::Duration::days(5), now), "5 days ago");
        assert!(ago(now - time::Duration::days(60), now).starts_with("on "));
    }
}
