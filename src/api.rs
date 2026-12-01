//! The JSON API the app talks to (`/v1/…`).
//!
//! Sharing a clip:
//!
//! 1. `POST /v1/uploaders` once per app, for a token (`Authorization: Bearer`).
//! 2. `POST /v1/clips` with the clip's size and details: the share link, and
//!    links to upload the video in parts (each `PUT` exactly `part_size`
//!    bytes, the last one the rest) and the thumbnail.
//! 3. Upload them straight to the bucket, keeping each part's `ETag`.
//! 4. `POST /v1/clips/{id}/complete` with the ETags in order. Now the link
//!    works.
//!
//! `DELETE /v1/clips/{id}` unshares; `GET /v1/clips` lists what's shared.
//!
//! A shared clip follows the app's: `PATCH /v1/clips/{id}` with its `title`
//! and `game` renames it (or moves it to another game), and a new version
//! (trimmed, edited) replaces it under the same
//! link: `POST /v1/clips/{id}/replace` as for sharing, the parts uploaded,
//! then `POST /v1/clips/{id}/replace/complete`. The link plays the old one
//! until then.

use std::sync::Arc;

use axum::Json;
use axum::extract::{FromRequestParts, Path, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;

use crate::db::{self, NewClip, accounts};
use crate::hourly::Event;
use crate::storage::{self, UPLOAD_LINK_LIFE};
use crate::{App, billing, cleanup, ids, video};

/// An error the app can show as it is: `{"error": "…"}`.
pub struct ApiError(StatusCode, String);

impl ApiError {
    /// The status it answers with.
    pub fn status(&self) -> StatusCode {
        self.0
    }

    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self(status, message.into())
    }

    /// Our fault, logged; the app only hears that something went wrong.
    pub fn internal(what: &str, e: impl std::fmt::Display) -> Self {
        tracing::error!("{what}: {e}");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on our side. Try again in a bit.")
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        Self::internal("database", e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

/// The app making the request, from its token: an uploader's (an app
/// that hasn't signed in), or a signed-in app's session, which shares as
/// the uploader it was before it signed in. A signed-in app can deal with
/// any of its account's clips, from any of its computers.
pub struct Uploader {
    id: i64,
    account: Option<i64>,
}

impl FromRequestParts<Arc<App>> for Uploader {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, ApiError> {
        let unknown = || ApiError::new(StatusCode::UNAUTHORIZED, "This app isn't signed up to share clips.");
        let token = crate::account_api::bearer(parts).ok_or_else(unknown)?;
        let hash = ids::token_hash(token);
        match db::uploader(&app.db, &hash).await? {
            Some((id, false, account)) => return Ok(Self { id, account }),
            Some((_, true, _)) => return Err(banned()),
            None => {}
        }
        let session = accounts::session(&app.db, &hash, "app").await?.ok_or_else(unknown)?;
        let id = session.uploader_id.ok_or_else(unknown)?;
        match db::uploader_banned(&app.db, id).await? {
            false => Ok(Self { id, account: Some(session.account_id) }),
            true => Err(banned()),
        }
    }
}

fn banned() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "This app can't share clips anymore.")
}

#[derive(Serialize)]
pub struct Token {
    token: String,
}

pub async fn sign_up(State(app): State<Arc<App>>) -> Result<(StatusCode, Json<Token>), ApiError> {
    let token = ids::token();
    db::add_uploader(&app.db, &ids::token_hash(&token)).await?;
    app.hourly.count(Event::SignUp);
    Ok((StatusCode::CREATED, Json(Token { token })))
}

#[derive(Deserialize)]
pub struct Share {
    size: i64,
    duration_ms: i32,
    width: i32,
    height: i32,
    fps: Option<f32>,
    title: String,
    game: Option<String>,
    /// The thumbnail's size, when there's one to upload (a JPEG).
    thumb_size: Option<i32>,
    /// A link of this app's (or its account's) that stopped because nobody
    /// watched it: the clip gets its address back.
    #[serde(default)]
    revive: Option<String>,
}

#[derive(Serialize)]
pub struct Upload {
    id: String,
    url: String,
    /// Every part is this big, except the last one (the rest).
    part_size: u64,
    parts: Vec<String>,
    thumb: Option<String>,
    /// Seconds the upload links stay good.
    expires_in: u64,
}

const MAX_THUMB_BYTES: i32 = 5 * 1024 * 1024;
const MAX_SIDE: i32 = 16_384;
const MAX_DURATION_MS: i32 = 6 * 60 * 60 * 1000;
/// How long a replaced version's files are kept: past the hour links to
/// them are cached for, and a watch that started then.
const KEEP_REPLACED_SECS: f64 = 2.0 * 60.0 * 60.0;

/// Whether a clip like `s` may be shared (or a shared one replaced by it):
/// its size and details, and room for it among the uploader's (or their
/// account's), who has `freed` bytes more when it replaces one.
async fn check(app: &App, uploader: &Uploader, s: &Share, freed: i64) -> Result<(), ApiError> {
    let limits = &app.config.limits;
    let bad = |m: &str| ApiError::new(StatusCode::BAD_REQUEST, m);
    if s.size < 1 {
        return Err(bad("The clip is empty."));
    }
    if s.size > limits.clip_bytes {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("Clips can be up to {} MB. Export a smaller copy and share that.", limits.clip_bytes >> 20),
        ));
    }
    if !(1..=MAX_SIDE).contains(&s.width) || !(1..=MAX_SIDE).contains(&s.height) {
        return Err(bad("The clip's size in pixels isn't right."));
    }
    if !(1..=MAX_DURATION_MS).contains(&s.duration_ms) {
        return Err(bad("The clip's length isn't right."));
    }
    if s.fps.is_some_and(|f| !(f > 0.0 && f <= 1000.0)) {
        return Err(bad("The clip's frame rate isn't right."));
    }
    if s.thumb_size.is_some_and(|t| !(1..=MAX_THUMB_BYTES).contains(&t)) {
        return Err(bad("The thumbnail is too big."));
    }

    let (used, today, room) = match uploader.account {
        Some(a) => {
            let (used, today) = accounts::usage(&app.db, a).await?;
            let plan = accounts::account(&app.db, a).await?.and_then(|a| a.plan().and_then(billing::plan));
            (used, today, crate::account_api::link_room(app, plan))
        }
        None => {
            let (used, today) = db::usage(&app.db, uploader.id).await?;
            (used, today, limits.uploader_bytes)
        }
    };
    if used - freed + s.size > room {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            format!("You've shared {}, as much as you can. Unshare some to share more.", gigabytes(room)),
        ));
    }
    // A new version isn't another clip.
    if freed == 0 && today >= limits.clips_per_day {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "That's a lot of clips for one day. Try again tomorrow.",
        ));
    }
    Ok(())
}

