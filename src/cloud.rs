//! Cloud storage, for accounts with a plan: the app uploads clips (each
//! encrypted with a key of its own, see `crypt.rs`) to free up room on the
//! computer, and they come back from here to any computer it signs in on.
//!
//! What the app calls (its token, as `account_api.rs`):
//!
//! - `GET /v1/cloud`: room used and left, and whether it can upload now.
//! - `GET /v1/cloud/clips`: every clip that's all up (not one on its way),
//!   Recently deleted too.
//! - `POST /v1/cloud/clips`: start uploading one (its key, its details, the
//!   sizes of its files): links to upload them, straight to the bucket.
//!   `replaces` names the clip it's a new version of (an edit). The uploads
//!   this app started before and didn't finish are given up: they stop
//!   counting against the storage (see `room_to_start`).
//! - `POST /v1/cloud/clips/{id}/complete`: they're uploaded. One given up
//!   meanwhile is kept only if there's room for it now.
//! - `GET /v1/cloud/clips/{id}/download`: its key, its details, and links to
//!   download its files (the app decrypts them).
//! - `GET /v1/cloud/clips/{id}/thumb`: its picture, decrypted.
//! - `PATCH /v1/cloud/clips/{id}`: new details (renamed, moved).
//! - `DELETE /v1/cloud/clips/{id}`: into Recently deleted, deleted
//!   everywhere (the computers that have it put theirs in the Bin), or
//!   `?from=cloud` only from the cloud, to free its room (they keep theirs:
//!   only for a clip one of them has); `?now=1`: gone for good.
//!   `POST /v1/cloud/clips/{id}/restore` takes it back out.
//! - `PUT /v1/cloud/held`: the clips this computer has, as they are in the
//!   cloud (`{"clips": [ids]}`, all of them each time): the list says which
//!   of the account's other computers have each clip.
//! - `POST /v1/cloud/clips/{id}/link`: a share link for it, at once: it plays
//!   the clip itself where chats play it (H.264, under 100 MB), else its
//!   lighter version, both already uploaded and decrypted as they go out;
//!   its page offers both (see `pages.rs`).
//!
//! Recently deleted keeps clips 30 days. When a plan ends, its clips stay 90
//! days, to download or keep with a new plan; nothing new uploads meanwhile.
//!
//! The web app (`web.rs`) does the same for its signed-in browser, through
//! the functions here that take the account (`storage_of`, `list_of`,
//! `picture`, `rename_meta`, `remove`, `bring_back`, `share`), and plays and
//! downloads clips for their owner (`stream`, `download_file`).

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use futures_util::StreamExt;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::account_api::Signed;
use crate::api::ApiError;
use crate::db::accounts::Account;
use crate::db::cloud::{self as db, CloudClip, NewCloudClip};
use crate::storage::{self, UPLOAD_LINK_LIFE};
use crate::{App, billing, crypt, ids};

const ENCRYPTED: &str = "application/octet-stream";
/// Most a clip's details (as JSON) may be.
const MAX_META: usize = 64 * 1024;
const MAX_THUMB: i64 = 5 * 1024 * 1024;
/// A waveform: its format byte and at most 4096 points of three bytes.
const MAX_WAVE: usize = 1 + 3 * 4096;
/// How long a play link works (the app asks for a new one each time it
/// opens a clip).
const PLAY_LINK_LIFE: i64 = 12 * 60 * 60;
const MAX_DURATION_MS: i32 = 24 * 60 * 60 * 1000;

/// Whether `c` is a codec's name as the app gives one (ffprobe's: `h264`,
/// `av1`, `hevc`): a few lowercase letters and digits.
fn is_codec_name(c: &str) -> bool {
    (1..=16).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn master(app: &App) -> Result<&[u8; 32], ApiError> {
    app.config.master_key.as_ref().ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "Cloud storage isn't here yet."))
}

fn not_found() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "That clip isn't in your cloud storage.")
}

/// The account's clip `id`; anyone else's is as good as not there.
pub async fn own(app: &App, account: &Account, id: &str) -> Result<CloudClip, ApiError> {
    db::get(&app.db, id).await?.filter(|c| c.account_id == account.id).ok_or_else(not_found)
}

fn key_of(app: &App, clip: &CloudClip) -> Result<[u8; 32], ApiError> {
    crypt::unwrap(master(app)?, &clip.wrapped_key)
        .ok_or_else(|| ApiError::internal("cloud", format!("{}'s key doesn't unwrap", clip.id)))
}

fn rfc3339(t: Option<OffsetDateTime>) -> Option<String> {
    t.and_then(|t| t.format(&Rfc3339).ok())
}

/// How much room the account has, and whether it can upload now (a plan
/// it has now: not one that's ended).
struct Room {
    used: i64,
    quota: i64,
    writable: bool,
    /// After a plan ends: when its clips go.
    kept_until: Option<OffsetDateTime>,
}

async fn room<'e>(conn: impl sqlx::PgExecutor<'e>, account: &Account) -> Result<Room, ApiError> {
    let used = db::used(conn, account.id).await?;
    let plan = account.plan().and_then(billing::plan);
    let kept_until = match (plan, account.plan_ended_at) {
        (None, Some(ended)) => Some(ended + time::Duration::days(i64::from(db::KEPT_AFTER_PLAN_DAYS))),
        _ => None,
    };
    Ok(Room { used, quota: plan.map_or(0, |p| p.storage), writable: plan.is_some(), kept_until })
}

impl Room {
    /// Why `adds` more bytes can't go up now, with `freed` going (the version
    /// they replace): there's no plan, or no room for them.
    fn refuses(&self, freed: i64, adds: i64) -> Option<ApiError> {
        if !self.writable {
            Some(needs_plan())
        } else if self.used - freed + adds > self.quota {
            Some(ApiError::new(
                StatusCode::CONFLICT,
                "Your cloud storage is full. Free some up, or take a bigger plan.",
            ))
        } else {
            None
        }
    }
}

fn needs_plan() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "Cloud storage needs a plan.")
}

/// The room for an upload app `session` is starting, once those it started
/// before and didn't finish are given up. It sends one clip at a time and
/// never picks an upload up again, so those have stopped for good (it was
/// closed, went offline, paused for a game). The server can't see that
/// otherwise: their files go straight to the bucket. Given up, they stop
/// counting now, so trying a clip again near the limit isn't refused because
/// the try before still takes the room.
async fn room_to_start(pool: &sqlx::PgPool, account: &Account, session: i64) -> Result<Room, ApiError> {
    db::give_up_uploads_of(pool, session).await?;
    room(pool, account).await
}

#[derive(Serialize)]
pub struct Storage {
    used: i64,
    quota: i64,
    writable: bool,
    kept_until: Option<String>,
    /// The account's change count (see `changes.rs`) as this was asked:
    /// the list asked for after it has every change up to it, so the app
    /// knows which changes it has heard of a look has had already.
    version: i64,
}

pub async fn storage(State(app): State<Arc<App>>, signed: Signed) -> Result<Json<Storage>, ApiError> {
    storage_of(&app, &signed.account).await.map(Json)
}

pub async fn storage_of(app: &App, account: &Account) -> Result<Storage, ApiError> {
    master(app)?;
    let version = crate::db::accounts::cloud_version(&app.db, account.id).await?;
    let r = room(&app.db, account).await?;
    Ok(Storage { used: r.used, quota: r.quota, writable: r.writable, kept_until: rfc3339(r.kept_until), version })
}

/// A clip's details, as the app sends them (JSON of its own) and as they're
/// kept (sealed). The server reads only `title` and `game`, for the list and
/// a share link's page.
#[derive(Deserialize)]
struct Named {
    #[serde(default)]
    title: String,
    #[serde(default)]
    game: Option<String>,
}

fn names(meta: &serde_json::Value) -> Named {
    serde_json::from_value(meta.clone()).unwrap_or(Named { title: String::new(), game: None })
}

fn open_meta(key: &[u8; 32], clip: &CloudClip) -> serde_json::Value {
    crypt::open(key, &clip.meta).and_then(|m| serde_json::from_slice(&m).ok()).unwrap_or(serde_json::Value::Null)
}

