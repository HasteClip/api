//! Accounts and signing in: the queries (see `auth.rs` for how they fit
//! together, and `0004_accounts.sql` for the tables).

use sqlx::PgPool;
use time::OffsetDateTime;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Account {
    pub id: i64,
    pub email: String,
    pub banned_at: Option<OffsetDateTime>,
    pub stripe_customer_id: Option<String>,
    pub subscription_id: Option<String>,
    pub plan: Option<String>,
    pub plan_interval: Option<String>,
    pub plan_status: Option<String>,
    pub plan_period_end: Option<OffsetDateTime>,
    pub plan_cancels: bool,
    pub plan_ended_at: Option<OffsetDateTime>,
    /// A change waiting for the end of what's paid for: to this plan and
    /// interval, then.
    pub plan_next: Option<String>,
    pub plan_next_interval: Option<String>,
    pub plan_next_at: Option<OffsetDateTime>,
}

impl Account {
    /// The plan they have now, if it's one they still get: paid for, or
    /// waiting for a payment Stripe is still trying (`past_due`).
    pub fn plan(&self) -> Option<&str> {
        let status = self.plan_status.as_deref()?;
        matches!(status, "active" | "trialing" | "past_due").then_some(self.plan.as_deref()?)
    }
}

macro_rules! accounts {
    ($rest:literal) => {
        concat!(
            "select id, email, banned_at, stripe_customer_id, subscription_id, plan, plan_interval, ",
            "plan_status, plan_period_end, plan_cancels, plan_ended_at, plan_next, plan_next_interval, plan_next_at ",
            "from accounts ",
            $rest
        )
    };
}

/// An app's token lasts until it goes this long unused; a browser's, less.
pub const APP_SESSION_DAYS: i32 = 365;
pub const WEB_SESSION_DAYS: i32 = 60;
/// How long an app's request to sign in waits for its person.
const REQUEST_MINUTES: i32 = 30;
/// How long an emailed code works, and how many wrong tries it takes.
pub const CODE_MINUTES: i32 = 10;
pub const CODE_TRIES: i32 = 5;
/// Wrong tries at an address's codes in a day, all its codes together: past
/// this, codes for it stop working until the day's up (its emails' links
/// still do). A six-digit code is one in a million a guess, so this, not the
/// code's length, is what keeps guessing hopeless: ten a day is about one in
/// 270 for someone who keeps at it all year.
pub const DAILY_WRONG_TRIES: i64 = 10;
/// How long someone can take at Google or Discord.
const OAUTH_MINUTES: i32 = 15;
/// How long an app has to trade its one-time code for its token.
const GRANT_SECONDS: i32 = 120;

pub async fn account(db: &PgPool, id: i64) -> sqlx::Result<Option<Account>> {
    sqlx::query_as(accounts!("where id = $1")).bind(id).fetch_optional(db).await
}

#[cfg(test)]
pub async fn account_by_email(db: &PgPool, email: &str) -> sqlx::Result<Option<Account>> {
    sqlx::query_as(accounts!("where email = $1")).bind(email).fetch_optional(db).await
}

/// The account for `email` (lowercased by the caller), made if there's
/// none yet.
/// Account `id`'s cloud change count (see `changes.rs`).
pub async fn cloud_version(db: &PgPool, id: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar("select cloud_version from accounts where id = $1")
        .bind(id)
        .fetch_optional(db)
        .await
        .map(|v| v.unwrap_or(0))
}

pub async fn account_for_email(db: &PgPool, email: &str) -> sqlx::Result<Account> {
    sqlx::query("insert into accounts (email) values ($1) on conflict (email) do nothing")
        .bind(email)
        .execute(db)
        .await?;
    sqlx::query_as(accounts!("where email = $1")).bind(email).fetch_one(db).await
}

pub async fn delete_account(db: &PgPool, id: i64) -> sqlx::Result<()> {
    sqlx::query("delete from accounts where id = $1").bind(id).execute(db).await.map(drop)
}