pub async fn share(
    State(app): State<Arc<App>>,
    uploader: Uploader,
    Json(s): Json<Share>,
) -> Result<(StatusCode, Json<Upload>), ApiError> {
    check(&app, &uploader, &s, 0).await?;
    // A link that only stopped because nobody watched it: back at the same
    // address, so it works again wherever it was posted.
    let revived = match &s.revive {
        Some(old) if revivable(&app, &uploader, old).await? => Some(old.clone()),
        _ => None,
    };
    let id = revived.clone().unwrap_or_else(ids::clip_id);
    let video_key = format!("clips/{id}/video.mp4");
    let thumb_key = s.thumb_size.map(|_| format!("clips/{id}/thumb.jpg"));
    let upload_id = app.storage.start_upload(&video_key).await.map_err(|e| ApiError::internal("bucket", e))?;
    let title = clean(&s.title, 200).unwrap_or_else(|| "Clip".into());
    let game = s.game.as_deref().and_then(|g| clean(g, 100));
    let added = db::add_clip(
        &app.db,
        &NewClip {
            id: &id,
            uploader_id: uploader.id,
            video_key: &video_key,
            thumb_key: thumb_key.as_deref(),
            upload_id: &upload_id,
            size: s.size,
            thumb_size: s.thumb_size,
            duration_ms: s.duration_ms,
            width: s.width,
            height: s.height,
            fps: s.fps,
            title: &title,
            game: game.as_deref(),
        },
    )
    .await;
    if let Err(e) = added {
        let _ = app.storage.abort_upload(&video_key, &upload_id).await;
        return Err(e.into());
    }
    if revived.is_some() {
        db::forget_stopped(&app.db, &id).await?;
    }

    let size = s.size as u64;
    let parts = app.storage.part_links(&video_key, &upload_id, size);
    let thumb = thumb_key.as_deref().zip(s.thumb_size).map(|(k, n)| app.storage.jpeg_link(k, n as u64).into());
    Ok((
        StatusCode::CREATED,
        Json(Upload {
            url: app.link(&id),
            id,
            part_size: storage::part_sizes(size)[0],
            parts: parts.into_iter().map(String::from).collect(),
            thumb,
            expires_in: UPLOAD_LINK_LIFE.as_secs(),
        }),
    ))
}