#[derive(Serialize)]
pub struct Listed {
    id: String,
    /// `ready`: a clip on its way up isn't listed (see `list_of`). Kept, as
    /// apps read it.
    state: String,
    title: String,
    game: Option<String>,
    recorded_at: Option<String>,
    duration_ms: i32,
    width: i32,
    height: i32,
    fps: Option<f32>,
    /// Its video's codec (`h264`, `av1`): the web player plays the clip
    /// itself only where the browser can. `None`: not known.
    codec: Option<String>,
    /// Bytes it counts against the storage.
    size: i64,
    /// The clip itself, in bytes (its bitrate, with its length).
    video_size: i64,
    /// Of those, its original recording's (an edited clip's): kept to edit
    /// it again.
    original_size: i64,
    /// It has an edit folder (the recording it was cut from).
    has_original: bool,
    /// The clips it's a new version of (edits), which are gone: a computer
    /// that still knows one of them knows this one.
    replaced: Vec<String>,
    /// It has a lighter version (720p, for slower connections, chats and
    /// any browser): its size, and its picture when the app said it.
    has_web: bool,
    web_size: Option<i64>,
    web_width: Option<i32>,
    web_height: Option<i32>,
    has_thumb: bool,
    /// It has a waveform (`…/wave`).
    has_wave: bool,
    /// In Recently deleted since then.
    deleted_at: Option<String>,
    /// Deleted everywhere, not only from the cloud (computers that have it
    /// keep theirs then).
    deleted_everywhere: bool,
    /// The account's computers that have it, as it is here (by their names),
    /// that said so lately: not the one asking.
    held_on: Vec<String>,
    /// Its share link, if it has one, and how often it's been watched.
    link: Option<String>,
    link_views: Option<i64>,
    /// Its details, as the app sent them (its owner's to see): where it goes
    /// in the library, its collections and markers.
    meta: serde_json::Value,
    /// Their version: a change made from it is saved only if it's still the
    /// latest (see `rename_meta`).
    meta_version: i64,
}

pub async fn list(State(app): State<Arc<App>>, signed: Signed) -> Result<Json<Vec<Listed>>, ApiError> {
    list_of(&app, &signed.account, Some(signed.session.id)).await.map(Json)
}

/// The account's clips, the newest first, Recently deleted too; which of its
/// computers have each, but `asking` (the computer asking, if one is).
///
/// Only those that are all up: a clip shows once its upload has finished,
/// as a file does in any cloud drive. One on its way up isn't news to the
/// computer sending it, and the others can't tell whether it still is: the
/// files go straight to the bucket, so an upload that stopped (the app
/// closed, its connection gone) would look as if it were going on.
pub async fn list_of(app: &App, account: &Account, asking: Option<i64>) -> Result<Vec<Listed>, ApiError> {
    master(app)?;
    let clips = db::uploaded_of_account(&app.db, account.id).await?;
    let mut replaced: HashMap<String, Vec<String>> = HashMap::new();
    for (old, new) in db::replaced_of_account(&app.db, account.id).await? {
        replaced.entry(new).or_default().push(old);
    }
    let mut held: HashMap<String, Vec<String>> = HashMap::new();
    for (clip, device) in db::holders(&app.db, account.id, asking, HELD_DAYS).await? {
        held.entry(clip).or_default().push(device);
    }
    let mut out = Vec::with_capacity(clips.len());
    for c in &clips {
        out.push(
            listed(app, c, replaced.remove(&c.id).unwrap_or_default(), held.remove(&c.id).unwrap_or_default()).await?,
        );
    }
    Ok(out)
}

/// A computer that hasn't said which clips it has for this long doesn't
/// count as having them.
const HELD_DAYS: i32 = 30;
/// The most clips a computer says it has at once.
const MAX_HELD: usize = 100_000;

#[derive(Deserialize)]
pub struct Held {
    clips: Vec<String>,
}

/// The clips this computer has, as they are in the cloud.
pub async fn put_held(
    State(app): State<Arc<App>>,
    signed: Signed,
    Json(h): Json<Held>,
) -> Result<StatusCode, ApiError> {
    if signed.session.kind != "app" {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Only HasteClip on a computer has clips."));
    }
    if h.clips.len() > MAX_HELD {
        return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "That's more clips than an account has."));
    }
    db::set_held(&app.db, signed.account.id, signed.session.id, &h.clips).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct NewClip {
    /// The clip's key: 32 bytes, base64.
    key: String,
    /// Its details (JSON of the app's own): sealed with its key here.
    meta: serde_json::Value,
    recorded_at: String,
    duration_ms: i32,
    width: i32,
    height: i32,
    fps: Option<f32>,
    /// Its video's codec, as the app names it (`h264`, `av1`).
    codec: Option<String>,
    /// The plain sizes of its files: the clip, its lighter version, its
    /// picture, its edit folder (a zip, without the original), its original
    /// recording.
    video_size: i64,
    web_size: Option<i64>,
    /// The lighter version's picture.
    web_width: Option<i32>,
    web_height: Option<i32>,
    thumb_size: Option<i64>,
    assets_size: Option<i64>,
    original_size: Option<i64>,
    /// The clip this is a new version of.
    replaces: Option<String>,
    /// The new version's original is the one `replaces` has: it's kept, not
    /// uploaded again (`key` is then that clip's key).
    #[serde(default)]
    keep_original: bool,
}

#[derive(Serialize)]
pub struct Parts {
    /// The encrypted file's size: what's uploaded.
    size: u64,
    /// Every part is this big, but the last (the rest).
    part_size: u64,
    parts: Vec<String>,
}

#[derive(Serialize)]
pub struct Put {
    size: u64,
    url: String,
}

#[derive(Serialize)]
pub struct Uploading {
    id: String,
    video: Parts,
    web: Option<Parts>,
    thumb: Option<Put>,
    assets: Option<Parts>,
    original: Option<Parts>,
    expires_in: u64,
}

