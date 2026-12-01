//! HasteClip's API: share links for clips, at `clips.hasteclip.com` (the
//! pages people open) and `api.hasteclip.com` (what the desktop app talks
//! to), and the web app, at `clips.hasteclip.com` (signing in, the account,
//! plans). One server for all three; see `api.rs`, `pages.rs`,
//! `account_api.rs` and `web.rs`.
//!
//! `hasteclip-api` serves; `hasteclip-api <command>` is for dealing with
//! reports (see `admin.rs`). Either way the database is brought up to date
//! first (`migrations/`).

mod account_api;
mod admin;
mod api;
mod auth;
mod billing;
mod changes;
mod cleanup;
mod cloud;
mod collections;
mod config;
mod crypt;
mod db;
mod email;
mod games;
mod hourly;
mod ids;
mod limits;
mod pages;
mod status;
mod storage;
mod video;
mod views;
mod web;

use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Router, ServiceExt};
use sqlx::postgres::PgPoolOptions;
use tower::Layer;

use crate::config::Config;
use crate::hourly::Hourly;
use crate::status::Status;
use crate::storage::Storage;
use crate::views::Views;

pub struct App {
    pub config: Config,
    pub db: sqlx::PgPool,
    pub storage: Storage,
    pub views: Views,
    /// Totals per hour, for the status page's charts.
    pub hourly: Hourly,
    /// `/readyz` and `/stats`, reused for a while.
    pub status: Status,
    /// For the report webhook, the app's downloads on the stats page,
    /// email, Stripe, Google and Discord.
    pub http: reqwest::Client,
    /// Stripe's prices, found once.
    pub prices: billing::Prices,
    /// Games' icons, from Discord's list (see `games.rs`).
    pub games: games::Games,
    /// Requests waiting for their accounts' cloud to change (`changes.rs`).
    pub changes: Arc<changes::Changes>,
}