#[derive(Deserialize)]
pub struct Complete {
    etags: Vec<String>,
}

#[derive(Serialize)]
pub struct Shared {
    id: String,
    url: String,
}

pub async fn complete(
    State(app): State<Arc<App>>,
    uploader: Uploader,
    Path(id): Path<String>,
    Json(c): Json<Complete>,
) -> Result<Json<Shared>, ApiError> {
    let clip = own_clip(&app, &uploader, &id).await?;
    let url = app.link(&clip.id);
    if clip.is_ready() {
        return Ok(Json(Shared { id: clip.id, url }));
    }
    let Some(upload_id) = &clip.upload_id else {
        return Err(ApiError::internal("complete", format!("{id} is uploading with no upload id")));
    };
    if c.etags.len() != storage::part_sizes(clip.size as u64).len() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Not every part of the clip was uploaded."));
    }
    // A part that didn't arrive can be uploaded again, then this tried again.
    app.storage
        .finish_upload(&clip.video_key, upload_id, &c.etags)
        .await
        .map_err(|e| ApiError::new(StatusCode::CONFLICT, format!("The upload isn't complete ({e}).")))?;

    let movie = match playable(&app, &clip.video_key, clip.size).await? {
        Ok(movie) => movie,
        Err(why) => {
            tracing::warn!(clip = clip.id, why = %why, "refused: not a video a browser plays");
            app.hourly.count(Event::Refused);
            let _ = cleanup::remove(&app, &clip).await;
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "The clip didn't arrive as a video that plays in a browser. Share it again.",
            ));
        }
    };
    let has_thumb = match (&clip.thumb_key, clip.thumb_size) {
        (Some(key), Some(size)) => app.storage.size(key).await.ok().flatten() == Some(size as u64),
        _ => false,
    };
    db::mark_ready(&app.db, &clip.id, has_thumb).await?;
    app.hourly.count(Event::Share);
    tracing::info!(
        clip = clip.id,
        size = clip.size,
        width = movie.width,
        height = movie.height,
        ms = movie.duration_ms,
        "shared"
    );
    Ok(Json(Shared { id: clip.id, url }))
}

#[derive(Deserialize)]
pub struct Rename {
    title: String,
    game: Option<String>,
}