// Google and Discord.

#[derive(Debug, Clone, sqlx::FromRow, PartialEq, Eq)]
pub struct Identity {
    pub provider: String,
    pub subject: String,
    pub email: String,
}

/// The account a Google or Discord account signs in to, if any.
pub async fn identity(db: &PgPool, provider: &str, subject: &str) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar("select account_id from identities where provider = $1 and subject = $2")
        .bind(provider)
        .bind(subject)
        .fetch_optional(db)
        .await
}

/// Link a Google or Discord account to `account_id`. One already linked to
/// another account stays where it is: `false`.
pub async fn add_identity(
    db: &PgPool,
    account_id: i64,
    provider: &str,
    subject: &str,
    email: &str,
) -> sqlx::Result<bool> {
    let r = sqlx::query(
        "insert into identities (provider, subject, account_id, email) values ($1, $2, $3, $4) \
         on conflict (provider, subject) do update set email = excluded.email \
         where identities.account_id = excluded.account_id",
    )
    .bind(provider)
    .bind(subject)
    .bind(account_id)
    .bind(email)
    .execute(db)
    .await?;
    Ok(r.rows_affected() == 1)
}

pub async fn identities_of(db: &PgPool, account_id: i64) -> sqlx::Result<Vec<Identity>> {
    sqlx::query_as("select provider, subject, email from identities where account_id = $1 order by provider")
        .bind(account_id)
        .fetch_all(db)
        .await
}

pub async fn remove_identity(db: &PgPool, account_id: i64, provider: &str) -> sqlx::Result<()> {
    sqlx::query("delete from identities where account_id = $1 and provider = $2")
        .bind(account_id)
        .bind(provider)
        .execute(db)
        .await
        .map(drop)
}

// Sessions.

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Session {
    pub id: i64,
    pub account_id: i64,
    pub kind: String,
    pub device: String,
    pub uploader_id: Option<i64>,
    pub last_used_at: OffsetDateTime,
}

pub async fn add_session(
    db: &PgPool,
    account_id: i64,
    token_hash: &[u8],
    kind: &str,
    device: &str,
    uploader_id: Option<i64>,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "insert into sessions (account_id, token_hash, kind, device, uploader_id) values ($1, $2, $3, $4, $5) \
         returning id",
    )
    .bind(account_id)
    .bind(token_hash)
    .bind(kind)
    .bind(device)
    .bind(uploader_id)
    .fetch_one(db)
    .await
}

/// The session with this token, of this kind, if it's still good: used
/// recently enough, and its account not banned. Using it keeps it good:
/// its last use is written down (at most once a day, so a busy app isn't a
/// write per request).
pub async fn session(db: &PgPool, token_hash: &[u8], kind: &str) -> sqlx::Result<Option<Session>> {
    let days = if kind == "app" { APP_SESSION_DAYS } else { WEB_SESSION_DAYS };
    let found: Option<Session> = sqlx::query_as(
        "select s.id, s.account_id, s.kind, s.device, s.uploader_id, s.last_used_at \
         from sessions s join accounts a on a.id = s.account_id \
         where s.token_hash = $1 and s.kind = $2 and a.banned_at is null \
         and s.last_used_at > now() - make_interval(days => $3)",
    )
    .bind(token_hash)
    .bind(kind)
    .bind(days)
    .fetch_optional(db)
    .await?;
    if let Some(s) = &found
        && s.last_used_at < OffsetDateTime::now_utc() - time::Duration::days(1)
    {
        sqlx::query("update sessions set last_used_at = now() where id = $1").bind(s.id).execute(db).await?;
    }
    Ok(found)
}

/// The account's sessions that still work, the most recently used first.
pub async fn sessions_of(db: &PgPool, account_id: i64) -> sqlx::Result<Vec<Session>> {
    sqlx::query_as(
        "select id, account_id, kind, device, uploader_id, last_used_at from sessions \
         where account_id = $1 and last_used_at > now() - make_interval(days => \
         case when kind = 'app' then $2 else $3 end) order by last_used_at desc",
    )
    .bind(account_id)
    .bind(APP_SESSION_DAYS)
    .bind(WEB_SESSION_DAYS)
    .fetch_all(db)
    .await
}

