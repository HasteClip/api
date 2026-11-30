//! Cloud clips: the queries (see `cloud.rs`, and `0005_cloud.sql` for the
//! table).

use sqlx::PgPool;
use sqlx::types::Json;
use time::OffsetDateTime;

/// How long a deleted clip stays in Recently deleted.
pub const DELETED_DAYS: i32 = 30;
/// How long clips stay (to download, or keep with a new plan) after a plan
/// ends.
pub const KEPT_AFTER_PLAN_DAYS: i32 = 90;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct CloudClip {
    pub id: String,
    pub account_id: i64,
    pub state: String,
    pub wrapped_key: Vec<u8>,
    pub meta: Vec<u8>,
    pub video_key: String,
    pub video_size: i64,
    pub web_key: Option<String>,
    pub web_size: Option<i64>,
    pub thumb_key: Option<String>,
    pub thumb_size: Option<i64>,
    pub assets_key: Option<String>,
    pub assets_size: Option<i64>,
    pub uploads: Json<std::collections::HashMap<String, String>>,
    pub duration_ms: i32,
    pub width: i32,
    pub height: i32,
    pub fps: Option<f32>,
    pub recorded_at: OffsetDateTime,
    pub deleted_at: Option<OffsetDateTime>,
    pub replaces: Option<String>,
}

impl CloudClip {
    pub fn is_ready(&self) -> bool {
        self.state == "ready"
    }

    /// The bytes it counts against its account's storage: the clip and its
    /// edit folder. The web copy and picture are ours to keep.
    pub fn counted(&self) -> i64 {
        self.video_size + self.assets_size.unwrap_or(0)
    }
}

macro_rules! cloud_clips {
    ($rest:literal) => {
        concat!(
            "select id, account_id, state, wrapped_key, meta, video_key, video_size, web_key, web_size, thumb_key, ",
            "thumb_size, assets_key, assets_size, uploads, duration_ms, width, height, fps, recorded_at, ",
            "deleted_at, replaces from cloud_clips ",
            $rest
        )
    };
}

pub struct NewCloudClip<'a> {
    pub id: &'a str,
    pub account_id: i64,
    pub wrapped_key: &'a [u8],
    pub meta: &'a [u8],
    pub video_key: &'a str,
    pub video_size: i64,
    pub web_key: Option<&'a str>,
    pub web_size: Option<i64>,
    pub thumb_key: Option<&'a str>,
    pub thumb_size: Option<i64>,
    pub assets_key: Option<&'a str>,
    pub assets_size: Option<i64>,
    pub uploads: &'a std::collections::HashMap<String, String>,
    pub duration_ms: i32,
    pub width: i32,
    pub height: i32,
    pub fps: Option<f32>,
    pub recorded_at: OffsetDateTime,
    pub replaces: Option<&'a str>,
}

pub async fn add(db: &PgPool, c: &NewCloudClip<'_>) -> sqlx::Result<()> {
    sqlx::query(
        "insert into cloud_clips (id, account_id, wrapped_key, meta, video_key, video_size, web_key, web_size, \
         thumb_key, thumb_size, assets_key, assets_size, uploads, duration_ms, width, height, fps, recorded_at, \
         replaces) values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19)",
    )
    .bind(c.id)
    .bind(c.account_id)
    .bind(c.wrapped_key)
    .bind(c.meta)
    .bind(c.video_key)
    .bind(c.video_size)
    .bind(c.web_key)
    .bind(c.web_size)
    .bind(c.thumb_key)
    .bind(c.thumb_size)
    .bind(c.assets_key)
    .bind(c.assets_size)
    .bind(Json(c.uploads))
    .bind(c.duration_ms)
    .bind(c.width)
    .bind(c.height)
    .bind(c.fps)
    .bind(c.recorded_at)
    .bind(c.replaces)
    .execute(db)
    .await
    .map(drop)
}

pub async fn get(db: &PgPool, id: &str) -> sqlx::Result<Option<CloudClip>> {
    sqlx::query_as(cloud_clips!("where id = $1")).bind(id).fetch_optional(db).await
}

/// An account's clips, ready or not, Recently deleted too; newest recorded
/// first.
pub async fn of_account(db: &PgPool, account_id: i64) -> sqlx::Result<Vec<CloudClip>> {
    sqlx::query_as(cloud_clips!("where account_id = $1 order by recorded_at desc")).bind(account_id).fetch_all(db).await
}