pub async fn create(
    State(app): State<Arc<App>>,
    signed: Signed,
    Json(n): Json<NewClip>,
) -> Result<(StatusCode, Json<Uploading>), ApiError> {
    let master = *master(&app)?;
    let account = &signed.account;
    let bad = |m: &str| ApiError::new(StatusCode::BAD_REQUEST, m);
    let key: [u8; 32] = STANDARD
        .decode(&n.key)
        .ok()
        .and_then(|k| k.try_into().ok())
        .ok_or_else(|| bad("The clip's key isn't right."))?;
    let meta = serde_json::to_vec(&n.meta).map_err(|_| bad("The clip's details aren't right."))?;
    if meta.len() > MAX_META {
        return Err(bad("The clip's details are too long."));
    }
    let recorded_at =
        OffsetDateTime::parse(&n.recorded_at, &Rfc3339).map_err(|_| bad("When it was recorded isn't right."))?;
    let positive = |s: Option<i64>| s.is_none_or(|s| s > 0);
    if n.video_size < 1
        || !positive(n.web_size)
        || !positive(n.thumb_size)
        || !positive(n.assets_size)
        || !positive(n.original_size)
    {
        return Err(bad("A file of the clip is empty."));
    }
    if n.thumb_size.is_some_and(|t| t > MAX_THUMB) {
        return Err(bad("The clip's picture is too big."));
    }
    let side = |s: Option<i32>| s.is_none_or(|s| (1..=16_384).contains(&s));
    if !(1..=MAX_DURATION_MS).contains(&n.duration_ms)
        || !(1..=16_384).contains(&n.width)
        || !(1..=16_384).contains(&n.height)
        || !side(n.web_width)
        || !side(n.web_height)
    {
        return Err(bad("The clip's length or size isn't right."));
    }
    if n.codec.as_deref().is_some_and(|c| !is_codec_name(c)) {
        return Err(bad("The clip's codec isn't right."));
    }
    let r = room_to_start(&app.db, account, signed.session.id).await?;
    if !r.writable {
        return Err(needs_plan());
    }
    let replaced = match &n.replaces {
        Some(id) => Some(own(&app, account, id).await?),
        None => None,
    };
    // Its original kept from the version it replaces: that version's, with
    // its key (anything else couldn't decrypt it).
    let kept = match (&replaced, n.keep_original) {
        (_, false) => None,
        (Some(old), true) => match (&old.original_key, old.original_size) {
            (Some(k), Some(s)) if n.original_size.is_none() && key_of(&app, old)? == key => Some((k.clone(), s)),
            _ => {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "The original to keep isn't there. Upload it with the clip.",
                ));
            }
        },
        (None, true) => return Err(bad("There's no version to keep the original of.")),
    };
    let freed = replaced.as_ref().map_or(0, CloudClip::counted);
    let adds = n.video_size + n.assets_size.unwrap_or(0) + kept.as_ref().map_or(n.original_size.unwrap_or(0), |k| k.1);
    if let Some(refused) = r.refuses(freed, adds) {
        return Err(refused);
    }

    let id = ids::token().trim_start_matches("hct_")[..16].to_owned();
    let path = |name: &str| format!("cloud/{}/{id}/{name}", account.id);
    let mut uploads = HashMap::new();
    let mut multipart = async |name: &str, plain: i64| -> Result<(String, Parts), ApiError> {
        let key = path(name);
        let upload = app.storage.start_upload_as(&key, ENCRYPTED).await.map_err(|e| ApiError::internal("bucket", e))?;
        let size = crypt::encrypted_len(plain as u64);
        let parts = app.storage.part_links(&key, &upload, size).into_iter().map(String::from).collect();
        uploads.insert(name.to_owned(), upload);
        Ok((key, Parts { size, part_size: storage::part_sizes(size)[0], parts }))
    };
    let (video_key, video) = multipart("video", n.video_size).await?;
    let web = match n.web_size {
        Some(s) => Some(multipart("web", s).await?),
        None => None,
    };
    let assets = match n.assets_size {
        Some(s) => Some(multipart("assets", s).await?),
        None => None,
    };
    let original = match n.original_size {
        Some(s) => Some(multipart("original", s).await?),
        None => None,
    };
    let original_key = kept.as_ref().map(|k| k.0.as_str()).or(original.as_ref().map(|o| o.0.as_str()));
    // The lighter version's picture: both sides or neither, and only with
    // the version itself.
    let web_picture = n.web_size.and(n.web_width.zip(n.web_height));
    let original_size = kept.as_ref().map(|k| k.1).or(n.original_size);
    let thumb = n.thumb_size.map(|s| {
        let size = crypt::encrypted_len(s as u64);
        (path("thumb"), Put { size, url: app.storage.put_link(&path("thumb"), ENCRYPTED, size).into() })
    });
    db::add(
        &app.db,
        &NewCloudClip {
            id: &id,
            account_id: account.id,
            wrapped_key: &crypt::wrap(&master, &key),
            meta: &crypt::seal(&key, &meta),
            video_key: &video_key,
            video_size: n.video_size,
            web_key: web.as_ref().map(|w| w.0.as_str()),
            web_size: n.web_size,
            web_width: web_picture.map(|p| p.0),
            web_height: web_picture.map(|p| p.1),
            thumb_key: thumb.as_ref().map(|t| t.0.as_str()),
            thumb_size: n.thumb_size,
            assets_key: assets.as_ref().map(|a| a.0.as_str()),
            assets_size: n.assets_size,
            original_key,
            original_size,
            uploads: &uploads,
            duration_ms: n.duration_ms,
            width: n.width,
            height: n.height,
            fps: n.fps,
            codec: n.codec.as_deref(),
            recorded_at,
            replaces: replaced.as_ref().map(|c| c.id.as_str()),
            session_id: Some(signed.session.id),
        },
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(Uploading {
            id,
            video,
            web: web.map(|w| w.1),
            thumb: thumb.map(|t| t.1),
            assets: assets.map(|a| a.1),
            original: original.map(|o| o.1),
            expires_in: UPLOAD_LINK_LIFE.as_secs(),
        }),
    ))
}

#[derive(Deserialize)]
pub struct Done {
    /// Each multipart file's parts' ETags, in order, by file: `video`, `web`,
    /// `assets`, `original`.
    etags: HashMap<String, Vec<String>>,
}

pub async fn complete(
    State(app): State<Arc<App>>,
    signed: Signed,
    Path(id): Path<String>,
    Json(d): Json<Done>,
) -> Result<Json<Listed>, ApiError> {
    master(&app)?;
    let clip = own(&app, &signed.account, &id).await?;
    if !clip.is_ready() {
        let files = [
            ("video", Some((&clip.video_key, clip.video_size))),
            ("web", clip.web_key.as_ref().zip(clip.web_size)),
            ("assets", clip.assets_key.as_ref().zip(clip.assets_size)),
            ("original", clip.original_key.as_ref().zip(clip.original_size)),
        ];
        for (name, file) in files {
            let Some((key, plain)) = file else { continue };
            let Some(upload) = clip.uploads.get(name) else { continue };
            let etags = d.etags.get(name).map(Vec::as_slice).unwrap_or_default();
            let size = crypt::encrypted_len(plain as u64);
            if etags.len() != storage::part_sizes(size).len() {
                return Err(ApiError::new(
                    StatusCode::BAD_REQUEST,
                    format!("Not every part of the {name} was uploaded."),
                ));
            }
            app.storage
                .finish_upload(key, upload, etags)
                .await
                .map_err(|e| ApiError::new(StatusCode::CONFLICT, format!("The upload isn't complete ({e}).")))?;
        }
        // Every file all there, and the clip's one of ours.
        for (key, plain) in [
            Some((&clip.video_key, clip.video_size)),
            clip.web_key.as_ref().zip(clip.web_size),
            clip.thumb_key.as_ref().zip(clip.thumb_size),
            clip.assets_key.as_ref().zip(clip.assets_size),
            clip.original_key.as_ref().zip(clip.original_size),
        ]
        .into_iter()
        .flatten()
        {
            let stored = app.storage.size(key).await.map_err(|e| ApiError::internal("bucket", e))?;
            if stored != Some(crypt::encrypted_len(plain as u64)) {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "A file of the clip didn't arrive whole. Upload it again.",
                ));
            }
        }
        let head =
            app.storage.read(&clip.video_key, 0, crypt::HEADER).await.map_err(|e| ApiError::internal("bucket", e))?;
        if crypt::read_header(&head).is_none() {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "The clip didn't arrive encrypted. Upload it again.",
            ));
        }
        // Ready, unless it was given up meanwhile and there's no room for it
        // now: then none of it is kept.
        if let Some(refused) = make_ready(&app.db, &signed.account, &clip).await? {
            if let Err(e) = purge(&app, &clip).await {
                tracing::warn!(clip = clip.id, "couldn't delete an upload refused for room: {e}");
            }
            return Err(refused);
        }
        // A new version: its link moves over, and the old one goes (what
        // knew it finds this one).
        if let Some(old) = &clip.replaces
            && let Some(old) = db::get(&app.db, old).await?
            && old.account_id == clip.account_id
        {
            db::move_link(&app.db, &old.id, &clip).await?;
            db::add_replaced(&app.db, &old.id, &clip.id, clip.account_id).await?;
            purge(&app, &old).await.map_err(|e| ApiError::internal("replace", e))?;
        }
        tracing::info!(clip = clip.id, account = clip.account_id, size = clip.counted(), "uploaded to the cloud");
    }
    let clip = own(&app, &signed.account, &id).await?;
    let replaced = clip.replaces.iter().cloned().collect();
    // Just up: no other computer has said it has this version yet.
    Ok(Json(listed(&app, &clip, replaced, Vec::new()).await?))
}

