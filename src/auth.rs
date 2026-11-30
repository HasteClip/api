//! Signing in, shared by the account pages (`account_pages.rs`) and the API.
//!
//! There are no passwords. Someone signs in on the account site with a
//! six-digit code we email them (the same email has a link, which signs in
//! only the browser that asked for it), or with Google or Discord, which
//! sign in to the account with the same email address when they say it's
//! verified. Either way the browser gets a session cookie.
//!
//! The app signs in through the browser (RFC 8252): it listens at
//! `http://127.0.0.1:<port>/…` and opens `/authorize` on the account site
//! with that address and a PKCE challenge. Once its person has signed in
//! (and, if they were already, said yes to this computer), the site sends
//! the browser back to the app's address with a one-time code. The app
//! trades it at `POST /v1/auth/token`, with the secret behind its
//! challenge, for its own token: random, stored as a hash like uploaders',
//! good until it goes a year unused. There's nothing to refresh.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngExt;
use rand::distr::{Alphanumeric, SampleString};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;

use crate::config::OauthApp;
use crate::db::accounts::{self as db, Account};
use crate::{App, ids};

/// `email` as we keep it (trimmed, lowercased), if it looks like an address.
pub fn email(s: &str) -> Option<String> {
    let e = s.trim().to_lowercase();
    let (user, domain) = e.split_once('@')?;
    let fine = !user.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && e.len() <= 254
        && !e.contains(|c: char| c.is_whitespace() || c.is_control() || c == '<' || c == '>' || c == ',')
        && !domain.contains('@');
    fine.then_some(e)
}

/// Random letters and digits.
pub fn random(len: usize) -> String {
    Alphanumeric.sample_string(&mut rand::rng(), len)
}

/// A six-digit code, any of the million as likely.
pub fn new_code() -> String {
    format!("{:06}", rand::rng().random_range(0..1_000_000u32))
}

/// What's kept of a code: tied to its address, so a code's hash means
/// nothing for another.
pub fn code_hash(email: &str, code: &str) -> Vec<u8> {
    Sha256::digest(format!("{email}:{code}").as_bytes()).to_vec()
}

