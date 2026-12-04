//! Cloud clips: the queries (see `cloud.rs`, and `0005_cloud.sql` for the
//! table).

use sqlx::types::Json;
use sqlx::{PgConnection, PgExecutor, PgPool};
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
    /// Its lighter version (see `0014_cloud_versions.sql`), and that
    /// version's picture (`None` for clips sent up before it was told).
    pub web_key: Option<String>,
    pub web_size: Option<i64>,
    pub web_width: Option<i32>,
    pub web_height: Option<i32>,
    pub thumb_key: Option<String>,
    pub thumb_size: Option<i64>,
    pub assets_key: Option<String>,
    pub assets_size: Option<i64>,
    /// An edited clip's original recording (the rest of its edit folder is
    /// `assets`). A new version of the clip shares it with the old one.
    pub original_key: Option<String>,
    pub original_size: Option<i64>,
    pub uploads: Json<std::collections::HashMap<String, String>>,
    pub duration_ms: i32,
    pub width: i32,
    pub height: i32,
    pub fps: Option<f32>,
    /// Its video's codec as the app found it (`h264`, `av1`; `None` for
    /// clips sent up before it was told, or one the app didn't name).
    pub codec: Option<String>,
    pub recorded_at: OffsetDateTime,
    pub deleted_at: Option<OffsetDateTime>,
    /// In Recently deleted from everywhere (the computers that have it put
    /// theirs in the Bin), not only from the cloud (they keep theirs).
    pub deleted_everywhere: bool,
    /// Its details' version, raised with each save (see [`set_meta`]).
    pub meta_version: i64,
    pub replaces: Option<String>,
    /// It has a waveform (not loaded with it: see [`wave_of`]).
    pub has_wave: bool,
}

impl CloudClip {
    pub fn is_ready(&self) -> bool {
        self.state == "ready"
    }

    /// The bytes it counts against its account's storage: the clip and its
    /// edit folder, with its original. The lighter version and picture are
    /// ours to keep.
    pub fn counted(&self) -> i64 {
        self.video_size + self.assets_size.unwrap_or(0) + self.original_size.unwrap_or(0)
    }

    /// Whether its share link plays its lighter version rather than the
    /// clip itself: where chats can't play the clip (bigger than they take,
    /// or not H.264). A clip sent up before the app named codecs has a
    /// lighter version only where it needed one, so that's always it.
    pub fn link_plays_web(&self) -> bool {
        self.web_key.is_some() && (self.codec.as_deref() != Some("h264") || self.video_size > CHAT_BYTES)
    }

    /// What its share link plays: the file, its size and its picture.
    pub fn link_file(&self) -> (&str, i64, i32, i32) {
        match (&self.web_key, self.web_size) {
            (Some(key), Some(size)) if self.link_plays_web() => {
                let picture = self.web_width.zip(self.web_height).unwrap_or((self.width, self.height));
                (key, size, picture.0, picture.1)
            }
            _ => (&self.video_key, self.video_size, self.width, self.height),
        }
    }
}

/// The most a video can be and still play right in a chat: Discord's line,
/// reported at 100 MB and not documented (the app's `LINK_MAX_MB`).
pub const CHAT_BYTES: i64 = 100 << 20;

macro_rules! cloud_clips {
    ($rest:literal) => {
        concat!(
            "select id, account_id, state, wrapped_key, meta, video_key, video_size, web_key, web_size, web_width, ",
            "web_height, thumb_key, thumb_size, assets_key, assets_size, original_key, original_size, uploads, ",
            "duration_ms, width, height, fps, codec, recorded_at, ",
            "deleted_at, deleted_everywhere, meta_version, replaces, (wave is not null) as has_wave from cloud_clips ",
            $rest
        )
    };
}

/// Keep a clip's waveform (sealed).
pub async fn set_wave(db: &PgPool, id: &str, sealed: &[u8]) -> sqlx::Result<()> {
    sqlx::query("update cloud_clips set wave = $2 where id = $1").bind(id).bind(sealed).execute(db).await.map(drop)
}