impl App {
    /// A link on the share site: `link("aB3xY9k2Qp")` is the clip's page.
    pub fn link(&self, path: &str) -> String {
        format!("{}/{path}", self.config.share_url)
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,sqlx=warn".into()),
        )
        .init();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let config = Config::from_env()?;
    let db = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&config.database_url)
        .await
        .map_err(|e| format!("database: {e}"))?;
    sqlx::migrate!().run(&db).await.map_err(|e| format!("migrations: {e}"))?;
    let storage = Storage::new(&config.s3)?;
    let http = reqwest::Client::builder().timeout(Duration::from_secs(10)).build().map_err(|e| e.to_string())?;
    let app = Arc::new(App {
        config,
        db,
        storage,
        views: Views::default(),
        hourly: Hourly::default(),
        status: Status::default(),
        http,
        prices: billing::Prices::default(),
        games: games::Games::default(),
        changes: Arc::default(),
    });

    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        return admin::run(&app, &args).await;
    }

    if let Err(e) = app.storage.prepare().await {
        tracing::warn!("bucket: {e}");
    }
    cleanup::spawn(app.clone());
    changes::listen(app.db.clone(), app.changes.clone());

    // Signing up is rare (once per app), so it's held tightest; reports
    // next; the rest is a few calls per shared clip.
    let sign_ups = limits::limit(Duration::from_secs(10 * 60), 5);
    let reports = limits::limit(Duration::from_secs(60), 5);
    let calls = limits::limit(Duration::from_millis(500), 30);
    // Sign-in emails (and the address's own hourly limit, in `auth.rs`), and
    // tries at codes (each code has its own five, too).
    let emails = limits::limit(Duration::from_secs(60), 10);
    let codes = limits::limit(Duration::from_secs(5), 20);
    // What signed-in computers do (the app's cloud, links and account): a
    // computer signing in to a big library asks for its clips' pictures, its
    // backups go up, and many can share an address (a home, a phone
    // network's). So each computer is counted on its own, and an address
    // only against floods, well above what a home's computers do together.
    let per_computer = limits::limit_by(limits::Caller, Duration::from_millis(250), 120);
    let per_address = limits::limit(Duration::from_millis(50), 600);
    limits::spawn_cleanup(
        vec![sign_ups.clone(), reports.clone(), calls.clone(), emails.clone(), codes.clone(), per_address.clone()],
        vec![per_computer.clone()],
    );

    // The web app (clips.hasteclip.com): its JSON, the steps that are the
    // server's own, then its files (any other address is its page).
    let web = Router::new()
        .route("/api/config", get(web::config))
        .route("/api/account", get(web::account))
        .route("/api/account/delete", post(web::delete))
        .route("/api/login", post(web::send_code).layer(limits::layer(&emails)))
        .route("/api/login/code", post(web::check_code).layer(limits::layer(&codes)))
        .route("/api/requests/{id}", get(web::request).layer(limits::layer(&calls)))
        .route("/api/requests/{id}/allow", post(web::allow))
        .route("/api/sign-out", post(web::sign_out))
        .route("/api/sessions/{id}/sign-out", post(web::sign_out_session))
        .route("/api/identities/{provider}/unlink", post(web::unlink))
        .route("/api/billing/checkout", post(web::checkout).layer(limits::layer(&calls)))
        .route("/api/billing/manage", post(web::manage).layer(limits::layer(&calls)))
        .route("/api/billing/switch", post(web::switch).layer(limits::layer(&calls)))
        .route("/api/billing/keep", post(web::keep).layer(limits::layer(&calls)))
        .route("/api/cloud", get(web::cloud_storage))
        .route("/api/cloud/clips", get(web::cloud_clips))
        .route("/api/cloud/changes", get(web::cloud_changes))
        .route("/api/cloud/clips/{id}", axum::routing::patch(web::cloud_change).delete(web::cloud_delete))
        .route("/api/cloud/clips/{id}/thumb", get(web::cloud_thumb))
        .route("/api/cloud/clips/{id}/wave", get(web::cloud_wave))
        .route("/api/games/{folder}/icon", get(web::game_icon))
        .route("/api/cloud/collections", get(web::cloud_collections))
        .route(
            "/api/cloud/collections/{id}",
            axum::routing::put(web::cloud_collection_put).delete(web::cloud_collection_delete),
        )
        .route("/api/cloud/clips/{id}/video", get(web::cloud_video))
        .route("/api/cloud/clips/{id}/download", get(web::cloud_download))
        .route(
            "/api/cloud/clips/{id}/link",
            post(web::cloud_link).delete(web::cloud_unlink).layer(limits::layer(&calls)),
        )
        .route("/api/cloud/clips/{id}/restore", post(web::cloud_restore))
        .route("/api/{*rest}", axum::routing::any(web::no_such_api))
        .route("/authorize", get(web::authorize).layer(limits::layer(&calls)))
        .route("/login/email", get(web::email_link).layer(limits::layer(&codes)))
        .route("/oauth/{provider}", get(web::oauth_start).layer(limits::layer(&calls)))
        .route("/oauth/{provider}/callback", get(web::oauth_back))
        .route("/static/{name}", get(pages::asset))
        // Its own route, not just the fallback: `/_app` itself would be
        // taken for a clip's page.
        .route("/", get(web::files))
        .fallback(web::files);

    let router = Router::new()
        .route("/v1/uploaders", post(api::sign_up).layer(limits::layer(&sign_ups)))
        .merge(
            Router::new()
                .route("/v1/clips", post(api::share).get(api::list))
                .route("/v1/clips/{id}/complete", post(api::complete))
                .route("/v1/clips/{id}", axum::routing::get(api::state).delete(api::unshare).patch(api::rename))
                .route("/v1/clips/{id}/replace", post(api::replace))
                .route("/v1/clips/{id}/replace/complete", post(api::finish_replace))
                .route("/v1/auth/sign-out", post(account_api::sign_out))
                .route("/v1/me", get(account_api::me))
                .route("/v1/plans", get(account_api::plans))
                .route("/v1/billing/checkout", post(account_api::checkout))
                .route("/v1/billing/manage", post(account_api::manage))
                .route("/v1/billing/switch", post(account_api::switch))
                .route("/v1/billing/keep", post(account_api::keep))
                .route("/v1/cloud", get(cloud::storage))
                .route("/v1/cloud/clips", get(cloud::list).post(cloud::create))
                .route("/v1/cloud/clips/{id}", axum::routing::patch(cloud::rename).delete(cloud::delete))
                .route("/v1/cloud/clips/{id}/complete", post(cloud::complete))
                .route("/v1/cloud/clips/{id}/download", get(cloud::download))
                .route("/v1/cloud/clips/{id}/thumb", get(cloud::thumb))
                .route("/v1/cloud/clips/{id}/wave", axum::routing::put(cloud::put_wave))
                .route("/v1/cloud/held", axum::routing::put(cloud::put_held))
                .route("/v1/cloud/changes", get(changes::changes))
                .route("/v1/cloud/collections", get(collections::list))
                .route("/v1/cloud/collections/{id}", axum::routing::put(collections::set).delete(collections::delete))
                .route("/v1/cloud/clips/{id}/restore", post(cloud::restore))
                .route("/v1/cloud/clips/{id}/link", post(cloud::link))
                .route("/v1/cloud/clips/{id}/play", post(cloud::play_links))
                .route("/v1/cloud/play/{id}/{which}", get(cloud::played))
                .layer(limits::layer(&per_computer))
                .layer(limits::layer(&per_address)),
        )
        .route("/v1/auth/token", post(account_api::token).layer(limits::layer(&codes)))
        .route("/v1/billing/webhook", post(account_api::webhook))
        .nest("/_app", web)
        .route("/{id}/report", get(pages::report_form).post(pages::report).layer(limits::layer(&reports)))
        .route("/", get(pages::home))
        .route("/healthz", get(pages::health))
        .route("/readyz", get(status::ready))
        .route("/stats", get(status::stats_page))
        .route("/stats.json", get(status::stats))
        .route("/static/{name}", get(pages::asset))
        .route("/{name}", get(pages::clip))
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .with_state(app.clone());
    let service = axum::middleware::from_fn_with_state(app.clone(), by_host).layer(router);

    let addr = SocketAddr::from(([0, 0, 0, 0], app.config.port));
    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| format!("listen on {addr}: {e}"))?;
    tracing::info!("listening on {addr}");
    axum::serve(listener, service.into_make_service_with_connect_info::<SocketAddr>())
        // Requests waiting for changes answer at once, not when their wait's up.
        .with_graceful_shutdown({
            let changes = app.changes.clone();
            async move {
                stopped().await;
                changes.stop();
            }
        })
        .await
        .map_err(|e| e.to_string())?;
    // Don't lose the last half minute of views and totals.
    app.views.write(&app.db).await;
    app.hourly.write(&app.db).await;
    Ok(())
}

