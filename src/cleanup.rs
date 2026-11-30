//! Removing clips (unshared, taken down, expired, or never finished
//! uploading), and the hourly sweep that finds the last two, new versions
//! that never finished uploading, and the files of replaced versions.

use std::sync::Arc;
use std::time::Duration;

use crate::App;
use crate::db::{self, Clip, Replacement};
use crate::hourly::Event;

/// Delete a clip's files, then the clip. Files go first: if deleting one
/// fails, the clip stays so it can be tried again, and nothing lingers in
/// the bucket unnoticed. A new version on its way goes too.
pub async fn remove(app: &App, clip: &Clip) -> Result<(), String> {
    // A cloud clip's link: its files are the cloud clip's, and stay.
    if clip.cloud_clip_id.is_some() {
        db::delete_clip(&app.db, &clip.id).await.map_err(|e| e.to_string())?;
        app.hourly.count(Event::Removed);
        return Ok(());
    }
    if let Some(r) = db::replacement(&app.db, &clip.id).await.map_err(|e| e.to_string())? {
        drop_replacement(app, &r).await?;
    }
    if let Some(upload_id) = &clip.upload_id {
        app.storage.abort_upload(&clip.video_key, upload_id).await?;
    }
    app.storage.delete(&clip.video_key).await?;
    if let Some(thumb) = &clip.thumb_key {
        app.storage.delete(thumb).await?;
    }
    db::delete_clip(&app.db, &clip.id).await.map_err(|e| e.to_string())?;
    // An upload that never finished was never shared, so it doesn't count.
    if clip.is_ready() {
        app.hourly.count(Event::Removed);
    }
    Ok(())
}

/// Stop a shared clip's link for `reason` (`unshared`, `unwatched`,
/// `taken_down`): removed, and the reason kept for its owner's app.
pub async fn stop(app: &App, clip: &Clip, reason: &str) -> Result<(), String> {
    if clip.is_ready() {
        db::add_stopped(&app.db, &clip.id, clip.uploader_id, reason).await.map_err(|e| e.to_string())?;
    }
    remove(app, clip).await
}

/// Give up on a clip's new version: its upload (or what it uploaded), its
/// thumbnail, and it. The clip stays as it was.
pub async fn drop_replacement(app: &App, r: &Replacement) -> Result<(), String> {
    app.storage.abort_upload(&r.video_key, &r.upload_id).await?;
    app.storage.delete(&r.video_key).await?;
    if let Some(thumb) = &r.thumb_key {
        app.storage.delete(thumb).await?;
    }
    db::delete_replacement(&app.db, &r.clip_id).await.map_err(|e| e.to_string())
}

/// Write views and the hour's totals every 30 seconds, and sweep every hour,
/// until the server stops.
pub fn spawn(app: Arc<App>) {
    let views = app.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        loop {
            tick.tick().await;
            views.views.write(&views.db).await;
            views.hourly.write(&views.db).await;
        }
    });
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60 * 60));
        loop {
            tick.tick().await;
            sweep(&app).await;
        }
    });
}

async fn sweep(app: &App) {
    if let Err(e) = db::accounts::forget_expired(&app.db).await {
        tracing::warn!("sweep: sign-ins: {e}");
    }
    // Cloud clips out of Recently deleted, never finished, or of a plan that
    // ended 90 days ago.
    if app.config.master_key.is_some() {
        match db::cloud::due(&app.db).await {
            Ok(due) => {
                for c in &due {
                    if let Err(e) = crate::cloud::purge(app, c).await {
                        tracing::warn!(clip = c.id, "sweep: couldn't delete a cloud clip: {e}");
                    }
                }
                if !due.is_empty() {
                    tracing::info!(cloud = due.len(), "swept the cloud");
                }
            }
            Err(e) => tracing::warn!("sweep: cloud: {e}"),
        }
    }
    let stale = db::stale_uploads(&app.db).await;
    let unwatched = match app.config.retention_days {
        Some(days) => db::unwatched(&app.db, days).await,
        None => Ok(Vec::new()),
    };
    let (stale, unwatched) = match (stale, unwatched) {
        (Ok(s), Ok(u)) => (s, u),
        (Err(e), _) | (_, Err(e)) => return tracing::warn!("sweep: {e}"),
    };
    let mut removed = 0;
    for clip in &stale {
        match remove(app, clip).await {
            Ok(()) => removed += 1,
            Err(e) => tracing::warn!(clip = clip.id, "sweep: couldn't remove: {e}"),
        }
    }
    for clip in &unwatched {
        match stop(app, clip, "unwatched").await {
            Ok(()) => removed += 1,
            Err(e) => tracing::warn!(clip = clip.id, "sweep: couldn't remove: {e}"),
        }
    }
    if removed > 0 {
        tracing::info!(stale = stale.len(), unwatched = unwatched.len(), removed, "swept");
    }
    match db::stale_replacements(&app.db).await {
        Ok(stale) => {
            for r in &stale {
                if let Err(e) = drop_replacement(app, r).await {
                    tracing::warn!(clip = r.clip_id, "sweep: couldn't drop a new version: {e}");
                }
            }
        }
        Err(e) => tracing::warn!("sweep: {e}"),
    }
    match db::due_retired(&app.db).await {
        Ok(keys) => {
            for key in &keys {
                let done = match app.storage.delete(key).await {
                    Ok(()) => db::forget_retired(&app.db, key).await.map_err(|e| e.to_string()),
                    Err(e) => Err(e),
                };
                if let Err(e) = done {
                    tracing::warn!(key, "sweep: couldn't delete a replaced file: {e}");
                }
            }
        }
        Err(e) => tracing::warn!("sweep: {e}"),
    }
}