/// Sign out one of the account's sessions.
pub async fn delete_session(db: &PgPool, account_id: i64, id: i64) -> sqlx::Result<bool> {
    let r = sqlx::query("delete from sessions where account_id = $1 and id = $2")
        .bind(account_id)
        .bind(id)
        .execute(db)
        .await?;
    Ok(r.rows_affected() == 1)
}

pub async fn delete_session_by_token(db: &PgPool, token_hash: &[u8]) -> sqlx::Result<()> {
    sqlx::query("delete from sessions where token_hash = $1").bind(token_hash).execute(db).await.map(drop)
}

// Uploaders that signed in.

/// The app that signed in had this uploader token: its clips join the
/// account, and the token stops working (the app uses its new session's
/// from now on, so a copy of the old one left on the computer is no use).
/// `None` when there's no such uploader, it's banned, or it's another
/// account's.
pub async fn adopt_uploader(
    db: &PgPool,
    token_hash: &[u8],
    account_id: i64,
    unusable: &[u8],
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "update uploaders set account_id = $2, token_hash = $3 where token_hash = $1 and banned_at is null \
         and (account_id is null or account_id = $2) returning id",
    )
    .bind(token_hash)
    .bind(account_id)
    .bind(unusable)
    .fetch_optional(db)
    .await
}

/// A new uploader for an app that signed in without one. Its token is
/// `unusable`: only the session shares as it.
pub async fn add_account_uploader(db: &PgPool, account_id: i64, unusable: &[u8]) -> sqlx::Result<i64> {
    sqlx::query_scalar("insert into uploaders (token_hash, account_id) values ($1, $2) returning id")
        .bind(unusable)
        .bind(account_id)
        .fetch_one(db)
        .await
}

/// One of the account's uploaders (the newest), if it has any: what the
/// web app shares a cloud clip as.
pub async fn uploader_of_account(db: &PgPool, account_id: i64) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar("select id from uploaders where account_id = $1 and banned_at is null order by id desc limit 1")
        .bind(account_id)
        .fetch_optional(db)
        .await
}

/// The account an uploader belongs to, if it signed in.
pub async fn uploader_account(db: &PgPool, uploader_id: i64) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar::<_, Option<i64>>("select account_id from uploaders where id = $1")
        .bind(uploader_id)
        .fetch_optional(db)
        .await
        .map(Option::flatten)
}

// Signing in.

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Request {
    pub id: String,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub state: String,
    pub device: String,
}

pub async fn add_request(db: &PgPool, r: &Request) -> sqlx::Result<()> {
    sqlx::query(
        "insert into sign_in_requests (id, redirect_uri, code_challenge, state, device) values ($1, $2, $3, $4, $5)",
    )
    .bind(&r.id)
    .bind(&r.redirect_uri)
    .bind(&r.code_challenge)
    .bind(&r.state)
    .bind(&r.device)
    .execute(db)
    .await
    .map(drop)
}

/// An app's request to sign in, while it's still waiting.
pub async fn request(db: &PgPool, id: &str) -> sqlx::Result<Option<Request>> {
    sqlx::query_as(
        "select id, redirect_uri, code_challenge, state, device from sign_in_requests \
         where id = $1 and created_at > now() - make_interval(mins => $2)",
    )
    .bind(id)
    .bind(REQUEST_MINUTES)
    .fetch_optional(db)
    .await
}