/// A clip's waveform (sealed), if it has one.
pub async fn wave_of(db: &PgPool, id: &str) -> sqlx::Result<Option<Vec<u8>>> {
    sqlx::query_scalar::<_, Option<Vec<u8>>>("select wave from cloud_clips where id = $1")
        .bind(id)
        .fetch_optional(db)
        .await
        .map(Option::flatten)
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
    pub web_width: Option<i32>,
    pub web_height: Option<i32>,
    pub thumb_key: Option<&'a str>,
    pub thumb_size: Option<i64>,
    pub assets_key: Option<&'a str>,
    pub assets_size: Option<i64>,
    pub original_key: Option<&'a str>,
    pub original_size: Option<i64>,
    pub uploads: &'a std::collections::HashMap<String, String>,
    pub duration_ms: i32,
    pub width: i32,
    pub height: i32,
    pub fps: Option<f32>,
    pub codec: Option<&'a str>,
    pub recorded_at: OffsetDateTime,
    pub replaces: Option<&'a str>,
    /// The signed-in app sending it.
    pub session_id: Option<i64>,
}

pub async fn add(db: &PgPool, c: &NewCloudClip<'_>) -> sqlx::Result<()> {
    sqlx::query(
        "insert into cloud_clips (id, account_id, wrapped_key, meta, video_key, video_size, web_key, web_size, \
         thumb_key, thumb_size, assets_key, assets_size, original_key, original_size, uploads, duration_ms, width, \
         height, fps, recorded_at, replaces, web_width, web_height, codec, session_id) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21, $22, \
         $23, $24, $25)",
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
    .bind(c.original_key)
    .bind(c.original_size)
    .bind(Json(c.uploads))
    .bind(c.duration_ms)
    .bind(c.width)
    .bind(c.height)
    .bind(c.fps)
    .bind(c.recorded_at)
    .bind(c.replaces)
    .bind(c.web_width)
    .bind(c.web_height)
    .bind(c.codec)
    .bind(c.session_id)
    .execute(db)
    .await
    .map(drop)
}

pub async fn get<'e>(db: impl PgExecutor<'e>, id: &str) -> sqlx::Result<Option<CloudClip>> {
    sqlx::query_as(cloud_clips!("where id = $1")).bind(id).fetch_optional(db).await
}

/// An account's clips, ready or not, Recently deleted too; newest recorded
/// first.
pub async fn of_account(db: &PgPool, account_id: i64) -> sqlx::Result<Vec<CloudClip>> {
    sqlx::query_as(cloud_clips!("where account_id = $1 order by recorded_at desc")).bind(account_id).fetch_all(db).await
}

/// An account's clips that are all up, Recently deleted too; newest
/// recorded first. What the list shows: not one on its way up, nor one
/// whose upload stopped (which goes for good a day on, see [`due`]).
pub async fn uploaded_of_account(db: &PgPool, account_id: i64) -> sqlx::Result<Vec<CloudClip>> {
    sqlx::query_as(cloud_clips!("where account_id = $1 and state = 'ready' order by recorded_at desc"))
        .bind(account_id)
        .fetch_all(db)
        .await
}

/// Bytes an account has in its storage: every clip not in Recently deleted,
/// uploaded or on its way, but not an upload its app gave up (see
/// [`give_up_uploads_of`]). An original two versions share counts once.
pub async fn used<'e>(db: impl PgExecutor<'e>, account_id: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "select ((select coalesce(sum(video_size + coalesce(assets_size, 0)), 0) from cloud_clips \
             where account_id = $1 and deleted_at is null and given_up_at is null) \
         + (select coalesce(sum(original_size), 0) from (select distinct on (original_key) original_size \
             from cloud_clips where account_id = $1 and deleted_at is null and given_up_at is null \
             and original_key is not null) o))::bigint",
    )
    .bind(account_id)
    .fetch_one(db)
    .await
}

/// Give up the uploads app `session` started that are still on their way:
/// it sends one clip at a time and never picks an upload up again, so when
/// it starts another, those have stopped for good (it was closed, went
/// offline, paused for a game). They stop counting against the storage now.
/// Their files go a day after they started, as those of every upload that
/// never finished do (see [`due`]), and they're never listed. How many
/// there were.
pub async fn give_up_uploads_of(db: &PgPool, session_id: i64) -> sqlx::Result<u64> {
    sqlx::query(
        "update cloud_clips set given_up_at = now(), session_id = null where session_id = $1 and state = 'uploading'",
    )
    .bind(session_id)
    .execute(db)
    .await
    .map(|r| r.rows_affected())
}

/// Clip `id`, on its way up, held until `tx` ends (so it isn't given up
/// meanwhile): whether its app gave it up already. `None` when it isn't on
/// its way up (it's all up already, or gone).
pub async fn hold_upload(tx: &mut PgConnection, id: &str) -> sqlx::Result<Option<bool>> {
    sqlx::query_scalar(
        "select given_up_at is not null from cloud_clips where id = $1 and state = 'uploading' for update",
    )
    .bind(id)
    .fetch_optional(tx)
    .await
}