/// Bytes an account has in its storage: every clip not in Recently deleted,
/// uploaded or on its way.
pub async fn used(db: &PgPool, account_id: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "select coalesce(sum(video_size + coalesce(assets_size, 0)), 0)::bigint from cloud_clips \
         where account_id = $1 and deleted_at is null",
    )
    .bind(account_id)
    .fetch_one(db)
    .await
}

pub async fn mark_ready(db: &PgPool, id: &str) -> sqlx::Result<()> {
    sqlx::query("update cloud_clips set state = 'ready', ready_at = now(), uploads = '{}' where id = $1")
        .bind(id)
        .execute(db)
        .await
        .map(drop)
}

pub async fn set_meta(db: &PgPool, id: &str, meta: &[u8]) -> sqlx::Result<()> {
    sqlx::query("update cloud_clips set meta = $2 where id = $1").bind(id).bind(meta).execute(db).await.map(drop)
}

/// Into Recently deleted (`true`), or back out of it.
pub async fn set_deleted(db: &PgPool, id: &str, deleted: bool) -> sqlx::Result<()> {
    sqlx::query("update cloud_clips set deleted_at = case when $2 then now() end where id = $1")
        .bind(id)
        .bind(deleted)
        .execute(db)
        .await
        .map(drop)
}

pub async fn remove(db: &PgPool, id: &str) -> sqlx::Result<()> {
    sqlx::query("delete from cloud_clips where id = $1").bind(id).execute(db).await.map(drop)
}

/// Clips due to go for good: out of Recently deleted's 30 days, uploads
/// that never finished in a day, and those of accounts whose plan ended over
/// 90 days ago (or that have none at all now, for as long).
pub async fn due(db: &PgPool) -> sqlx::Result<Vec<CloudClip>> {
    sqlx::query_as(cloud_clips!(
        "where deleted_at < now() - make_interval(days => $1) \
         or (state = 'uploading' and created_at < now() - interval '1 day') \
         or account_id in (select id from accounts where not (plan is not null \
             and plan_status in ('active', 'trialing', 'past_due')) \
             and coalesce(plan_ended_at, created_at) < now() - make_interval(days => $2)) \
         order by created_at limit 500"
    ))
    .bind(DELETED_DAYS)
    .bind(KEPT_AFTER_PLAN_DAYS)
    .fetch_all(db)
    .await
}

// Share links of cloud clips.

/// The share link of a cloud clip, if it has one.
pub async fn link_of(db: &PgPool, cloud_clip_id: &str) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar("select id from clips where cloud_clip_id = $1").bind(cloud_clip_id).fetch_optional(db).await
}

pub struct NewLink<'a> {
    pub id: &'a str,
    pub uploader_id: i64,
    pub cloud_clip_id: &'a str,
    pub title: &'a str,
    pub game: Option<&'a str>,
    pub video_key: &'a str,
    pub size: i64,
    pub duration_ms: i32,
    pub width: i32,
    pub height: i32,
    pub fps: Option<f32>,
}

/// A share link of a cloud clip: ready at once (its files are uploaded).
pub async fn add_link(db: &PgPool, l: &NewLink<'_>) -> sqlx::Result<()> {
    sqlx::query(
        "insert into clips (id, uploader_id, state, video_key, size, duration_ms, width, height, fps, title, game, \
         cloud_clip_id, ready_at) values ($1, $2, 'ready', $3, $4, $5, $6, $7, $8, $9, $10, $11, now())",
    )
    .bind(l.id)
    .bind(l.uploader_id)
    .bind(l.video_key)
    .bind(l.size)
    .bind(l.duration_ms)
    .bind(l.width)
    .bind(l.height)
    .bind(l.fps)
    .bind(l.title)
    .bind(l.game)
    .bind(l.cloud_clip_id)
    .execute(db)
    .await
    .map(drop)
}