/// Clip `clip`, all uploaded, made ready: unless its app gave it up (it
/// started another since, see `room_to_start`; so this is a second copy of
/// the app, signed in with the same token, that was still sending it) and
/// there isn't room for it now. Then it's left as it is, and why is
/// returned. It's held while that's decided, so it can't be given up
/// meanwhile; all of that on the one connection, so a burst of these can't
/// leave each holding one and waiting for another.
async fn make_ready(pool: &sqlx::PgPool, account: &Account, clip: &CloudClip) -> Result<Option<ApiError>, ApiError> {
    let mut tx = pool.begin().await?;
    if db::hold_upload(&mut tx, &clip.id).await? == Some(true) {
        let freed = match &clip.replaces {
            Some(old) => db::get(&mut *tx, old)
                .await?
                .filter(|o| o.account_id == account.id)
                .as_ref()
                .map_or(0, CloudClip::counted),
            None => 0,
        };
        if let Some(refused) = room(&mut *tx, account).await?.refuses(freed, clip.counted()) {
            return Ok(Some(refused));
        }
    }
    db::mark_ready(&mut *tx, &clip.id).await?;
    tx.commit().await?;
    Ok(None)
}

/// A clip as the lists say it. One whose key doesn't unwrap (it shouldn't
/// happen) is listed without its name, not left out.
async fn listed(app: &App, c: &CloudClip, replaced: Vec<String>, held_on: Vec<String>) -> Result<Listed, ApiError> {
    let meta = key_of(app, c).map(|k| open_meta(&k, c)).unwrap_or_default();
    let n = names(&meta);
    let shared = match db::link_of(&app.db, &c.id).await? {
        Some(id) => crate::db::clip(&app.db, &id).await?,
        None => None,
    };
    let link = shared.as_ref().map(|s| app.link(&s.id));
    let link_views = shared.as_ref().map(|s| s.views);
    Ok(Listed {
        id: c.id.clone(),
        state: c.state.clone(),
        title: n.title,
        game: n.game,
        recorded_at: rfc3339(Some(c.recorded_at)),
        duration_ms: c.duration_ms,
        width: c.width,
        height: c.height,
        fps: c.fps,
        codec: c.codec.clone(),
        size: c.counted(),
        video_size: c.video_size,
        original_size: c.original_size.unwrap_or(0),
        has_original: c.assets_key.is_some() || c.original_key.is_some(),
        replaced,
        has_web: c.web_key.is_some(),
        web_size: c.web_key.as_ref().and(c.web_size),
        web_width: c.web_width,
        web_height: c.web_height,
        has_thumb: c.thumb_key.is_some(),
        has_wave: c.has_wave,
        deleted_at: rfc3339(c.deleted_at),
        deleted_everywhere: c.deleted_everywhere,
        held_on,
        link,
        link_views,
        meta,
        meta_version: c.meta_version,
    })
}

#[derive(Serialize)]
pub struct File {
    url: String,
    /// Its plain size, once decrypted.
    size: i64,
}

#[derive(Serialize)]
pub struct Download {
    key: String,
    meta: serde_json::Value,
    video: File,
    assets: Option<File>,
    original: Option<File>,
}

pub async fn download(
    State(app): State<Arc<App>>,
    signed: Signed,
    Path(id): Path<String>,
) -> Result<Json<Download>, ApiError> {
    let clip = own(&app, &signed.account, &id).await?;
    if !clip.is_ready() {
        return Err(ApiError::new(StatusCode::CONFLICT, "It's still uploading."));
    }
    let key = key_of(&app, &clip)?;
    let file = |k: &str, size: i64| File { url: app.storage.download_link(k).into(), size };
    Ok(Json(Download {
        meta: open_meta(&key, &clip),
        key: STANDARD.encode(key),
        video: file(&clip.video_key, clip.video_size),
        assets: clip.assets_key.as_deref().zip(clip.assets_size).map(|(k, s)| file(k, s)),
        original: clip.original_key.as_deref().zip(clip.original_size).map(|(k, s)| file(k, s)),
    }))
}

/// A clip's picture, decrypted, for its owner.
pub async fn thumb(State(app): State<Arc<App>>, signed: Signed, Path(id): Path<String>) -> Result<Response, ApiError> {
    picture(&app, &signed.account, &id).await
}

pub async fn picture(app: &App, account: &Account, id: &str) -> Result<Response, ApiError> {
    let clip = own(app, account, id).await?;
    let picture = decrypted_thumb(app, &clip).await?.ok_or_else(not_found)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "private, max-age=3600"),
            (header::HeaderName::from_static("cdn-cache-control"), "no-store"),
        ],
        picture,
    )
        .into_response())
}

/// Whether `bytes` is a waveform as the app makes them: format 1, then
/// three bytes a point (the lowest and highest peak, on the app's dB scale
/// as signed bytes, then the loudness); no points: a clip with no sound.
pub fn check_wave(bytes: &[u8]) -> Result<(), &'static str> {
    if bytes.len() > MAX_WAVE {
        return Err("That waveform is too big.");
    }
    if bytes.first() != Some(&1) || !(bytes.len() - 1).is_multiple_of(3) {
        return Err("That isn't a waveform this server knows.");
    }
    Ok(())
}

/// The app's summary of a clip's sound, kept with it (sealed with its key),
/// for the web player to draw.
pub async fn put_wave(
    State(app): State<Arc<App>>,
    signed: Signed,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Result<StatusCode, ApiError> {
    check_wave(&body).map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e))?;
    let clip = own(&app, &signed.account, &id).await?;
    if !clip.is_ready() {
        return Err(ApiError::new(StatusCode::CONFLICT, "It's still uploading."));
    }
    db::set_wave(&app.db, &clip.id, &crypt::seal(&key_of(&app, &clip)?, &body)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A clip's waveform for its owner, opened: 404 when it has none (yet).
pub async fn wave(app: &App, account: &Account, id: &str) -> Result<Response, ApiError> {
    let clip = own(app, account, id).await?;
    let sealed = db::wave_of(&app.db, &clip.id).await?.ok_or_else(not_found)?;
    let wave = crypt::open(&key_of(app, &clip)?, &sealed)
        .ok_or_else(|| ApiError::internal("cloud", format!("{}'s waveform doesn't open", clip.id)))?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CACHE_CONTROL, "private, max-age=3600"),
            (header::HeaderName::from_static("cdn-cache-control"), "no-store"),
        ],
        wave,
    )
        .into_response())
}

/// A clip's picture, decrypted (small: read whole).
pub async fn decrypted_thumb(app: &App, clip: &CloudClip) -> Result<Option<Vec<u8>>, ApiError> {
    let (Some(k), Some(size)) = (&clip.thumb_key, clip.thumb_size) else { return Ok(None) };
    let data =
        app.storage.read(k, 0, crypt::encrypted_len(size as u64)).await.map_err(|e| ApiError::internal("bucket", e))?;
    let prefix = crypt::read_header(&data).ok_or_else(|| ApiError::internal("cloud", "a picture without a header"))?;
    let key = key_of(app, clip)?;
    crypt::decrypt_chunks(&key, &prefix, 0, size as u64, &data[crypt::HEADER as usize..])
        .map(Some)
        .ok_or_else(|| ApiError::internal("cloud", format!("{}'s picture doesn't decrypt", clip.id)))
}

#[derive(Deserialize)]
pub struct Rename {
    meta: serde_json::Value,
    /// The version of the details these were made from (`meta_version` in
    /// the list): saved since, they're refused (409), to be merged first.
    #[serde(default)]
    version: Option<i64>,
}

pub async fn rename(
    State(app): State<Arc<App>>,
    signed: Signed,
    Path(id): Path<String>,
    Json(r): Json<Rename>,
) -> Result<StatusCode, ApiError> {
    let clip = own(&app, &signed.account, &id).await?;
    rename_meta(&app, &clip, &r.meta, r.version).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Details saved since the ones a change was made from.
pub const DETAILS_MOVED_ON: &str = "Its details changed elsewhere meanwhile.";

/// New details for a clip, if they were made from version `from` of its
/// details (any, without one): saved since, refused with 409, to be merged
/// with those first. Its link's page says the new name too.
pub async fn rename_meta(
    app: &App,
    clip: &CloudClip,
    meta: &serde_json::Value,
    from: Option<i64>,
) -> Result<i64, ApiError> {
    let sealed = serde_json::to_vec(meta).map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "Bad details."))?;
    if sealed.len() > MAX_META {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "The clip's details are too long."));
    }
    let Some(version) = db::set_meta(&app.db, &clip.id, &crypt::seal(&key_of(app, clip)?, &sealed), from).await? else {
        return Err(ApiError::new(StatusCode::CONFLICT, DETAILS_MOVED_ON));
    };
    if let Some(link) = db::link_of(&app.db, &clip.id).await? {
        let n = names(meta);
        crate::db::set_names(&app.db, &link, if n.title.is_empty() { "Clip" } else { &n.title }, n.game.as_deref())
            .await?;
    }
    Ok(version)
}