/// Requests to the web app's host go to the web app (mounted at `/_app`);
/// nothing else reaches it, so its cookies are only ever set and sent there.
async fn by_host(State(app): State<Arc<App>>, mut req: Request, next: Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    let path = req.uri().path();
    // One site (the web app on the share pages' host): shared clips' pages
    // and the API keep their addresses there.
    let to_app = host.eq_ignore_ascii_case(&app.config.app_host) && !(app.config.one_site && shared_path(path));
    if path == "/_app" || path.starts_with("/_app/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    if to_app {
        let moved = match (path, req.uri().query()) {
            ("/", None) => "/_app".to_owned(),
            ("/", Some(q)) => format!("/_app?{q}"),
            (p, None) => format!("/_app{p}"),
            (p, Some(q)) => format!("/_app{p}?{q}"),
        };
        match moved.parse::<Uri>() {
            Ok(uri) => *req.uri_mut() = uri,
            Err(_) => return StatusCode::BAD_REQUEST.into_response(),
        }
    }
    next.run(req).await
}

/// Ctrl+C, or SIGTERM from Docker when Coolify stops or replaces us.
/// What stays the share pages' and the API's on one site: a shared clip's
/// page, its file and picture, and its report form (`/<id>`, `/<id>.mp4`,
/// `/<id>.jpg`, `/<id>/report`), the API (`/v1/`), and the health and stats
/// pages. Clip ids are ten letters and digits, which no page of the web app
/// is.
fn shared_path(path: &str) -> bool {
    if path.starts_with("/v1/") || matches!(path, "/healthz" | "/readyz" | "/stats" | "/stats.json") {
        return true;
    }
    let rest = path.strip_prefix('/').unwrap_or(path);
    let (name, after) = rest.split_once('/').unwrap_or((rest, ""));
    let id = name.strip_suffix(".mp4").or_else(|| name.strip_suffix(".jpg")).unwrap_or(name);
    ids::is_clip_id(id) && (after.is_empty() && !id.is_empty() || after == "report" && id == name)
}

async fn stopped() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = term => {},
    }
    tracing::info!("stopping");
}

#[cfg(test)]
mod tests {
    use super::shared_path;

    #[test]
    fn one_site_keeps_shared_clips_and_the_api_theirs() {
        for p in [
            "/aB3xY9k2Qp",
            "/aB3xY9k2Qp.mp4",
            "/aB3xY9k2Qp.jpg",
            "/aB3xY9k2Qp/report",
            "/v1/cloud/clips",
            "/healthz",
            "/stats.json",
        ] {
            assert!(shared_path(p), "{p} is the share pages' or the API's");
        }
        for p in [
            "/",
            "/account",
            "/plans",
            "/login",
            "/login/code",
            "/clips/aB3xY9k2Qp",
            "/collections/x",
            "/api/cloud",
            "/static/glyph.svg",
            "/authorize",
            "/aB3xY9k2Qp.mp4/report",
            "/aB3xY9k2Q",
            "/deleted",
            "/assets/index.js",
        ] {
            assert!(!shared_path(p), "{p} is the web app's");
        }
    }
}