/// All up: it counts, given up or not. Which app sent it isn't kept past
/// here.
pub async fn mark_ready<'e>(db: impl PgExecutor<'e>, id: &str) -> sqlx::Result<()> {
    sqlx::query(
        "update cloud_clips set state = 'ready', ready_at = now(), uploads = '{}', session_id = null, \
         given_up_at = null where id = $1",
    )
    .bind(id)
    .execute(db)
    .await
    .map(drop)
}

/// New details (sealed) for clip `id`, if they were made from version
/// `from` of its details (any, without one): their version, or none when
/// they've been saved since (from another computer, or the web).
pub async fn set_meta(db: &PgPool, id: &str, meta: &[u8], from: Option<i64>) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "update cloud_clips set meta = $2, meta_version = meta_version + 1 \
         where id = $1 and ($3::bigint is null or meta_version = $3) returning meta_version",
    )
    .bind(id)
    .bind(meta)
    .bind(from)
    .fetch_optional(db)
    .await
}

/// Into Recently deleted (`true`), or back out of it.
/// Into Recently deleted (`everywhere`, or only from the cloud), or back out.
pub async fn set_deleted(db: &PgPool, id: &str, deleted: bool, everywhere: bool) -> sqlx::Result<()> {
    sqlx::query(
        "update cloud_clips set deleted_at = case when $2 then now() end, deleted_everywhere = $3 where id = $1",
    )
    .bind(id)
    .bind(deleted)
    .bind(everywhere || !deleted)
    .execute(db)
    .await
    .map(drop)
}

/// What computer `session` has now (those of `ids` that are the account's
/// clips), in place of what it said before.
pub async fn set_held(db: &PgPool, account_id: i64, session: i64, ids: &[String]) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    // Only what changed: each change is word to the account's other
    // computers and the web (see `changes.rs`).
    sqlx::query("delete from cloud_held where session_id = $1 and not (clip_id = any($2))")
        .bind(session)
        .bind(ids)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "insert into cloud_held (session_id, clip_id) select $1, id from cloud_clips \
         where account_id = $2 and id = any($3) on conflict do nothing",
    )
    .bind(session)
    .bind(account_id)
    .bind(ids)
    .execute(&mut *tx)
    .await?;
    sqlx::query("update sessions set held_at = now() where id = $1").bind(session).execute(&mut *tx).await?;
    tx.commit().await
}

/// The account's clips its computers have, as (clip, computer's name): each
/// computer that said so within `days`, but `except` (the one asking).
pub async fn holders(
    db: &PgPool,
    account_id: i64,
    except: Option<i64>,
    days: i32,
) -> sqlx::Result<Vec<(String, String)>> {
    sqlx::query_as(
        "select h.clip_id, s.device from cloud_held h join sessions s on s.id = h.session_id \
         where s.account_id = $1 and s.kind = 'app' and s.held_at > now() - make_interval(days => $3) \
         and ($2::bigint is null or s.id <> $2) order by s.device",
    )
    .bind(account_id)
    .bind(except)
    .bind(days)
    .fetch_all(db)
    .await
}

/// Whether one of the account's computers said, within `days`, that it has
/// clip `id`.
pub async fn is_held(db: &PgPool, account_id: i64, id: &str, days: i32) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "select exists (select 1 from cloud_held h join sessions s on s.id = h.session_id \
         where h.clip_id = $2 and s.account_id = $1 and s.kind = 'app' \
         and s.held_at > now() - make_interval(days => $3))",
    )
    .bind(account_id)
    .bind(id)
    .bind(days)
    .fetch_one(db)
    .await
}

/// Whether another clip has the file `key` too (an original two versions
/// share): it stays when this one goes.
pub async fn shared_elsewhere(db: &PgPool, key: &str, not: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar("select exists (select 1 from cloud_clips where original_key = $1 and id <> $2)")
        .bind(key)
        .bind(not)
        .fetch_one(db)
        .await
}