/// Change clip `id`'s details as they are now (`change` is given the clip
/// and them, and may say no). Made from version `from` of its details (as
/// the web page last had them), it's saved only if they're still that
/// version: saved since, it's refused (409) for the change to be made again
/// on the latest. Without one, it's read and changed again if they were
/// saved meanwhile. Either way, neither change is lost.
pub async fn change_meta(
    app: &App,
    account: &Account,
    id: &str,
    from: Option<i64>,
    change: impl Fn(&CloudClip, &mut serde_json::Value) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    for _ in 0..5 {
        let clip = own(app, account, id).await?;
        if from.is_some_and(|v| v != clip.meta_version) {
            break;
        }
        let mut meta = meta_of(app, &clip)?;
        if !meta.is_object() {
            meta = serde_json::json!({});
        }
        change(&clip, &mut meta)?;
        match rename_meta(app, &clip, &meta, Some(clip.meta_version)).await {
            Err(e) if e.status() == StatusCode::CONFLICT && from.is_none() => continue,
            r => return r.map(drop),
        }
    }
    Err(ApiError::new(StatusCode::CONFLICT, DETAILS_MOVED_ON))
}

/// A clip's file name for a new title, as the app names clips: its time
/// kept (`clip_2026-11-30_10-00-00 - Ace.mp4`), the title after it, its
/// type the same; characters no file name can have left out.
pub fn file_for_title(file: &str, title: &str) -> String {
    let name: String = title
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control())
        .collect();
    let name = name.trim().trim_end_matches('.');
    let (stem, ext) = file.rsplit_once('.').unwrap_or((file, "mp4"));
    let stamped = ["clip_", "recording_", "screenshot_"].iter().find_map(|p| {
        let ts = stem.strip_prefix(p)?.get(..19)?;
        time::PrimitiveDateTime::parse(
            ts,
            time::macros::format_description!("[year]-[month]-[day]_[hour]-[minute]-[second]"),
        )
        .ok()?;
        Some(format!("{p}{ts}"))
    });
    match (stamped, name.is_empty()) {
        (Some(s), true) => format!("{s}.{ext}"),
        (Some(s), false) => format!("{s} - {name}.{ext}"),
        (None, true) => file.to_owned(),
        (None, false) => format!("{name}.{ext}"),
    }
}

/// A clip's details as they're kept (for the web app to change its name in).
pub fn meta_of(app: &App, clip: &CloudClip) -> Result<serde_json::Value, ApiError> {
    Ok(open_meta(&key_of(app, clip)?, clip))
}

#[derive(Deserialize)]
pub struct DeleteQuery {
    now: Option<String>,
    /// `cloud`: only from the cloud (the computers that have it keep it).
    from: Option<String>,
}

impl DeleteQuery {
    /// How it's deleted.
    pub fn deleting(&self) -> Deleting {
        if self.now.is_some() {
            Deleting::Now
        } else if self.from.as_deref() == Some("cloud") {
            Deleting::FromCloud
        } else {
            Deleting::Everywhere
        }
    }
}

/// How a clip is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deleting {
    /// Into Recently deleted; the computers that have it put theirs in the
    /// Bin.
    Everywhere,
    /// Into Recently deleted; the computers that have it keep theirs (to
    /// free its room, not to lose it).
    FromCloud,
    /// Gone for good.
    Now,
}

pub async fn delete(
    State(app): State<Arc<App>>,
    signed: Signed,
    Path(id): Path<String>,
    Query(q): Query<DeleteQuery>,
) -> Result<StatusCode, ApiError> {
    remove(&app, &signed.account, &id, q.deleting()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Into Recently deleted, or (`Now`, or one that never finished uploading)
/// gone for good. Only from the cloud only for a clip one of the account's
/// computers has (else it would be gone, not kept there).
pub async fn remove(app: &App, account: &Account, id: &str, how: Deleting) -> Result<(), ApiError> {
    let clip = own(app, account, id).await?;
    if how == Deleting::Now || !clip.is_ready() {
        purge(app, &clip).await.map_err(|e| ApiError::internal("delete", e))?;
        return Ok(());
    }
    if how == Deleting::FromCloud && !db::is_held(&app.db, account.id, &clip.id, HELD_DAYS).await? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "None of your computers has this clip now, so it wouldn't be kept anywhere. Delete it instead.",
        ));
    }
    db::set_deleted(&app.db, &clip.id, true, how == Deleting::Everywhere).await?;
    Ok(())
}

pub async fn restore(
    State(app): State<Arc<App>>,
    signed: Signed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    bring_back(&app, &signed.account, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Out of Recently deleted, if there's room for it.
pub async fn bring_back(app: &App, account: &Account, id: &str) -> Result<(), ApiError> {
    let clip = own(app, account, id).await?;
    if clip.deleted_at.is_some() {
        let r = room(&app.db, account).await?;
        if r.used + clip.counted() > r.quota && r.writable {
            return Err(ApiError::new(StatusCode::CONFLICT, "There isn't room for it in your cloud storage."));
        }
        db::set_deleted(&app.db, &clip.id, false, true).await?;
    }
    Ok(())
}

#[derive(Serialize)]
pub struct Linked {
    id: String,
    url: String,
}

/// A share link for a cloud clip: there at once, nothing to upload.
pub async fn link(
    State(app): State<Arc<App>>,
    signed: Signed,
    Path(id): Path<String>,
) -> Result<Json<Linked>, ApiError> {
    let uploader =
        signed.session.uploader_id.ok_or_else(|| ApiError::internal("link", "a session without an uploader"))?;
    share(&app, &signed.account, uploader, &id).await.map(Json)
}

/// The clip's share link, made if it has none, shared as `uploader` (one of
/// the account's).
pub async fn share(app: &App, account: &Account, uploader: i64, id: &str) -> Result<Linked, ApiError> {
    let clip = own(app, account, id).await?;
    if !clip.is_ready() || clip.deleted_at.is_some() {
        return Err(ApiError::new(StatusCode::CONFLICT, "It isn't in your cloud storage now."));
    }
    if let Some(existing) = db::link_of(&app.db, &clip.id).await? {
        return Ok(Linked { url: app.link(&existing), id: existing });
    }
    let n = names(&open_meta(&key_of(app, &clip)?, &clip));
    let link_id = ids::clip_id();
    let (video_key, size, width, height) = clip.link_file();
    db::add_link(
        &app.db,
        &db::NewLink {
            id: &link_id,
            uploader_id: uploader,
            cloud_clip_id: &clip.id,
            title: if n.title.is_empty() { "Clip" } else { &n.title },
            game: n.game.as_deref(),
            video_key,
            size,
            duration_ms: clip.duration_ms,
            width,
            height,
            fps: clip.fps,
        },
    )
    .await?;
    Ok(Linked { url: app.link(&link_id), id: link_id })
}

/// Delete a cloud clip for good: its files (and uploads), its key with it
/// (so even a copy of a file somewhere can't be read), its link.
pub async fn purge(app: &App, clip: &CloudClip) -> Result<(), String> {
    for (name, upload) in clip.uploads.iter() {
        let key = match name.as_str() {
            "video" => &clip.video_key,
            "web" => clip.web_key.as_ref().unwrap_or(&clip.video_key),
            "original" => clip.original_key.as_ref().unwrap_or(&clip.video_key),
            _ => clip.assets_key.as_ref().unwrap_or(&clip.video_key),
        };
        app.storage.abort_upload(key, upload).await?;
    }
    for key in [Some(&clip.video_key), clip.web_key.as_ref(), clip.thumb_key.as_ref(), clip.assets_key.as_ref()]
        .into_iter()
        .flatten()
    {
        app.storage.delete(key).await?;
    }
    // Its original, unless another version has it too.
    if let Some(key) = &clip.original_key
        && !db::shared_elsewhere(&app.db, key, &clip.id).await.map_err(|e| e.to_string())?
    {
        app.storage.delete(key).await?;
    }
    db::remove(&app.db, &clip.id).await.map_err(|e| e.to_string())?;
    Ok(())
}

/// A clip for its owner to watch: its lighter version, or the clip itself
/// (`original`), decrypted. Recently deleted ones too: they're still theirs.
pub async fn stream(
    app: &App,
    account: &Account,
    id: &str,
    original: bool,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    let clip = own(app, account, id).await?;
    if !clip.is_ready() {
        return Err(ApiError::new(StatusCode::CONFLICT, "It's still uploading."));
    }
    Ok(play(app, &clip, original, headers).await)
}

/// The clip itself to save, decrypted on the way out, under its own file
/// name (from its details); or (`recording`) the recording an edited clip
/// was cut from, named after it.
pub async fn download_file(
    app: &App,
    account: &Account,
    id: &str,
    recording: bool,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    let clip = own(app, account, id).await?;
    if !clip.is_ready() {
        return Err(ApiError::new(StatusCode::CONFLICT, "It's still uploading."));
    }
    if recording && clip.original_key.is_none() {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "It isn't edited: it's the recording itself."));
    }
    let mut res = play_file(app, &clip, if recording { Which::Original } else { Which::Video }, headers).await;
    let name = file_name(&meta_of(app, &clip).unwrap_or_default());
    let name = if recording { recording_name(&name) } else { name };
    if let Ok(v) = HeaderValue::from_str(&attachment(&name)) {
        res.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(res)
}

/// The name a clip is saved as: its own file's (as the app kept it), else
/// its title, as an `.mp4`.
fn file_name(meta: &serde_json::Value) -> String {
    let file = meta["file"].as_str().map(|f| f.rsplit(['/', '\\']).next().unwrap_or(f).to_owned());
    let base = file.filter(|f| !f.trim().is_empty()).unwrap_or_else(|| {
        let title = names(meta).title;
        if title.trim().is_empty() { "Clip.mp4".to_owned() } else { format!("{}.mp4", title.trim()) }
    });
    base.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | '"')).collect()
}