/// A code as typed: spaces and dashes out.
pub fn typed_code(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// PKCE's S256: the challenge for a verifier.
pub fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Whether `uri` is an app's address on the person's own computer:
/// `http://127.0.0.1:<port>/…`. Nothing else gets a code. (Not `[::1]`:
/// the account pages' Content-Security-Policy can't allow it as a place
/// forms go, and the app listens on 127.0.0.1.)
pub fn loopback(uri: &str) -> bool {
    let Ok(u) = Url::parse(uri) else { return false };
    u.scheme() == "http"
        && u.host_str() == Some("127.0.0.1")
        && u.port().is_some()
        && u.username().is_empty()
        && u.password().is_none()
        && u.fragment().is_none()
}

/// What the account page calls a browser: "Firefox on Windows".
pub fn browser_name(user_agent: &str) -> String {
    let ua = user_agent;
    let browser = if ua.contains("Firefox/") {
        "Firefox"
    } else if ua.contains("Edg/") {
        "Edge"
    } else if ua.contains("OPR/") {
        "Opera"
    } else if ua.contains("Chrome/") {
        "Chrome"
    } else if ua.contains("Safari/") {
        "Safari"
    } else {
        "A browser"
    };
    let system = if ua.contains("Windows") {
        "Windows"
    } else if ua.contains("iPhone") || ua.contains("iPad") {
        "iOS"
    } else if ua.contains("Mac OS X") || ua.contains("Macintosh") {
        "macOS"
    } else if ua.contains("Android") {
        "Android"
    } else if ua.contains("Linux") {
        "Linux"
    } else {
        return browser.to_owned();
    };
    format!("{browser} on {system}")
}

/// What an app calls its computer, made fit to show.
pub fn device_name(s: &str) -> String {
    let clean: String = s.chars().filter(|c| !c.is_control()).take(80).collect();
    let clean = clean.trim();
    if clean.is_empty() { "a computer".into() } else { clean.to_owned() }
}

/// Email `email` a code to sign in with, and its link (good in the browser
/// whose `browser` cookie it is). `Err` says what the person should hear.
pub async fn send_code(
    app: &App,
    email: &str,
    browser: &str,
    request_id: Option<&str>,
    next: Option<&str>,
) -> Result<(), String> {
    const PER_HOUR: i64 = 6;
    const PER_DAY: i64 = 20;
    let (hour, day) = db::codes_sent(&app.db, email).await.map_err(|e| internal("codes", e))?;
    if hour >= PER_HOUR || day >= PER_DAY {
        return Err("That's a lot of codes for one address. Wait a while, then try again.".into());
    }
    let code = new_code();
    let link_token = random(32);
    db::add_code(
        &app.db,
        &db::NewCode {
            email,
            code_hash: &code_hash(email, &code),
            link_hash: &ids::token_hash(&link_token),
            browser_hash: &ids::token_hash(browser),
            request_id,
            next,
        },
    )
    .await
    .map_err(|e| internal("codes", e))?;
    let link = format!("{}/login/email?t={link_token}", app.config.account_url);
    crate::email::send_code(app, email, &code, &link).await.map_err(|e| {
        tracing::error!("couldn't email a code: {e}");
        "We couldn't send the email just now. Try again in a minute.".to_owned()
    })
}

/// Where someone signing in was going: an app waiting to be signed in,
/// or a page on the account site.
#[derive(Debug, Default)]
pub struct After {
    pub request: Option<String>,
    pub next: Option<String>,
}

/// How a typed code went.
#[derive(Debug)]
pub enum Checked {
    /// Right: whose it is, and where they were going.
    Right(Box<Account>, After),
    Wrong {
        left: i32,
    },
    /// No code works for the address now: it's too old, used up, or none
    /// was sent.
    Expired,
    /// Too many wrong tries at the address's codes today: none work until
    /// tomorrow (the link in the email still does).
    Locked,
}

pub async fn check_code(app: &App, email: &str, typed: &str) -> sqlx::Result<Checked> {
    // Checked first, right code or not: past the day's wrong tries, a right
    // guess gets in no more than a wrong one.
    if db::wrong_tries_today(&app.db, email).await? >= db::DAILY_WRONG_TRIES {
        return Ok(Checked::Locked);
    }
    let Some(code) = db::current_code(&app.db, email).await? else { return Ok(Checked::Expired) };
    if code.code_hash != code_hash(email, &typed_code(typed)) {
        let tries = db::wrong_try(&app.db, code.id).await?;
        if db::wrong_tries_today(&app.db, email).await? >= db::DAILY_WRONG_TRIES {
            return Ok(Checked::Locked);
        }
        return Ok(if tries >= db::CODE_TRIES {
            Checked::Expired
        } else {
            Checked::Wrong { left: db::CODE_TRIES - tries }
        });
    }
    if !db::use_code(&app.db, code.id).await? {
        return Ok(Checked::Expired);
    }
    let account = db::account_for_email(&app.db, email).await?;
    Ok(Checked::Right(Box::new(account), After { request: code.request_id, next: code.next }))
}

/// What an email's link does.
pub enum Link {
    /// The browser that asked: signed in.
    SignedIn(Box<Account>, After),
    /// Another browser or device: it can show the code instead. We don't
    /// have it (only its hash), so it says where to find it.
    Elsewhere,
    Expired,
}

pub async fn follow_link(app: &App, link_token: &str, browser: Option<&str>) -> sqlx::Result<Link> {
    let Some(code) = db::code_by_link(&app.db, &ids::token_hash(link_token)).await? else {
        return Ok(Link::Expired);
    };
    if browser.is_none_or(|b| ids::token_hash(b) != code.browser_hash) {
        return Ok(Link::Elsewhere);
    }
    if !db::use_code(&app.db, code.id).await? {
        return Ok(Link::Expired);
    }
    let account = db::account_for_email(&app.db, &code.email).await?;
    Ok(Link::SignedIn(Box::new(account), After { request: code.request_id, next: code.next }))
}

/// A new session for a browser: its cookie's token.
pub async fn web_session(app: &App, account_id: i64, user_agent: &str) -> sqlx::Result<String> {
    let token = ids::token();
    db::add_session(&app.db, account_id, &ids::token_hash(&token), "web", &browser_name(user_agent), None).await?;
    Ok(token)
}

/// The app waiting on `request` is signed in to `account_id`: where to
/// send the browser (the app's own address, with its one-time code).
pub async fn grant(app: &App, account_id: i64, request: &db::Request) -> sqlx::Result<String> {
    let code = random(43);
    db::add_grant(
        &app.db,
        &ids::token_hash(&code),
        &db::Grant {
            account_id,
            redirect_uri: request.redirect_uri.clone(),
            code_challenge: request.code_challenge.clone(),
            device: request.device.clone(),
        },
    )
    .await?;
    db::delete_request(&app.db, &request.id).await?;
    let mut to = Url::parse(&request.redirect_uri).expect("checked when the request was made");
    to.query_pairs_mut().append_pair("code", &code).append_pair("state", &request.state);
    Ok(to.into())
}

/// An app trading its one-time code for its token. `uploader` is the token
/// it shared clips with before: they come along (see
/// [`db::adopt_uploader`]). `Err` when the code, its secret or its address
/// don't match.
pub async fn exchange(
    app: &App,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
    uploader: Option<&str>,
) -> Result<Option<(String, Account)>, sqlx::Error> {
    let Some(grant) = db::take_grant(&app.db, &ids::token_hash(code)).await? else { return Ok(None) };
    if grant.redirect_uri != redirect_uri || challenge(verifier) != grant.code_challenge {
        return Ok(None);
    }
    let Some(account) = db::account(&app.db, grant.account_id).await? else { return Ok(None) };
    let unusable = ids::token_hash(&ids::token());
    let adopted = match uploader {
        Some(t) => db::adopt_uploader(&app.db, &ids::token_hash(t.trim()), account.id, &unusable).await?,
        None => None,
    };
    let uploader_id = match adopted {
        Some(id) => id,
        None => db::add_account_uploader(&app.db, account.id, &unusable).await?,
    };
    let token = ids::token();
    db::add_session(&app.db, account.id, &ids::token_hash(&token), "app", &grant.device, Some(uploader_id)).await?;
    Ok(Some((token, account)))
}

fn internal(what: &str, e: impl std::fmt::Display) -> String {
    tracing::error!("{what}: {e}");
    "Something went wrong on our side. Try again in a bit.".into()
}

// Google and Discord.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Google,
    Discord,
}