/// A new version of a cloud clip is uploaded: its link (if any) moves to it,
/// with what it plays now.
pub async fn move_link(db: &PgPool, from: &str, to: &CloudClip) -> sqlx::Result<()> {
    sqlx::query(
        "update clips set cloud_clip_id = $2, video_key = $3, size = $4, duration_ms = $5, width = $6, height = $7, \
         fps = $8, version = version + 1 where cloud_clip_id = $1",
    )
    .bind(from)
    .bind(&to.id)
    .bind(to.web_key.as_deref().unwrap_or(&to.video_key))
    .bind(to.web_size.unwrap_or(to.video_size))
    .bind(to.duration_ms)
    .bind(to.width)
    .bind(to.height)
    .bind(to.fps)
    .execute(db)
    .await
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::accounts;

    fn clip<'a>(id: &'a str, account: i64, uploads: &'a std::collections::HashMap<String, String>) -> NewCloudClip<'a> {
        NewCloudClip {
            id,
            account_id: account,
            wrapped_key: b"k",
            meta: b"m",
            video_key: "cloud/x/video",
            video_size: 1000,
            web_key: Some("cloud/x/web"),
            web_size: Some(100),
            thumb_key: None,
            thumb_size: None,
            assets_key: Some("cloud/x/assets"),
            assets_size: Some(500),
            uploads,
            duration_ms: 30_000,
            width: 1920,
            height: 1080,
            fps: Some(60.0),
            recorded_at: OffsetDateTime::now_utc(),
            replaces: None,
        }
    }

    async fn with_plan(db: &PgPool) -> i64 {
        let a = accounts::account_for_email(db, "ana@example.com").await.unwrap();
        let p = accounts::PlanState {
            subscription_id: "sub",
            plan: "plus",
            interval: "month",
            status: "active",
            period_end: None,
            cancels: false,
        };
        accounts::set_plan(db, a.id, &p).await.unwrap();
        a.id
    }

    #[sqlx::test]
    async fn storage_counts_clips_not_copies_or_deleted(db: PgPool) {
        let a = with_plan(&db).await;
        let none = Default::default();
        add(&db, &clip("c1", a, &none)).await.unwrap();
        add(&db, &clip("c2", a, &none)).await.unwrap();
        assert_eq!(used(&db, a).await.unwrap(), 3000, "the clip and its edit folder, not the web copy");
        set_deleted(&db, "c2", true).await.unwrap();
        assert_eq!(used(&db, a).await.unwrap(), 1500);
        assert!(get(&db, "c2").await.unwrap().unwrap().deleted_at.is_some());
        set_deleted(&db, "c2", false).await.unwrap();
        assert_eq!(used(&db, a).await.unwrap(), 3000);
        assert_eq!(of_account(&db, a).await.unwrap().len(), 2);
    }

    #[sqlx::test]
    async fn what_goes_for_good(db: PgPool) {
        let a = with_plan(&db).await;
        let none = Default::default();
        for id in ["kept", "deleted", "olddeleted", "stale"] {
            add(&db, &clip(id, a, &none)).await.unwrap();
        }
        for id in ["kept", "deleted", "olddeleted"] {
            mark_ready(&db, id).await.unwrap();
        }
        set_deleted(&db, "deleted", true).await.unwrap();
        set_deleted(&db, "olddeleted", true).await.unwrap();
        sqlx::query("update cloud_clips set deleted_at = now() - interval '31 days' where id = 'olddeleted'")
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("update cloud_clips set created_at = now() - interval '2 days' where id = 'stale'")
            .execute(&db)
            .await
            .unwrap();
        let mut due_ids: Vec<String> = due(&db).await.unwrap().into_iter().map(|c| c.id).collect();
        due_ids.sort();
        assert_eq!(due_ids, ["olddeleted", "stale"]);

        // The plan ends: 90 days later, everything goes.
        sqlx::query("update accounts set plan_status = 'canceled', plan_ended_at = now() - interval '91 days'")
            .execute(&db)
            .await
            .unwrap();
        assert_eq!(due(&db).await.unwrap().len(), 4);
    }

    #[sqlx::test]
    async fn a_link_follows_the_newest_version(db: PgPool) {
        let a = with_plan(&db).await;
        let u = accounts::add_account_uploader(&db, a, b"u").await.unwrap();
        let none = Default::default();
        add(&db, &clip("v1", a, &none)).await.unwrap();
        add(&db, &clip("v2", a, &none)).await.unwrap();
        add_link(
            &db,
            &NewLink {
                id: "aaaaaaaaaa",
                uploader_id: u,
                cloud_clip_id: "v1",
                title: "Ace",
                game: None,
                video_key: "cloud/x/web",
                size: 100,
                duration_ms: 30_000,
                width: 1920,
                height: 1080,
                fps: Some(60.0),
            },
        )
        .await
        .unwrap();
        assert_eq!(link_of(&db, "v1").await.unwrap().as_deref(), Some("aaaaaaaaaa"));
        let v2 = get(&db, "v2").await.unwrap().unwrap();
        move_link(&db, "v1", &v2).await.unwrap();
        assert_eq!(link_of(&db, "v1").await.unwrap(), None);
        assert_eq!(link_of(&db, "v2").await.unwrap().as_deref(), Some("aaaaaaaaaa"));
        // Deleting the clip for good takes its link with it.
        remove(&db, "v2").await.unwrap();
        assert!(crate::db::clip(&db, "aaaaaaaaaa").await.unwrap().is_none());
    }
}