/// The name an edited clip's recording is saved as: the clip's, marked.
fn recording_name(clip: &str) -> String {
    let (stem, ext) = clip.rsplit_once('.').unwrap_or((clip, "mp4"));
    format!("{stem} (recording).{ext}")
}

/// `Content-Disposition` for saving as `name`: plain letters for old
/// browsers, the name itself (RFC 6266) for the rest.
fn attachment(name: &str) -> String {
    let plain: String = name.chars().map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '_' }).collect();
    let encoded: String = name
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{encoded}")
}

// Playing a cloud clip's share link: decrypted on the way out.

/// One `bytes=` range of a file of `len` bytes: `(from, to)`, inclusive.
/// `None` when it's past the end (or isn't one this answers).
pub fn byte_range(header: &str, len: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || len == 0 {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (from, to) = match (a.trim(), b.trim()) {
        ("", n) => {
            let n: u64 = n.parse().ok()?;
            (len.saturating_sub(n), len - 1)
        }
        (a, "") => (a.parse().ok()?, len - 1),
        (a, b) => (a.parse().ok()?, b.parse::<u64>().ok()?.min(len - 1)),
    };
    (from <= to && from < len).then_some((from, to))
}

/// Which of a clip's files plays: its lighter version (the clip itself
/// when it has none), the clip itself, or the recording it was cut from.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Which {
    Web,
    Video,
    Original,
}

impl Which {
    fn name(self) -> &'static str {
        match self {
            Which::Web => "web",
            Which::Video => "video",
            Which::Original => "original",
        }
    }

    fn of(name: &str) -> Option<Self> {
        [Which::Web, Which::Video, Which::Original].into_iter().find(|w| w.name() == name)
    }
}

/// The clip's lighter version, or (`original`) the clip itself.
pub async fn play(app: &App, clip: &CloudClip, original: bool, headers: &HeaderMap) -> Response {
    play_file(app, clip, if original { Which::Video } else { Which::Web }, headers).await
}

/// The signature of a play link: the clip, the file, and until when.
fn play_signature(master: &[u8; 32], id: &str, which: Which, until: i64) -> Hmac<Sha256> {
    let mut derive = Hmac::<Sha256>::new_from_slice(master).expect("HMAC takes any key");
    derive.update(b"hasteclip play links");
    let mut mac = Hmac::<Sha256>::new_from_slice(&derive.finalize().into_bytes()).expect("HMAC takes any key");
    mac.update(format!("{id}/{}/{until}", which.name()).as_bytes());
    mac
}

/// A link that plays one of the clip's files for a while, to whoever has it
/// (the app's player, which hands it to ffmpeg: no header to send).
fn play_link(master: &[u8; 32], id: &str, which: Which, now: i64) -> String {
    let until = now + PLAY_LINK_LIFE;
    let tag = play_signature(master, id, which, until).finalize().into_bytes();
    format!("/v1/cloud/play/{id}/{}?until={until}&sig={}", which.name(), URL_SAFE_NO_PAD.encode(&tag[..16]))
}

#[derive(Serialize)]
pub struct PlayLinks {
    /// The clip itself, and the recording it was cut from (an edited clip):
    /// paths on this server.
    video: String,
    original: Option<String>,
    expires_in: i64,
}

/// Links that play a clip in the app (its player, its editor).
pub async fn play_links(
    State(app): State<Arc<App>>,
    signed: Signed,
    Path(id): Path<String>,
) -> Result<Json<PlayLinks>, ApiError> {
    let master = *master(&app)?;
    let clip = own(&app, &signed.account, &id).await?;
    if !clip.is_ready() {
        return Err(ApiError::new(StatusCode::CONFLICT, "It's still uploading."));
    }
    let now = OffsetDateTime::now_utc().unix_timestamp();
    Ok(Json(PlayLinks {
        video: play_link(&master, &clip.id, Which::Video, now),
        original: clip.original_key.as_ref().map(|_| play_link(&master, &clip.id, Which::Original, now)),
        expires_in: PLAY_LINK_LIFE,
    }))
}

#[derive(Deserialize)]
pub struct Signature {
    until: i64,
    sig: String,
}

/// A play link, played: if its signature's right and it hasn't run out.
pub async fn played(
    State(app): State<Arc<App>>,
    Path((id, which)): Path<(String, String)>,
    Query(s): Query<Signature>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let master = *master(&app)?;
    let gone = || ApiError::new(StatusCode::NOT_FOUND, "That link has stopped working.");
    let which = Which::of(&which).ok_or_else(gone)?;
    let tag = URL_SAFE_NO_PAD.decode(&s.sig).map_err(|_| gone())?;
    if tag.len() != 16
        || s.until < OffsetDateTime::now_utc().unix_timestamp()
        || play_signature(&master, &id, which, s.until).verify_truncated_left(&tag).is_err()
    {
        return Err(gone());
    }
    let clip = db::get(&app.db, &id).await?.filter(CloudClip::is_ready).ok_or_else(gone)?;
    if which == Which::Original && clip.original_key.is_none() {
        return Err(gone());
    }
    Ok(play_file(&app, &clip, which, &headers).await)
}