/// Someone as Google or Discord tells it.
#[derive(Debug)]
pub struct Person {
    pub subject: String,
    pub email: String,
    /// Whether the provider has checked the address is theirs. Only then
    /// does it sign in to the account with that address.
    pub verified: bool,
}

impl Provider {
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "google" => Some(Self::Google),
            "discord" => Some(Self::Discord),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Discord => "discord",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::Discord => "Discord",
        }
    }

    pub fn app(self, app: &App) -> Option<&OauthApp> {
        match self {
            Self::Google => app.config.google.as_ref(),
            Self::Discord => app.config.discord.as_ref(),
        }
    }

    fn callback(self, app: &App) -> String {
        format!("{}/oauth/{}/callback", app.config.account_url, self.key())
    }

    /// Where to send someone to sign in with it.
    pub fn authorize_url(self, app: &App, state: &str, verifier: &str) -> Option<String> {
        let client = self.app(app)?;
        let mut u = Url::parse(match self {
            Self::Google => "https://accounts.google.com/o/oauth2/v2/auth",
            Self::Discord => "https://discord.com/oauth2/authorize",
        })
        .expect("a valid URL");
        {
            let mut q = u.query_pairs_mut();
            q.append_pair("client_id", &client.client_id)
                .append_pair("redirect_uri", &self.callback(app))
                .append_pair("response_type", "code")
                .append_pair("state", state);
            match self {
                Self::Google => {
                    q.append_pair("scope", "openid email")
                        .append_pair("code_challenge", &challenge(verifier))
                        .append_pair("code_challenge_method", "S256")
                        .append_pair("prompt", "select_account");
                }
                Self::Discord => {
                    q.append_pair("scope", "identify email").append_pair("prompt", "none");
                }
            }
        }
        Some(u.into())
    }

    /// Trade the code the provider sent back for who it is.
    pub async fn person(self, app: &App, code: &str, verifier: &str) -> Result<Person, String> {
        let client = self.app(app).ok_or("not set up")?;
        let callback = self.callback(app);
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", callback.as_str()),
            ("client_id", client.client_id.as_str()),
            ("client_secret", client.client_secret.as_str()),
        ];
        if self == Self::Google {
            form.push(("code_verifier", verifier));
        }
        let token_url = match self {
            Self::Google => "https://oauth2.googleapis.com/token",
            Self::Discord => "https://discord.com/api/oauth2/token",
        };
        #[derive(Deserialize)]
        struct Token {
            access_token: String,
        }
        let res = app.http.post(token_url).form(&form).send().await.map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("token: {} {}", res.status(), res.text().await.unwrap_or_default()));
        }
        let token: Token = res.json().await.map_err(|e| e.to_string())?;
        let who = match self {
            Self::Google => "https://openidconnect.googleapis.com/v1/userinfo",
            Self::Discord => "https://discord.com/api/users/@me",
        };
        let res = app.http.get(who).bearer_auth(&token.access_token).send().await.map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("userinfo: {}", res.status()));
        }
        match self {
            Self::Google => {
                #[derive(Deserialize)]
                struct Google {
                    sub: String,
                    email: Option<String>,
                    #[serde(default)]
                    email_verified: bool,
                }
                let g: Google = res.json().await.map_err(|e| e.to_string())?;
                let email = g.email.as_deref().and_then(email).ok_or("Google gave no email address")?;
                Ok(Person { subject: g.sub, email, verified: g.email_verified })
            }
            Self::Discord => {
                #[derive(Deserialize)]
                struct Discord {
                    id: String,
                    email: Option<String>,
                    #[serde(default)]
                    verified: bool,
                }
                let d: Discord = res.json().await.map_err(|e| e.to_string())?;
                let email = d.email.as_deref().and_then(email).ok_or("Discord gave no email address")?;
                Ok(Person { subject: d.id, email, verified: d.verified })
            }
        }
    }
}