/// `old` was replaced by `new` (a new version): whatever pointed at `old`
/// points at `new` now.
pub async fn add_replaced(db: &PgPool, old: &str, new: &str, account_id: i64) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query("update cloud_replaced set new_id = $2 where new_id = $1")
        .bind(old)
        .bind(new)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "insert into cloud_replaced (old_id, new_id, account_id) values ($1, $2, $3) \
         on conflict (old_id) do update set new_id = excluded.new_id",
    )
    .bind(old)
    .bind(new)
    .bind(account_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

/// An account's replaced versions, and what each became: `(old, new)`.
pub async fn replaced_of_account(db: &PgPool, account_id: i64) -> sqlx::Result<Vec<(String, String)>> {
    sqlx::query_as("select old_id, new_id from cloud_replaced where account_id = $1")
        .bind(account_id)
        .fetch_all(db)
        .await
}

pub async fn remove(db: &PgPool, id: &str) -> sqlx::Result<()> {
    sqlx::query("delete from cloud_clips where id = $1").bind(id).execute(db).await.map(drop)
}

/// Clips due to go for good: out of Recently deleted's 30 days, uploads
/// that never finished in a day (given up or not), and those of accounts
/// whose plan ended over 90 days ago (or that have none at all now, for as
/// long).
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
    let (key, size, width, height) = to.link_file();
    sqlx::query(
        "update clips set cloud_clip_id = $2, video_key = $3, size = $4, duration_ms = $5, width = $6, height = $7, \
         fps = $8, version = version + 1 where cloud_clip_id = $1",
    )
    .bind(from)
    .bind(&to.id)
    .bind(key)
    .bind(size)
    .bind(to.duration_ms)
    .bind(width)
    .bind(height)
    .bind(to.fps)
    .execute(db)
    .await
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::accounts;

    /// A ready clip of `video_size` bytes in `codec`, with a lighter version.
    fn stored(video_size: i64, codec: Option<&str>) -> CloudClip {
        CloudClip {
            id: "c".into(),
            account_id: 1,
            state: "ready".into(),
            wrapped_key: Vec::new(),
            meta: Vec::new(),
            video_key: "cloud/c/video".into(),
            video_size,
            web_key: Some("cloud/c/web".into()),
            web_size: Some(30 << 20),
            web_width: Some(1280),
            web_height: Some(720),
            thumb_key: None,
            thumb_size: None,
            assets_key: None,
            assets_size: None,
            original_key: None,
            original_size: None,
            uploads: Json(std::collections::HashMap::new()),
            duration_ms: 60_000,
            width: 2560,
            height: 1440,
            fps: Some(60.0),
            codec: codec.map(str::to_owned),
            recorded_at: OffsetDateTime::now_utc(),
            deleted_at: None,
            deleted_everywhere: false,
            meta_version: 0,
            replaces: None,
            has_wave: false,
        }
    }

    /// A share link plays the clip itself where chats can (H.264, under
    /// 100 MB), else its lighter version; a clip sent up before codecs were
    /// named made one only where it needed it.
    #[test]
    fn links_play_the_clip_itself_where_chats_can() {
        let small = stored(40 << 20, Some("h264"));
        assert!(!small.link_plays_web());
        assert_eq!(small.link_file(), ("cloud/c/video", 40 << 20, 2560, 1440));
        let big = stored(300 << 20, Some("h264"));
        assert_eq!(big.link_file(), ("cloud/c/web", 30 << 20, 1280, 720));
        assert!(stored(40 << 20, Some("av1")).link_plays_web());
        assert!(stored(40 << 20, None).link_plays_web());
        let none = CloudClip { web_key: None, web_size: None, ..stored(300 << 20, Some("h264")) };
        assert_eq!(none.link_file().0, "cloud/c/video");
        // Its picture not said: the clip's (the same shape).
        let unsaid = CloudClip { web_width: None, web_height: None, ..stored(300 << 20, None) };
        assert_eq!(unsaid.link_file(), ("cloud/c/web", 30 << 20, 2560, 1440));
    }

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
            web_width: Some(1280),
            web_height: Some(720),
            thumb_key: None,
            thumb_size: None,
            assets_key: Some("cloud/x/assets"),
            assets_size: Some(500),
            original_key: None,
            original_size: None,
            uploads,
            duration_ms: 30_000,
            width: 1920,
            height: 1080,
            fps: Some(60.0),
            codec: Some("h264"),
            recorded_at: OffsetDateTime::now_utc(),
            replaces: None,
            session_id: None,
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
            next: None,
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
        set_deleted(&db, "c2", true, true).await.unwrap();
        assert_eq!(used(&db, a).await.unwrap(), 1500);
        assert!(get(&db, "c2").await.unwrap().unwrap().deleted_at.is_some());
        set_deleted(&db, "c2", false, true).await.unwrap();
        assert_eq!(used(&db, a).await.unwrap(), 3000);
        assert_eq!(of_account(&db, a).await.unwrap().len(), 2);
    }

    #[sqlx::test]
    async fn which_computers_have_a_clip(db: PgPool) {
        let a = with_plan(&db).await;
        let none = Default::default();
        add(&db, &clip("c1", a, &none)).await.unwrap();
        add(&db, &clip("c2", a, &none)).await.unwrap();
        let mac = accounts::add_session(&db, a, b"t1", "app", "Ana's Mac", None).await.unwrap();
        let pc = accounts::add_session(&db, a, b"t2", "app", "Ana's PC", None).await.unwrap();
        let web = accounts::add_session(&db, a, b"t3", "web", "Firefox on Windows", None).await.unwrap();
        // Only the account's clips; a browser has none to speak of.
        set_held(&db, a, mac, &["c1".into(), "not-ours".into()]).await.unwrap();
        set_held(&db, a, pc, &["c1".into(), "c2".into()]).await.unwrap();
        set_held(&db, a, web, &["c2".into()]).await.unwrap();
        let pairs = |v: Vec<(String, String)>| {
            let mut v: Vec<String> = v.into_iter().map(|(c, d)| format!("{c} {d}")).collect();
            v.sort();
            v
        };
        assert_eq!(pairs(holders(&db, a, None, 30).await.unwrap()), ["c1 Ana's Mac", "c1 Ana's PC", "c2 Ana's PC"]);
        // Asked by the Mac: the others.
        assert_eq!(pairs(holders(&db, a, Some(mac), 30).await.unwrap()), ["c1 Ana's PC", "c2 Ana's PC"]);
        // Said again: in place of what it said before.
        set_held(&db, a, pc, &["c2".into()]).await.unwrap();
        assert_eq!(pairs(holders(&db, a, Some(mac), 30).await.unwrap()), ["c2 Ana's PC"]);
        assert!(is_held(&db, a, "c1", 30).await.unwrap());
        // Not heard from for a while: it doesn't count.
        sqlx::query("update sessions set held_at = now() - interval '31 days' where id = $1")
            .bind(mac)
            .execute(&db)
            .await
            .unwrap();
        assert!(!is_held(&db, a, "c1", 30).await.unwrap());
        // Deleted from the cloud only, then back: as any clip again.
        set_deleted(&db, "c2", true, false).await.unwrap();
        assert!(!get(&db, "c2").await.unwrap().unwrap().deleted_everywhere);
        set_deleted(&db, "c2", false, false).await.unwrap();
        assert!(get(&db, "c2").await.unwrap().unwrap().deleted_everywhere);
        // Gone for good: no computer has it any more.
        remove(&db, "c2").await.unwrap();
        assert!(!is_held(&db, a, "c2", 30).await.unwrap());
    }

    #[sqlx::test]
    async fn what_moves_the_change_count(db: PgPool) {
        let a = with_plan(&db).await;
        let none = Default::default();
        let count = || accounts::cloud_version(&db, a);
        let v0 = count().await.unwrap();
        add(&db, &clip("c1", a, &none)).await.unwrap();
        let v1 = count().await.unwrap();
        assert!(v1 > v0, "a clip on its way up");
        mark_ready(&db, "c1").await.unwrap();
        let v2 = count().await.unwrap();
        assert!(v2 > v1, "and up");
        set_meta(&db, "c1", b"renamed", None).await.unwrap();
        let v3 = count().await.unwrap();
        assert!(v3 > v2, "its details");
        set_wave(&db, "c1", b"wave").await.unwrap();
        assert_eq!(count().await.unwrap(), v3, "not its waveform: nobody sees that change");
        set_deleted(&db, "c1", true, false).await.unwrap();
        let v4 = count().await.unwrap();
        assert!(v4 > v3, "into Recently deleted");
        // Computers' clips: only what changed counts.
        let mac = accounts::add_session(&db, a, b"t1", "app", "Ana's Mac", None).await.unwrap();
        set_held(&db, a, mac, &["c1".into()]).await.unwrap();
        let v5 = count().await.unwrap();
        assert!(v5 > v4, "a computer has it now");
        set_held(&db, a, mac, &["c1".into()]).await.unwrap();
        assert_eq!(count().await.unwrap(), v5, "said again, the same: nothing changed");
        remove(&db, "c1").await.unwrap();
        assert!(count().await.unwrap() > v5, "gone for good");
        // An account deleted with all its clips, collections and computers.
        add(&db, &clip("c2", a, &none)).await.unwrap();
        set_held(&db, a, mac, &["c2".into()]).await.unwrap();
        crate::db::collections::put(&db, a, "col", b"name").await.unwrap();
        sqlx::query("delete from accounts where id = $1")
            .bind(a)
            .execute(&db)
            .await
            .expect("deleting an account still works");
    }

    #[sqlx::test]
    async fn details_saved_from_an_old_version_are_refused(db: PgPool) {
        let a = with_plan(&db).await;
        let none = Default::default();
        add(&db, &clip("c1", a, &none)).await.unwrap();
        let v0 = get(&db, "c1").await.unwrap().unwrap().meta_version;
        // Two computers both start from v0: the first saves, the second is
        // told it moved on (and merges, and saves from the new one).
        let v1 = set_meta(&db, "c1", b"renamed here", Some(v0)).await.unwrap().expect("the first saves");
        assert!(v1 > v0);
        assert_eq!(set_meta(&db, "c1", b"marker there", Some(v0)).await.unwrap(), None, "the second is refused");
        assert!(set_meta(&db, "c1", b"both", Some(v1)).await.unwrap().is_some(), "and saves from the new one");
        assert_eq!(get(&db, "c1").await.unwrap().unwrap().meta, b"both");
        // Without a version: as before.
        assert!(set_meta(&db, "c1", b"any", None).await.unwrap().is_some());
        // A plan change is a change too.
        let before = accounts::cloud_version(&db, a).await.unwrap();
        sqlx::query("update accounts set plan = 'pro' where id = $1").bind(a).execute(&db).await.unwrap();
        assert!(accounts::cloud_version(&db, a).await.unwrap() > before, "a plan change moves the count");
        let after = accounts::cloud_version(&db, a).await.unwrap();
        sqlx::query("update accounts set plan = 'pro' where id = $1").bind(a).execute(&db).await.unwrap();
        assert_eq!(accounts::cloud_version(&db, a).await.unwrap(), after, "the same plan again: nothing changed");
    }

    #[sqlx::test]
    async fn versions_share_their_original(db: PgPool) {
        let a = with_plan(&db).await;
        let none = Default::default();
        let with_original = |id| NewCloudClip {
            original_key: Some("cloud/x/v1/original"),
            original_size: Some(10_000),
            ..clip(id, a, &none)
        };
        add(&db, &with_original("v1")).await.unwrap();
        assert_eq!(used(&db, a).await.unwrap(), 11_500);
        // A new version on its way: its original is the same one, counted once.
        add(&db, &NewCloudClip { replaces: Some("v1"), ..with_original("v2") }).await.unwrap();
        assert_eq!(used(&db, a).await.unwrap(), 13_000);
        assert!(shared_elsewhere(&db, "cloud/x/v1/original", "v1").await.unwrap());
        add_replaced(&db, "v1", "v2", a).await.unwrap();
        remove(&db, "v1").await.unwrap();
        assert!(!shared_elsewhere(&db, "cloud/x/v1/original", "v2").await.unwrap());
        // Edited again: what v1 became is v3 now.
        add(&db, &with_original("v3")).await.unwrap();
        add_replaced(&db, "v2", "v3", a).await.unwrap();
        remove(&db, "v2").await.unwrap();
        let mut r = replaced_of_account(&db, a).await.unwrap();
        r.sort();
        assert_eq!(r, [("v1".to_owned(), "v3".to_owned()), ("v2".to_owned(), "v3".to_owned())]);
        // Gone for good: nothing points at it.
        remove(&db, "v3").await.unwrap();
        assert!(replaced_of_account(&db, a).await.unwrap().is_empty());
    }

    #[sqlx::test]
    async fn the_list_has_clips_once_they_are_up(db: PgPool) {
        let a = with_plan(&db).await;
        let none = Default::default();
        add(&db, &clip("up", a, &none)).await.unwrap();
        add(&db, &clip("going", a, &none)).await.unwrap();
        mark_ready(&db, "up").await.unwrap();
        let ids = |clips: Vec<CloudClip>| clips.into_iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids(uploaded_of_account(&db, a).await.unwrap()), ["up"], "not one on its way up");
        // Deleting the account still finds both, to delete their files.
        assert_eq!(of_account(&db, a).await.unwrap().len(), 2);
        mark_ready(&db, "going").await.unwrap();
        assert_eq!(uploaded_of_account(&db, a).await.unwrap().len(), 2);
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
        set_deleted(&db, "deleted", true, true).await.unwrap();
        set_deleted(&db, "olddeleted", true, true).await.unwrap();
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