/// One of a clip's files, decrypted as it goes out, in the ranges asked for.
pub async fn play_file(app: &App, clip: &CloudClip, which: Which, headers: &HeaderMap) -> Response {
    let (key_name, plain) = match (which, &clip.web_key, clip.web_size, &clip.original_key, clip.original_size) {
        (Which::Web, Some(k), Some(s), _, _) => (k.clone(), s as u64),
        (Which::Original, _, _, Some(k), Some(s)) => (k.clone(), s as u64),
        _ => (clip.video_key.clone(), clip.video_size as u64),
    };
    let Ok(key) = key_of(app, clip) else { return StatusCode::BAD_GATEWAY.into_response() };
    let asked = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let (from, to) = match asked.map(|r| byte_range(r, plain)) {
        None => (0, plain - 1),
        Some(Some(r)) => r,
        Some(None) => {
            let mut res = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{plain}")) {
                res.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return res;
        }
    };
    let head = match app.storage.read(&key_name, 0, crypt::HEADER).await {
        Ok(h) => h,
        Err(e) => {
            tracing::warn!("couldn't read {key_name}: {e}");
            return StatusCode::BAD_GATEWAY.into_response();
        }
    };
    let Some(prefix) = crypt::read_header(&head) else { return StatusCode::BAD_GATEWAY.into_response() };
    let (first, last) = crypt::chunk_span(from, to);
    let (cf, ct) = crypt::cipher_span(first, last);
    let ct = ct.min(crypt::encrypted_len(plain) - 1);
    let res = match app.storage.fetch(&key_name, Some(format!("bytes={cf}-{ct}").as_bytes()), None).await {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            tracing::warn!("couldn't fetch {key_name}: {}", r.status());
            return StatusCode::BAD_GATEWAY.into_response();
        }
        Err(e) => {
            tracing::warn!("couldn't fetch {key_name}: {e}");
            return StatusCode::BAD_GATEWAY.into_response();
        }
    };

    // Chunk by chunk: decrypted, then cut to what was asked for.
    struct Run {
        bytes: futures_util::stream::BoxStream<'static, Result<axum::body::Bytes, reqwest::Error>>,
        buf: Vec<u8>,
        chunk: u64,
        last: u64,
        from: u64,
        to: u64,
        key: [u8; 32],
        prefix: [u8; 8],
        plain: u64,
    }
    let run =
        Run { bytes: res.bytes_stream().boxed(), buf: Vec::new(), chunk: first, last, from, to, key, prefix, plain };
    let body = futures_util::stream::unfold(run, |mut r| async move {
        if r.chunk > r.last {
            return None;
        }
        let whole = (crypt::CHUNK + crypt::TAG) as usize;
        let this = if r.chunk == crypt::chunks(r.plain) - 1 {
            (r.plain - r.chunk * crypt::CHUNK) as usize + crypt::TAG as usize
        } else {
            whole
        };
        while r.buf.len() < this {
            match r.bytes.next().await {
                Some(Ok(b)) => r.buf.extend_from_slice(&b),
                Some(Err(e)) => return Some((Err(std::io::Error::other(e)), r)),
                None => return Some((Err(std::io::Error::other("the file ended early")), r)),
            }
        }
        let sealed: Vec<u8> = r.buf.drain(..this).collect();
        let Some(mut plain) = crypt::decrypt_chunks(&r.key, &r.prefix, r.chunk, r.plain, &sealed) else {
            return Some((Err(std::io::Error::other("a chunk didn't decrypt")), r));
        };
        let start = r.chunk * crypt::CHUNK;
        let end = start + plain.len() as u64 - 1;
        let keep_to = (r.to.min(end) - start) as usize;
        plain.truncate(keep_to + 1);
        if r.from > start {
            plain.drain(..(r.from - start) as usize);
        }
        r.chunk += 1;
        Some((Ok(axum::body::Bytes::from(plain)), r))
    });

    let mut out = Response::new(Body::from_stream(body));
    *out.status_mut() = if asked.is_some() { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK };
    let h = out.headers_mut();
    // An original can be any container ffmpeg reads; what plays in browsers
    // is MP4.
    let kind = if which == Which::Original { "application/octet-stream" } else { "video/mp4" };
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(to - from + 1));
    if asked.is_some()
        && let Ok(v) = HeaderValue::from_str(&format!("bytes {from}-{to}/{plain}"))
    {
        h.insert(header::CONTENT_RANGE, v);
    }
    // Cloudflare keeps none of it: a link stopped stops at once.
    h.insert("cdn-cache-control", HeaderValue::from_static("no-store"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codecs_are_named_as_the_app_names_them() {
        for ok in ["h264", "av1", "hevc", "vp9"] {
            assert!(is_codec_name(ok), "{ok}");
        }
        for bad in ["", "H264", "h.264", "<script>", "averyveryverylongname"] {
            assert!(!is_codec_name(bad), "{bad}");
        }
    }

    #[test]
    fn waves_are_checked() {
        assert!(check_wave(&[1]).is_ok(), "no sound");
        assert!(check_wave(&[1, 0, 10, 20, 250, 5, 9]).is_ok());
        assert!(check_wave(&[]).is_err());
        assert!(check_wave(&[2, 0, 0, 0]).is_err(), "another format");
        assert!(check_wave(&[1, 0, 0]).is_err(), "half a point");
        assert!(check_wave(&vec![1; MAX_WAVE + 3]).is_err(), "too big");
    }

    #[test]
    fn ranges_are_read_as_browsers_send_them() {
        assert_eq!(byte_range("bytes=0-", 1000), Some((0, 999)));
        assert_eq!(byte_range("bytes=0-1", 1000), Some((0, 1)));
        assert_eq!(byte_range("bytes=500-2000", 1000), Some((500, 999)));
        assert_eq!(byte_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(byte_range("bytes=-5000", 1000), Some((0, 999)));
        for bad in ["bytes=1000-", "bytes=5-1", "bytes=0-1,5-6", "items=0-1", "bytes=x-"] {
            assert_eq!(byte_range(bad, 1000), None, "{bad}");
        }
        assert_eq!(byte_range("bytes=0-", 0), None);
    }

    #[test]
    fn a_new_title_names_the_file_as_the_app_does() {
        assert_eq!(
            file_for_title("clip_2026-11-30_10-00-00 - Ace.mp4", "Clutch 1v3"),
            "clip_2026-11-30_10-00-00 - Clutch 1v3.mp4"
        );
        assert_eq!(file_for_title("clip_2026-11-30_10-00-00.mp4", "Ace"), "clip_2026-11-30_10-00-00 - Ace.mp4");
        assert_eq!(
            file_for_title("recording_2026-11-30_10-00-00.mkv", "Run: 2/3?"),
            "recording_2026-11-30_10-00-00 - Run 23.mkv"
        );
        assert_eq!(file_for_title("My edit.mp4", "Better name"), "Better name.mp4");
        assert_eq!(file_for_title("clip_not-a-time - x.mp4", "y"), "y.mp4");
    }

    #[test]
    fn play_links_are_signed_for_one_file_until_a_time() {
        let master = [7u8; 32];
        let link = play_link(&master, "abc", Which::Video, 1_000);
        let (path, query) = link.split_once('?').unwrap();
        assert_eq!(path, "/v1/cloud/play/abc/video");
        let until: i64 = query.split('&').find_map(|kv| kv.strip_prefix("until=")).unwrap().parse().unwrap();
        assert_eq!(until, 1_000 + PLAY_LINK_LIFE);
        let sig = query.split('&').find_map(|kv| kv.strip_prefix("sig=")).unwrap();
        let tag = URL_SAFE_NO_PAD.decode(sig).unwrap();
        assert!(play_signature(&master, "abc", Which::Video, until).verify_truncated_left(&tag).is_ok());
        // Another file, another clip, another time, another key: no.
        assert!(play_signature(&master, "abc", Which::Original, until).verify_truncated_left(&tag).is_err());
        assert!(play_signature(&master, "abd", Which::Video, until).verify_truncated_left(&tag).is_err());
        assert!(play_signature(&master, "abc", Which::Video, until + 1).verify_truncated_left(&tag).is_err());
        assert!(play_signature(&[8u8; 32], "abc", Which::Video, until).verify_truncated_left(&tag).is_err());
        assert_eq!(Which::of("original"), Some(Which::Original));
        assert_eq!(Which::of("assets"), None);
    }

    #[test]
    fn a_download_is_named_after_its_file() {
        let meta = serde_json::json!({ "title": "Ace", "file": "Counter-Strike 2/clip_2026 - Ace on Mirage.mp4" });
        assert_eq!(file_name(&meta), "clip_2026 - Ace on Mirage.mp4");
        assert_eq!(file_name(&serde_json::json!({ "title": "Ace on Mirage" })), "Ace on Mirage.mp4");
        assert_eq!(file_name(&serde_json::Value::Null), "Clip.mp4");
        assert_eq!(file_name(&serde_json::json!({ "file": "a\"b.mp4" })), "ab.mp4");
        assert_eq!(
            attachment("Ace på Mirage.mp4"),
            "attachment; filename=\"Ace p_ Mirage.mp4\"; filename*=UTF-8''Ace%20p%C3%A5%20Mirage.mp4"
        );
    }

    // Uploads an app gave up: what `create` and `complete` decide with.

    const GB: i64 = 1_000_000_000;

    /// Ana, on Plus (500 GB), signed in on two computers: theirs.
    async fn on_plus(pool: &sqlx::PgPool) -> (Account, i64, i64) {
        use crate::db::accounts;
        let a = accounts::account_for_email(pool, "ana@example.com").await.unwrap();
        let plan = accounts::PlanState {
            subscription_id: "sub",
            plan: "plus",
            interval: "month",
            status: "active",
            period_end: None,
            cancels: false,
            next: None,
        };
        accounts::set_plan(pool, a.id, &plan).await.unwrap();
        let mac = accounts::add_session(pool, a.id, b"mac", "app", "Ana's Mac", None).await.unwrap();
        let pc = accounts::add_session(pool, a.id, b"pc", "app", "Ana's PC", None).await.unwrap();
        (accounts::account(pool, a.id).await.unwrap().unwrap(), mac, pc)
    }

    /// Clip `id`, `gb` GB, on its way up from `session` (a new version of
    /// `replaces`).
    async fn sending(pool: &sqlx::PgPool, account: &Account, id: &str, gb: i64, session: i64, replaces: Option<&str>) {
        let video_key = format!("cloud/{}/{id}/video", account.id);
        let uploads = HashMap::from([("video".to_owned(), format!("upload-{id}"))]);
        let clip = NewCloudClip {
            id,
            account_id: account.id,
            wrapped_key: b"k",
            meta: b"m",
            video_key: &video_key,
            video_size: gb * GB,
            web_key: None,
            web_size: None,
            web_width: None,
            web_height: None,
            thumb_key: None,
            thumb_size: None,
            assets_key: None,
            assets_size: None,
            original_key: None,
            original_size: None,
            uploads: &uploads,
            duration_ms: 30_000,
            width: 1920,
            height: 1080,
            fps: None,
            codec: None,
            recorded_at: OffsetDateTime::now_utc(),
            replaces,
            session_id: Some(session),
        };
        db::add(pool, &clip).await.unwrap();
    }

    async fn used_gb(pool: &sqlx::PgPool, account: &Account) -> i64 {
        db::used(pool, account.id).await.unwrap() / GB
    }

    /// An app sends one clip at a time and never picks an upload up again:
    /// when it starts another, the one before is given up, and the room it
    /// took is free at once. Another computer's upload is left as it is.
    #[sqlx::test]
    async fn a_new_upload_gives_up_the_one_before(pool: sqlx::PgPool) {
        use crate::db::accounts;
        let (ana, mac, pc) = on_plus(&pool).await;
        sending(&pool, &ana, "kept", 200, mac, None).await;
        db::mark_ready(&pool, "kept").await.unwrap();
        sending(&pool, &ana, "pcs", 50, pc, None).await;
        // The Mac's upload stops (closed, offline, paused for a game): it
        // counts until the Mac starts another.
        sending(&pool, &ana, "first", 200, mac, None).await;
        assert_eq!(used_gb(&pool, &ana).await, 450);

        // The Mac tries the clip again. With the try before, that's 650 GB.
        let before = accounts::cloud_version(&pool, ana.id).await.unwrap();
        let Ok(r) = room_to_start(&pool, &ana, mac).await else { panic!("no room") };
        assert_eq!(r.used, 250 * GB, "the try before is given up; the PC's 50 GB still count");
        assert!(r.refuses(0, 200 * GB).is_none(), "so the clip fits again");
        assert!(accounts::cloud_version(&pool, ana.id).await.unwrap() > before, "the storage shown follows");
        sending(&pool, &ana, "again", 200, mac, None).await;
        assert_eq!(used_gb(&pool, &ana).await, 450);

        // Given up, it isn't ready: never listed, and gone for good a day
        // after it started, as any upload that never finished.
        assert!(!db::get(&pool, "first").await.unwrap().unwrap().is_ready());
        let ids = |clips: Vec<CloudClip>| clips.into_iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids(db::uploaded_of_account(&pool, ana.id).await.unwrap()), ["kept"]);
        assert!(db::due(&pool).await.unwrap().is_empty());
        sqlx::query("update cloud_clips set created_at = now() - interval '25 hours' where id = 'first'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(ids(db::due(&pool).await.unwrap()), ["first"]);

        // The PC's upload goes on as it was, its own; signing the PC out
        // leaves it too.
        let on_its_way: bool =
            sqlx::query_scalar("select session_id = $1 and given_up_at is null from cloud_clips where id = 'pcs'")
                .bind(pc)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(on_its_way);
        assert!(accounts::delete_session(&pool, ana.id, pc).await.unwrap());
        assert!(db::get(&pool, "pcs").await.unwrap().is_some());
        assert_eq!(used_gb(&pool, &ana).await, 450);
    }

    /// One given up that finishes after all (a second copy of the app,
    /// signed in with the same token, was still sending it) is taken in
    /// only if there's room for it now. One that wasn't given up is made
    /// ready as before: its room was had when it started.
    #[sqlx::test]
    async fn a_given_up_upload_that_finishes_needs_room(pool: sqlx::PgPool) {
        let (ana, mac, _) = on_plus(&pool).await;
        let ready = async |id: &str| -> Option<StatusCode> {
            let clip = db::get(&pool, id).await.unwrap().unwrap();
            match make_ready(&pool, &ana, &clip).await {
                Ok(refused) => refused.map(|e| e.status()),
                Err(e) => panic!("{id}: {}", e.status()),
            }
        };
        let give_up = async || {
            let Ok(_) = room_to_start(&pool, &ana, mac).await else { panic!("no room") };
        };
        sending(&pool, &ana, "one", 300, mac, None).await;
        give_up().await;
        sending(&pool, &ana, "two", 300, mac, None).await;
        assert_eq!(ready("one").await, Some(StatusCode::CONFLICT), "600 GB don't fit in 500");
        assert!(!db::get(&pool, "one").await.unwrap().unwrap().is_ready(), "it's left, to go");
        assert_eq!(used_gb(&pool, &ana).await, 300);
        assert_eq!(ready("two").await, None);
        assert_eq!(ready("two").await, None, "told twice: as it was");
        assert_eq!(used_gb(&pool, &ana).await, 300);

        // With room for it, it's taken in, and counts again.
        sending(&pool, &ana, "three", 100, mac, None).await;
        give_up().await;
        sending(&pool, &ana, "four", 100, mac, None).await;
        assert_eq!(used_gb(&pool, &ana).await, 400);
        assert_eq!(ready("three").await, None, "500 GB fit in 500");
        assert!(db::get(&pool, "three").await.unwrap().unwrap().is_ready());
        assert_eq!(used_gb(&pool, &ana).await, 500);

        // A new version makes room for itself: the version it replaces goes
        // once it's in.
        db::remove(&pool, "four").await.unwrap();
        sending(&pool, &ana, "two-v2", 300, mac, Some("two")).await;
        give_up().await;
        sending(&pool, &ana, "five", 50, mac, None).await;
        assert_eq!(used_gb(&pool, &ana).await, 450);
        assert_eq!(ready("two-v2").await, None, "450 - 300 + 300 GB fit in 500");
    }
}
