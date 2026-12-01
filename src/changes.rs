//! Word of an account's cloud changing, as it happens. Each account has a
//! change count (`accounts.cloud_version`), raised by the database itself on
//! everything the app and the web app show (see `0012_cloud_changes.sql`),
//! which says so (`NOTIFY cloud_changed, '<account>'`) as the change commits.
//!
//! `GET /v1/cloud/changes?since=N` (the app) and `GET /api/cloud/changes`
//! (the web app) answer `{"version": n}` at once when the count isn't `N`
//! (it moved, or `N` isn't one it had: no `since` at all, or a database
//! started afresh), else as soon as it moves, or after [`WAIT`] with nothing
//! (under Cloudflare's 100 s). The app keeps one open and fetches its list
//! only when the count moves; a request that drops is just asked again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use sqlx::postgres::PgListener;
use tokio::sync::Notify;

use crate::App;
use crate::account_api::Signed;
use crate::api::ApiError;
use crate::db;

/// How long a request waits for a change before answering with none.
pub const WAIT: Duration = Duration::from_secs(50);

/// Requests waiting for their accounts' changes.
#[derive(Default)]
pub struct Changes {
    waiting: Mutex<HashMap<i64, Arc<Notify>>>,
    stopping: AtomicBool,
}

impl Changes {
    fn of(&self, account: i64) -> Arc<Notify> {
        let mut w = self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        w.entry(account).or_default().clone()
    }

    /// Account `account`'s cloud changed: its waiting requests answer.
    pub fn changed(&self, account: i64) {
        let w = self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(n) = w.get(&account) {
            n.notify_waiters();
        }
    }

    /// Every waiting request answers now (word may have been missed while
    /// the database's was away, or the server's stopping).
    pub fn wake_all(&self) {
        let mut w = self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for n in w.values() {
            n.notify_waiters();
        }
        // Accounts nothing's waiting for any more.
        w.retain(|_, n| Arc::strong_count(n) > 1);
    }

    /// The server's stopping: nothing waits any more (it would hold up the
    /// stop for as long as [`WAIT`]).
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.wake_all();
    }

    fn stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }
}

/// Listen for the database's word of changes, for as long as the server
/// runs; started afresh if the connection goes.
pub fn listen(db: PgPool, changes: Arc<Changes>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            match PgListener::connect_with(&db).await {
                Ok(mut l) => match l.listen("cloud_changed").await {
                    Ok(()) => {
                        // Word may have gone by unheard meanwhile.
                        changes.wake_all();
                        while let Ok(n) = l.recv().await {
                            if let Ok(account) = n.payload().parse::<i64>() {
                                changes.changed(account);
                            }
                        }
                    }
                    Err(e) => tracing::warn!("cloud changes: couldn't listen: {e}"),
                },
                Err(e) => tracing::warn!("cloud changes: couldn't connect: {e}"),
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    })
}

/// Account `account`'s change count once it isn't `since` any more, or as
/// it is after `wait` with nothing. Woken with nothing changed (word that
/// may have been missed, so everything looks again), it waits on.
pub async fn wait_for(
    db: &PgPool,
    changes: &Changes,
    account: i64,
    since: Option<i64>,
    wait: Duration,
) -> sqlx::Result<i64> {
    let Some(since) = since else { return db::accounts::cloud_version(db, account).await };
    let until = tokio::time::Instant::now() + wait;
    loop {
        let n = changes.of(account);
        let notified = n.notified();
        tokio::pin!(notified);
        // Listening before looking: a change between the two still wakes it.
        notified.as_mut().enable();
        let now = db::accounts::cloud_version(db, account).await?;
        if now != since || changes.stopping() {
            return Ok(now);
        }
        if tokio::time::timeout_at(until, notified).await.is_err() {
            return Ok(now);
        }
    }
}

#[derive(Deserialize)]
pub struct Since {
    since: Option<i64>,
}

impl Since {
    pub fn since(&self) -> Option<i64> {
        self.since
    }
}

#[derive(Serialize)]
pub struct Version {
    pub version: i64,
}

pub async fn changes(
    State(app): State<Arc<App>>,
    signed: Signed,
    Query(q): Query<Since>,
) -> Result<Json<Version>, ApiError> {
    let version = wait_for(&app.db, &app.changes, signed.account.id, q.since, WAIT).await?;
    Ok(Json(Version { version }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[sqlx::test]
    async fn a_change_answers_at_once_and_quiet_waits(db: PgPool) {
        let a = db::accounts::account_for_email(&db, "ana@example.com").await.unwrap();
        let changes = Arc::new(Changes::default());
        let listener = listen(db.clone(), changes.clone());
        let v0 = wait_for(&db, &changes, a.id, None, WAIT).await.unwrap();
        // Nothing changes: it waits it out, and says the same.
        let t = std::time::Instant::now();
        assert_eq!(wait_for(&db, &changes, a.id, Some(v0), Duration::from_millis(300)).await.unwrap(), v0);
        assert!(t.elapsed() >= Duration::from_millis(300));
        // A collection made while it waits: it answers then, long before its wait is up.
        let waiting = {
            let (db, changes) = (db.clone(), changes.clone());
            tokio::spawn(async move { wait_for(&db, &changes, a.id, Some(v0), Duration::from_secs(20)).await.unwrap() })
        };
        tokio::time::sleep(Duration::from_millis(300)).await;
        let t = std::time::Instant::now();
        db::collections::put(&db, a.id, "c1", b"sealed").await.unwrap();
        let v1 = waiting.await.unwrap();
        assert!(v1 > v0, "the count moved");
        assert!(t.elapsed() < Duration::from_secs(5), "answered at the change, not at the end of its wait");
        // Asked with a count it's past: at once.
        assert_eq!(wait_for(&db, &changes, a.id, Some(v0), WAIT).await.unwrap(), v1);
        listener.abort();
    }
}