/// Why someone back from Google or Discord isn't signed in, in words for
/// them.
pub enum Refused {
    Unverified,
    /// Linking one that already signs in to another account.
    Taken,
    Broken,
}

/// The account someone back from a provider signs in to (or linked it to,
/// with `link_to`). New ones are made for a verified address no account
/// has yet.
pub async fn provider_account(app: &App, p: Provider, person: &Person, link_to: Option<i64>) -> Result<i64, Refused> {
    let broken = |e: sqlx::Error| {
        tracing::error!("signing in with {}: {e}", p.name());
        Refused::Broken
    };
    let existing = db::identity(&app.db, p.key(), &person.subject).await.map_err(broken)?;
    if let Some(account_id) = link_to {
        return match existing {
            Some(other) if other != account_id => Err(Refused::Taken),
            _ => {
                db::add_identity(&app.db, account_id, p.key(), &person.subject, &person.email).await.map_err(broken)?;
                Ok(account_id)
            }
        };
    }
    if let Some(account_id) = existing {
        return Ok(account_id);
    }
    if !person.verified {
        return Err(Refused::Unverified);
    }
    let account = db::account_for_email(&app.db, &person.email).await.map_err(broken)?;
    db::add_identity(&app.db, account.id, p.key(), &person.subject, &person.email).await.map_err(broken)?;
    Ok(account.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_kept_lowercase_and_nonsense_is_refused() {
        assert_eq!(email("  Ana@Example.COM ").as_deref(), Some("ana@example.com"));
        for bad in ["", "ana", "ana@", "@example.com", "ana@example", "ana@.com", "a na@example.com", "a@b@c.com"] {
            assert_eq!(email(bad), None, "{bad}");
        }
    }

    #[test]
    fn codes_are_six_digits_and_typed_loosely() {
        for _ in 0..100 {
            let c = new_code();
            assert!(c.len() == 6 && c.bytes().all(|b| b.is_ascii_digit()), "{c}");
        }
        assert_eq!(typed_code(" 123 456 "), "123456");
        assert_eq!(typed_code("123-456"), "123456");
        assert_ne!(code_hash("a@x.com", "123456"), code_hash("b@x.com", "123456"));
    }

    #[test]
    fn pkce_matches_the_rfc() {
        // RFC 7636, appendix B.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn only_this_computer_gets_a_code() {
        assert!(loopback("http://127.0.0.1:53123/signed-in"));
        for bad in [
            "https://127.0.0.1:53123/",
            "http://localhost:53123/",
            "http://[::1]:53123/",
            "http://127.0.0.1/",
            "http://evil.example/",
            "http://user@127.0.0.1:5000/",
            "http://127.0.0.1:5000/#x",
            "hasteclip://signed-in",
        ] {
            assert!(!loopback(bad), "{bad}");
        }
    }

    #[test]
    fn browsers_are_named_plainly() {
        let firefox = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0";
        let safari = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15";
        let chrome =
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";
        assert_eq!(browser_name(firefox), "Firefox on Windows");
        assert_eq!(browser_name(safari), "Safari on macOS");
        assert_eq!(browser_name(chrome), "Chrome on Linux");
        assert_eq!(browser_name(""), "A browser");
        assert_eq!(device_name("  \u{7}Mikael's MacBook Pro "), "Mikael's MacBook Pro");
        assert_eq!(device_name(""), "a computer");
    }
}