pub async fn delete_request(db: &PgPool, id: &str) -> sqlx::Result<()> {
    sqlx::query("delete from sign_in_requests where id = $1").bind(id).execute(db).await.map(drop)
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct EmailCode {
    pub id: i64,
    pub email: String,
    pub code_hash: Vec<u8>,
    pub browser_hash: Vec<u8>,
    pub request_id: Option<String>,
    pub next: Option<String>,
}

pub struct NewCode<'a> {
    pub email: &'a str,
    pub code_hash: &'a [u8],
    pub link_hash: &'a [u8],
    pub browser_hash: &'a [u8],
    pub request_id: Option<&'a str>,
    pub next: Option<&'a str>,
}

/// A new code for `email`. The ones sent before it stop working, so only
/// the newest email's code does.
pub async fn add_code(db: &PgPool, c: &NewCode<'_>) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query("update email_codes set used_at = now() where email = $1 and used_at is null")
        .bind(c.email)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "insert into email_codes (email, code_hash, link_hash, browser_hash, request_id, next) \
         values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(c.email)
    .bind(c.code_hash)
    .bind(c.link_hash)
    .bind(c.browser_hash)
    .bind(c.request_id)
    .bind(c.next)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

/// How many codes were sent to `email` in the last hour, and the last day.
pub async fn codes_sent(db: &PgPool, email: &str) -> sqlx::Result<(i64, i64)> {
    sqlx::query_as(
        "select count(*) filter (where created_at > now() - interval '1 hour'), count(*) from email_codes \
         where email = $1 and created_at > now() - interval '1 day'",
    )
    .bind(email)
    .fetch_one(db)
    .await
}

/// Wrong tries at `email`'s codes in the last day.
pub async fn wrong_tries_today(db: &PgPool, email: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "select coalesce(sum(tries), 0)::bigint from email_codes where email = $1 and created_at > now() - interval '1 day'",
    )
    .bind(email)
    .fetch_one(db)
    .await
}

macro_rules! codes {
    ($rest:literal) => {
        concat!(
            "select id, email, code_hash, browser_hash, request_id, next from email_codes ",
            "where used_at is null and created_at > now() - make_interval(mins => $2) and ",
            $rest
        )
    };
}

/// The code that works for `email` now, if one does.
pub async fn current_code(db: &PgPool, email: &str) -> sqlx::Result<Option<EmailCode>> {
    sqlx::query_as(codes!("email = $1 order by created_at desc limit 1"))
        .bind(email)
        .bind(CODE_MINUTES)
        .fetch_optional(db)
        .await
}

/// The code an email's link is for, if it still works.
pub async fn code_by_link(db: &PgPool, link_hash: &[u8]) -> sqlx::Result<Option<EmailCode>> {
    sqlx::query_as(codes!("link_hash = $1")).bind(link_hash).bind(CODE_MINUTES).fetch_optional(db).await
}

/// A wrong try at a code: how many there have been. Past the limit, the
/// code stops working.
pub async fn wrong_try(db: &PgPool, id: i64) -> sqlx::Result<i32> {
    sqlx::query_scalar(
        "update email_codes set tries = tries + 1, used_at = case when tries + 1 >= $2 then now() end \
         where id = $1 returning tries",
    )
    .bind(id)
    .bind(CODE_TRIES)
    .fetch_one(db)
    .await
}