pub async fn rename(
    State(app): State<Arc<App>>,
    uploader: Uploader,
    Path(id): Path<String>,
    Json(r): Json<Rename>,
) -> Result<StatusCode, ApiError> {
    let clip = own_clip(&app, &uploader, &id).await?;
    let title = clean(&r.title, 200).unwrap_or_else(|| "Clip".into());
    let game = r.game.as_deref().and_then(|g| clean(g, 100));
    db::set_names(&app.db, &clip.id, &title, game.as_deref()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Start replacing a shared clip with a new version: as [`share`], for its
/// files. One already on its way is dropped for this one.
pub async fn replace(
    State(app): State<Arc<App>>,
    uploader: Uploader,
    Path(id): Path<String>,
    Json(s): Json<Share>,
) -> Result<(StatusCode, Json<Upload>), ApiError> {
    let clip = own_clip(&app, &uploader, &id).await?;
    if !clip.is_ready() {
        return Err(ApiError::new(StatusCode::CONFLICT, "It's still being shared. Try again once it's done."));
    }
    check(&app, &uploader, &s, clip.size).await?;
    if let Some(old) = db::replacement(&app.db, &clip.id).await? {
        cleanup::drop_replacement(&app, &old).await.map_err(|e| ApiError::internal("replace", e))?;
    }
    // New names: nothing that cached the old files' links is sent to these.
    let v = ids::clip_id();
    let video_key = format!("clips/{id}/{v}.mp4");
    let thumb_key = s.thumb_size.map(|_| format!("clips/{id}/{v}.jpg"));
    let upload_id = app.storage.start_upload(&video_key).await.map_err(|e| ApiError::internal("bucket", e))?;
    let title = clean(&s.title, 200).unwrap_or_else(|| "Clip".into());
    let game = s.game.as_deref().and_then(|g| clean(g, 100));
    let added = db::add_replacement(
        &app.db,
        &NewClip {
            id: &clip.id,
            uploader_id: uploader.id,
            video_key: &video_key,
            thumb_key: thumb_key.as_deref(),
            upload_id: &upload_id,
            size: s.size,
            thumb_size: s.thumb_size,
            duration_ms: s.duration_ms,
            width: s.width,
            height: s.height,
            fps: s.fps,
            title: &title,
            game: game.as_deref(),
        },
    )
    .await;
    if let Err(e) = added {
        let _ = app.storage.abort_upload(&video_key, &upload_id).await;
        return Err(e.into());
    }
    let size = s.size as u64;
    let parts = app.storage.part_links(&video_key, &upload_id, size);
    let thumb = thumb_key.as_deref().zip(s.thumb_size).map(|(k, n)| app.storage.jpeg_link(k, n as u64).into());
    Ok((
        StatusCode::CREATED,
        Json(Upload {
            url: app.link(&clip.id),
            id: clip.id,
            part_size: storage::part_sizes(size)[0],
            parts: parts.into_iter().map(String::from).collect(),
            thumb,
            expires_in: UPLOAD_LINK_LIFE.as_secs(),
        }),
    ))
}

/// The new version is uploaded: check it, and the link plays it from now on.
pub async fn finish_replace(
    State(app): State<Arc<App>>,
    uploader: Uploader,
    Path(id): Path<String>,
    Json(c): Json<Complete>,
) -> Result<Json<Shared>, ApiError> {
    let clip = own_clip(&app, &uploader, &id).await?;
    let url = app.link(&clip.id);
    // Not 404: to the app that means the clip is gone.
    let Some(r) = db::replacement(&app.db, &clip.id).await? else {
        return Err(ApiError::new(StatusCode::CONFLICT, "No new version of it is being uploaded."));
    };
    if c.etags.len() != storage::part_sizes(r.size as u64).len() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Not every part of the clip was uploaded."));
    }
    app.storage
        .finish_upload(&r.video_key, &r.upload_id, &c.etags)
        .await
        .map_err(|e| ApiError::new(StatusCode::CONFLICT, format!("The upload isn't complete ({e}).")))?;
    let movie = match playable(&app, &r.video_key, r.size).await? {
        Ok(movie) => movie,
        Err(why) => {
            tracing::warn!(clip = clip.id, why = %why, "refused a new version: not a video a browser plays");
            let _ = cleanup::drop_replacement(&app, &r).await;
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "The new version didn't arrive as a video that plays in a browser. Try again.",
            ));
        }
    };
    let has_thumb = match (&r.thumb_key, r.thumb_size) {
        (Some(key), Some(size)) => app.storage.size(key).await.ok().flatten() == Some(size as u64),
        _ => false,
    };
    db::apply_replacement(&app.db, &clip.id, has_thumb, KEEP_REPLACED_SECS).await?;
    tracing::info!(
        clip = clip.id,
        size = r.size,
        width = movie.width,
        height = movie.height,
        ms = movie.duration_ms,
        "replaced"
    );
    Ok(Json(Shared { id: clip.id, url }))
}