/// The code was used: it can't be again. `false` if it already had been
/// (two tabs signing in at once: only one gets in).
pub async fn use_code(db: &PgPool, id: i64) -> sqlx::Result<bool> {
    let r = sqlx::query("update email_codes set used_at = now() where id = $1 and used_at is null")
        .bind(id)
        .execute(db)
        .await?;
    Ok(r.rows_affected() == 1)
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct OauthState {
    pub provider: String,
    pub verifier: String,
    pub request_id: Option<String>,
    pub next: Option<String>,
    pub link_to: Option<i64>,
    pub browser_hash: Vec<u8>,
}

pub async fn add_oauth_state(db: &PgPool, state: &str, s: &OauthState) -> sqlx::Result<()> {
    sqlx::query(
        "insert into oauth_states (state, provider, verifier, request_id, next, link_to, browser_hash) \
         values ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(state)
    .bind(&s.provider)
    .bind(&s.verifier)
    .bind(&s.request_id)
    .bind(&s.next)
    .bind(s.link_to)
    .bind(&s.browser_hash)
    .execute(db)
    .await
    .map(drop)
}

/// Someone's back from Google or Discord: what they went for (once only).
pub async fn take_oauth_state(db: &PgPool, state: &str) -> sqlx::Result<Option<OauthState>> {
    sqlx::query_as(
        "delete from oauth_states where state = $1 and created_at > now() - make_interval(mins => $2) \
         returning provider, verifier, request_id, next, link_to, browser_hash",
    )
    .bind(state)
    .bind(OAUTH_MINUTES)
    .fetch_optional(db)
    .await
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Grant {
    pub account_id: i64,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub device: String,
}

pub async fn add_grant(db: &PgPool, code_hash: &[u8], g: &Grant) -> sqlx::Result<()> {
    sqlx::query(
        "insert into app_grants (code_hash, account_id, redirect_uri, code_challenge, device) \
         values ($1, $2, $3, $4, $5)",
    )
    .bind(code_hash)
    .bind(g.account_id)
    .bind(&g.redirect_uri)
    .bind(&g.code_challenge)
    .bind(&g.device)
    .execute(db)
    .await
    .map(drop)
}

/// An app trading its one-time code: the grant, once only.
pub async fn take_grant(db: &PgPool, code_hash: &[u8]) -> sqlx::Result<Option<Grant>> {
    sqlx::query_as(
        "delete from app_grants where code_hash = $1 and created_at > now() - make_interval(secs => $2) \
         returning account_id, redirect_uri, code_challenge, device",
    )
    .bind(code_hash)
    .bind(f64::from(GRANT_SECONDS))
    .fetch_optional(db)
    .await
}

/// Forget what's expired: requests, codes and grants nobody used, and
/// sessions unused for too long.
pub async fn forget_expired(db: &PgPool) -> sqlx::Result<()> {
    sqlx::query("delete from sign_in_requests where created_at < now() - interval '1 day'").execute(db).await?;
    sqlx::query("delete from email_codes where created_at < now() - interval '1 day'").execute(db).await?;
    sqlx::query("delete from oauth_states where created_at < now() - interval '1 day'").execute(db).await?;
    sqlx::query("delete from app_grants where created_at < now() - interval '1 day'").execute(db).await?;
    sqlx::query(
        "delete from sessions where last_used_at < now() - make_interval(days => \
         case when kind = 'app' then $1 else $2 end)",
    )
    .bind(APP_SESSION_DAYS)
    .bind(WEB_SESSION_DAYS)
    .execute(db)
    .await?;
    Ok(())
}

// Plans (see `billing.rs`).

/// What Stripe says of an account's subscription.
pub struct PlanState<'a> {
    pub subscription_id: &'a str,
    pub plan: &'a str,
    pub interval: &'a str,
    pub status: &'a str,
    pub period_end: Option<OffsetDateTime>,
    pub cancels: bool,
    /// A change waiting for the end of the period: plan, interval, when.
    pub next: Option<(&'a str, &'a str, OffsetDateTime)>,
}

pub async fn set_customer(db: &PgPool, account_id: i64, customer_id: &str) -> sqlx::Result<()> {
    sqlx::query("update accounts set stripe_customer_id = $2 where id = $1")
        .bind(account_id)
        .bind(customer_id)
        .execute(db)
        .await
        .map(drop)
}

pub async fn account_by_customer(db: &PgPool, customer_id: &str) -> sqlx::Result<Option<Account>> {
    sqlx::query_as(accounts!("where stripe_customer_id = $1")).bind(customer_id).fetch_optional(db).await
}

/// Write down the subscription as Stripe has it now. One that's ended
/// leaves the account on the free plan, from now.
pub async fn set_plan(db: &PgPool, account_id: i64, p: &PlanState<'_>) -> sqlx::Result<()> {
    let ended = matches!(p.status, "canceled" | "unpaid" | "incomplete_expired");
    sqlx::query(
        "update accounts set subscription_id = $2, plan = $3, plan_interval = $4, plan_status = $5, \
         plan_period_end = $6, plan_cancels = $7, \
         plan_ended_at = case when $8 and plan_status in ('active', 'trialing', 'past_due') then now() \
         else plan_ended_at end, plan_next = $9, plan_next_interval = $10, plan_next_at = $11 where id = $1",
    )
    .bind(account_id)
    .bind(p.subscription_id)
    .bind(p.plan)
    .bind(p.interval)
    .bind(p.status)
    .bind(p.period_end)
    .bind(p.cancels)
    .bind(ended)
    .bind(p.next.map(|n| n.0))
    .bind(p.next.map(|n| n.1))
    .bind(p.next.map(|n| n.2))
    .execute(db)
    .await
    .map(drop)
}

// Clips of accounts.

/// What an account has shared, from every computer it's signed in on: as
/// `db::usage`.
pub async fn usage(db: &PgPool, account_id: i64) -> sqlx::Result<(i64, i64)> {
    sqlx::query_as(
        "select coalesce(sum(size), 0)::bigint, count(*) filter (where created_at > now() - interval '1 day') \
         from clips where uploader_id in (select id from uploaders where account_id = $1)",
    )
    .bind(account_id)
    .fetch_one(db)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::ids;

    async fn someone(db: &PgPool) -> Account {
        account_for_email(db, "ana@example.com").await.unwrap()
    }

    #[sqlx::test]
    async fn an_email_has_one_account(db: PgPool) {
        let a = someone(&db).await;
        let again = account_for_email(&db, "ana@example.com").await.unwrap();
        assert_eq!(a.id, again.id);
        assert_eq!(account_by_email(&db, "ana@example.com").await.unwrap().unwrap().id, a.id);
        assert!(account_by_email(&db, "bo@example.com").await.unwrap().is_none());
        assert_eq!(a.plan(), None);
    }

    #[sqlx::test]
    async fn a_google_account_signs_in_to_one_account_only(db: PgPool) {
        let ana = someone(&db).await;
        let bo = account_for_email(&db, "bo@example.com").await.unwrap();
        assert!(add_identity(&db, ana.id, "google", "123", "ana@example.com").await.unwrap());
        assert_eq!(identity(&db, "google", "123").await.unwrap(), Some(ana.id));
        // Linking it again to the same account is fine; to another isn't.
        assert!(add_identity(&db, ana.id, "google", "123", "ana@gmail.com").await.unwrap());
        assert!(!add_identity(&db, bo.id, "google", "123", "bo@example.com").await.unwrap());
        assert_eq!(identity(&db, "google", "123").await.unwrap(), Some(ana.id));
        assert_eq!(identities_of(&db, ana.id).await.unwrap()[0].email, "ana@gmail.com");
        remove_identity(&db, ana.id, "google").await.unwrap();
        assert_eq!(identity(&db, "google", "123").await.unwrap(), None);
    }

    #[sqlx::test]
    async fn sessions_work_until_unused_for_long(db: PgPool) {
        let a = someone(&db).await;
        let token = ids::token();
        let hash = ids::token_hash(&token);
        let id = add_session(&db, a.id, &hash, "app", "Mac", None).await.unwrap();
        assert_eq!(session(&db, &hash, "app").await.unwrap().unwrap().id, id);
        // A web session's token isn't an app's.
        assert!(session(&db, &hash, "web").await.unwrap().is_none());

        // Used 300 days ago: still good, and now it's been used today.
        sqlx::query("update sessions set last_used_at = now() - interval '300 days'").execute(&db).await.unwrap();
        assert!(session(&db, &hash, "app").await.unwrap().is_some());
        let used: OffsetDateTime =
            sqlx::query_scalar("select last_used_at from sessions").fetch_one(&db).await.unwrap();
        assert!(used > OffsetDateTime::now_utc() - time::Duration::minutes(1));

        // Unused for over a year: signed out.
        sqlx::query("update sessions set last_used_at = now() - interval '400 days'").execute(&db).await.unwrap();
        assert!(session(&db, &hash, "app").await.unwrap().is_none());
        assert!(sessions_of(&db, a.id).await.unwrap().is_empty());
        forget_expired(&db).await.unwrap();
        assert_eq!(sqlx::query_scalar::<_, i64>("select count(*) from sessions").fetch_one(&db).await.unwrap(), 0);
    }

    #[sqlx::test]
    async fn a_session_signs_out_and_a_ban_signs_everyone_out(db: PgPool) {
        let a = someone(&db).await;
        let hash = ids::token_hash(&ids::token());
        let id = add_session(&db, a.id, &hash, "web", "Firefox", None).await.unwrap();
        assert!(session(&db, &hash, "web").await.unwrap().is_some());
        sqlx::query("update accounts set banned_at = now()").execute(&db).await.unwrap();
        assert!(session(&db, &hash, "web").await.unwrap().is_none());
        assert!(delete_session(&db, a.id, id).await.unwrap());
        assert!(!delete_session(&db, a.id, id).await.unwrap());
    }

    #[sqlx::test]
    async fn an_app_that_signs_in_brings_its_clips(db: PgPool) {
        let a = someone(&db).await;
        let old = ids::token();
        let u = db::add_uploader(&db, &ids::token_hash(&old)).await.unwrap();
        let unusable = ids::token_hash(&ids::token());
        assert_eq!(adopt_uploader(&db, &ids::token_hash(&old), a.id, &unusable).await.unwrap(), Some(u));
        assert_eq!(uploader_account(&db, u).await.unwrap(), Some(a.id));
        // The old token doesn't work anymore.
        assert_eq!(db::uploader(&db, &ids::token_hash(&old)).await.unwrap(), None);
        // Another account can't take it.
        let bo = account_for_email(&db, "bo@example.com").await.unwrap();
        assert_eq!(adopt_uploader(&db, &unusable, bo.id, &ids::token_hash("x")).await.unwrap(), None);
        let fresh = add_account_uploader(&db, a.id, &ids::token_hash(&ids::token())).await.unwrap();
        assert_eq!(uploader_account(&db, fresh).await.unwrap(), Some(a.id));
    }

    #[sqlx::test]
    async fn only_the_newest_code_works_and_not_for_long(db: PgPool) {
        fn code(n: &str) -> NewCode<'_> {
            NewCode {
                email: "ana@example.com",
                code_hash: b"c",
                link_hash: n.as_bytes(),
                browser_hash: b"b",
                request_id: None,
                next: None,
            }
        }
        add_code(&db, &code("first")).await.unwrap();
        let first = current_code(&db, "ana@example.com").await.unwrap().unwrap();
        add_code(&db, &code("second")).await.unwrap();
        let second = current_code(&db, "ana@example.com").await.unwrap().unwrap();
        assert_ne!(first.id, second.id);
        assert!(code_by_link(&db, b"first").await.unwrap().is_none());
        assert_eq!(code_by_link(&db, b"second").await.unwrap().unwrap().id, second.id);
        assert_eq!(codes_sent(&db, "ana@example.com").await.unwrap(), (2, 2));

        // Wrong tries use it up.
        for n in 1..CODE_TRIES {
            assert_eq!(wrong_try(&db, second.id).await.unwrap(), n);
            assert!(current_code(&db, "ana@example.com").await.unwrap().is_some());
        }
        assert_eq!(wrong_try(&db, second.id).await.unwrap(), CODE_TRIES);
        assert!(current_code(&db, "ana@example.com").await.unwrap().is_none());

        assert_eq!(wrong_tries_today(&db, "ana@example.com").await.unwrap(), i64::from(CODE_TRIES));
        assert_eq!(wrong_tries_today(&db, "bo@example.com").await.unwrap(), 0);

        // And so does time.
        add_code(&db, &code("third")).await.unwrap();
        sqlx::query("update email_codes set created_at = now() - interval '11 minutes'").execute(&db).await.unwrap();
        assert!(current_code(&db, "ana@example.com").await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn a_code_or_grant_is_used_once(db: PgPool) {
        let a = someone(&db).await;
        add_code(
            &db,
            &NewCode {
                email: &a.email,
                code_hash: b"c",
                link_hash: b"l",
                browser_hash: b"b",
                request_id: None,
                next: None,
            },
        )
        .await
        .unwrap();
        let c = current_code(&db, &a.email).await.unwrap().unwrap();
        assert!(use_code(&db, c.id).await.unwrap());
        assert!(!use_code(&db, c.id).await.unwrap());

        let g = Grant {
            account_id: a.id,
            redirect_uri: "http://127.0.0.1:5000/".into(),
            code_challenge: "x".into(),
            device: "Mac".into(),
        };
        add_grant(&db, b"code", &g).await.unwrap();
        assert_eq!(take_grant(&db, b"code").await.unwrap().unwrap().account_id, a.id);
        assert!(take_grant(&db, b"code").await.unwrap().is_none());
        add_grant(&db, b"late", &g).await.unwrap();
        sqlx::query("update app_grants set created_at = now() - interval '3 minutes'").execute(&db).await.unwrap();
        assert!(take_grant(&db, b"late").await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn requests_and_oauth_states_wait_a_while(db: PgPool) {
        let r = Request {
            id: "req".into(),
            redirect_uri: "http://127.0.0.1:5000/".into(),
            code_challenge: "x".into(),
            state: "s".into(),
            device: "Mac".into(),
        };
        add_request(&db, &r).await.unwrap();
        assert_eq!(request(&db, "req").await.unwrap().unwrap().state, "s");
        sqlx::query("update sign_in_requests set created_at = now() - interval '31 minutes'")
            .execute(&db)
            .await
            .unwrap();
        assert!(request(&db, "req").await.unwrap().is_none());

        let s = OauthState {
            provider: "google".into(),
            verifier: "v".into(),
            request_id: Some("req".into()),
            next: None,
            link_to: None,
            browser_hash: b"b".to_vec(),
        };
        add_oauth_state(&db, "st", &s).await.unwrap();
        assert_eq!(take_oauth_state(&db, "st").await.unwrap().unwrap().verifier, "v");
        assert!(take_oauth_state(&db, "st").await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn a_plan_that_ends_starts_the_free_clock(db: PgPool) {
        let a = someone(&db).await;
        set_customer(&db, a.id, "cus_1").await.unwrap();
        assert_eq!(account_by_customer(&db, "cus_1").await.unwrap().unwrap().id, a.id);
        let mut p = PlanState {
            subscription_id: "sub_1",
            plan: "plus",
            interval: "year",
            status: "active",
            period_end: None,
            cancels: false,
            next: None,
        };
        set_plan(&db, a.id, &p).await.unwrap();
        let now = account(&db, a.id).await.unwrap().unwrap();
        assert_eq!(now.plan(), Some("plus"));
        assert!(now.plan_ended_at.is_none());

        // Stripe still trying a card: they keep it.
        p.status = "past_due";
        set_plan(&db, a.id, &p).await.unwrap();
        assert_eq!(account(&db, a.id).await.unwrap().unwrap().plan(), Some("plus"));

        p.status = "canceled";
        set_plan(&db, a.id, &p).await.unwrap();
        let ended = account(&db, a.id).await.unwrap().unwrap();
        assert_eq!(ended.plan(), None);
        let when = ended.plan_ended_at.unwrap();
        // Told again: it ended when it first did.
        set_plan(&db, a.id, &p).await.unwrap();
        assert_eq!(account(&db, a.id).await.unwrap().unwrap().plan_ended_at, Some(when));
    }
}