pub async fn unshare(
    State(app): State<Arc<App>>,
    uploader: Uploader,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let clip = own_clip(&app, &uploader, &id).await?;
    cleanup::stop(&app, &clip, "unshared").await.map_err(|e| ApiError::internal("unshare", e))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub struct Listed {
    id: String,
    url: String,
    title: String,
    /// `uploading` or `ready`.
    state: String,
    size: i64,
    views: i64,
    created_at: String,
    /// When its link stops working unless someone watches it before then;
    /// `None` when it never does (a plan, or no retention).
    stops_at: Option<String>,
}

/// When `clip`'s link stops working if nobody watches it: 90 days (the
/// retention) after its last view, or after its account's plan ended if
/// that was later. Never, with a plan.
fn stops_at(app: &App, clip: &db::Clip, account: Option<&accounts::Account>) -> Option<time::OffsetDateTime> {
    let days = app.config.retention_days?;
    if !clip.is_ready() || account.is_some_and(|a| a.plan().is_some()) {
        return None;
    }
    let seen = clip.last_viewed_at.or(clip.ready_at)?;
    let from = match account.and_then(|a| a.plan_ended_at) {
        Some(ended) if ended > seen => ended,
        _ => seen,
    };
    Some(from + time::Duration::days(i64::from(days)))
}

/// `10 GB`, `500 GB`, `1 TB`, from bytes counted either way.
fn gigabytes(bytes: i64) -> String {
    if bytes % (1 << 30) == 0 {
        return format!("{} GB", bytes >> 30);
    }
    crate::billing::storage(bytes)
}

pub async fn list(State(app): State<Arc<App>>, uploader: Uploader) -> Result<Json<Vec<Listed>>, ApiError> {
    let (clips, account) = match uploader.account {
        Some(a) => (db::clips_of_account(&app.db, a).await?, accounts::account(&app.db, a).await?),
        None => (db::clips_of(&app.db, uploader.id).await?, None),
    };
    let stops = |c: &db::Clip| stops_at(&app, c, account.as_ref()).and_then(|t| t.format(&Rfc3339).ok());
    Ok(Json(
        clips
            .into_iter()
            .map(|c| Listed {
                stops_at: stops(&c),
                url: app.link(&c.id),
                created_at: c.created_at.format(&Rfc3339).unwrap_or_default(),
                id: c.id,
                title: c.title,
                state: c.state,
                size: c.size,
                views: c.views,
            })
            .collect(),
    ))
}

/// Whether link `id` stopped only because nobody watched it, and was this
/// uploader's (or their account's): it can have its address back.
async fn revivable(app: &App, uploader: &Uploader, id: &str) -> Result<bool, ApiError> {
    if !ids::is_clip_id(id) || db::clip(&app.db, id).await?.is_some() {
        return Ok(false);
    }
    match db::stopped(&app.db, id).await? {
        Some((by, reason)) if reason == "unwatched" => owns(app, uploader, by).await,
        _ => Ok(false),
    }
}

/// Whether `uploader_id`'s clips are this uploader's to deal with: its own,
/// or its account's.
async fn owns(app: &App, uploader: &Uploader, uploader_id: i64) -> Result<bool, ApiError> {
    if uploader_id == uploader.id {
        return Ok(true);
    }
    Ok(match uploader.account {
        Some(a) => accounts::uploader_account(&app.db, uploader_id).await? == Some(a),
        None => false,
    })
}

#[derive(Serialize)]
pub struct LinkState {
    /// `uploading`, `ready`, or `gone`.
    state: String,
    views: Option<i64>,
    /// Why it's gone: `unshared`, `unwatched`, `taken_down`.
    reason: Option<String>,
}

/// How one of this app's links is: there (and watched how often), or gone
/// and why.
pub async fn state(
    State(app): State<Arc<App>>,
    uploader: Uploader,
    Path(id): Path<String>,
) -> Result<Json<LinkState>, ApiError> {
    if let Ok(clip) = own_clip(&app, &uploader, &id).await {
        return Ok(Json(LinkState { state: clip.state.clone(), views: Some(clip.views), reason: None }));
    }
    match db::stopped(&app.db, &id).await? {
        Some((by, reason)) if owns(&app, &uploader, by).await? => {
            Ok(Json(LinkState { state: "gone".into(), views: None, reason: Some(reason) }))
        }
        _ => Err(ApiError::new(StatusCode::NOT_FOUND, "That clip isn't shared.")),
    }
}

/// The uploader's own clip `id` (or their account's); someone else's is
/// as good as not there.
async fn own_clip(app: &App, uploader: &Uploader, id: &str) -> Result<db::Clip, ApiError> {
    let not_found = || ApiError::new(StatusCode::NOT_FOUND, "That clip isn't shared.");
    if !ids::is_clip_id(id) {
        return Err(not_found());
    }
    let clip = db::clip(&app.db, id).await?.ok_or_else(not_found)?;
    if clip.uploader_id == uploader.id {
        return Ok(clip);
    }
    match uploader.account {
        Some(a) if accounts::uploader_account(&app.db, clip.uploader_id).await? == Some(a) => Ok(clip),
        _ => Err(not_found()),
    }
}

/// Whether a file starts like an MP4 (or MOV): a box, then `ftyp`.
/// Whether the uploaded file at `key` is all there (`size` bytes) and a
/// video a browser plays (see `video`): what it is, or why it's refused.
/// One the bucket can't read is our fault, not the file's.
async fn playable(app: &App, key: &str, size: i64) -> Result<Result<video::Movie, String>, ApiError> {
    let stored = app.storage.size(key).await.map_err(|e| ApiError::internal("bucket", e))?;
    if stored != Some(size as u64) {
        return Ok(Err("it isn't all there".into()));
    }
    match video::check(size as u64, |from, len| app.storage.read(key, from, len)).await {
        Ok(movie) => Ok(Ok(movie)),
        Err(video::Refused::Not(why)) => Ok(Err(why)),
        Err(video::Refused::Read(e)) => Err(ApiError::internal("bucket", e)),
    }
}

/// Text from the app, made fit to show: control characters out, runs of
/// spaces as one, at most `max` characters. `None` when nothing's left.
fn clean(s: &str, max: usize) -> Option<String> {
    let words: Vec<&str> = s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect();
    let mut out = words.join(" ");
    if let Some((i, _)) = out.char_indices().nth(max) {
        out.truncate(i);
        out.truncate(out.trim_end().len());
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_cleaned() {
        assert_eq!(clean("  Ace   on\tMirage\n", 200).as_deref(), Some("Ace on Mirage"));
        assert_eq!(clean("a\u{0}b", 200).as_deref(), Some("a b"));
        assert_eq!(clean(" \n ", 200), None);
        assert_eq!(clean("ééééé", 3).as_deref(), Some("ééé"));
        assert_eq!(clean("ab cd", 3).as_deref(), Some("ab"));
    }
}
