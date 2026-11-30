//! HasteClip's API: share links for clips, at `clips.hasteclip.com` (the
//! pages people open) and `api.hasteclip.com` (what the app talks to), and
//! accounts, at `account.hasteclip.com` (signing in, plans). One server for
//! all three; see `api.rs`, `pages.rs`, `account_api.rs` and
//! `account_pages.rs`.
//!
//! `hasteclip-api` serves; `hasteclip-api <command>` is for dealing with
//! reports (see `admin.rs`). Either way the database is brought up to date
//! first (`migrations/`).

mod account_api;
mod account_pages;
mod admin;
mod api;
mod auth;
mod billing;
mod cleanup;
mod config;
mod crypt;
mod db;
mod email;
mod hourly;
mod ids;
mod limits;
mod pages;
mod status;
mod storage;
mod video;
mod views;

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
    });

    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        return admin::run(&app, &args).await;
    }

    if let Err(e) = app.storage.prepare().await {
        tracing::warn!("bucket: {e}");
    }
    cleanup::spawn(app.clone());

    // Signing up is rare (once per app), so it's held tightest; reports
    // next; the rest is a few calls per shared clip.
    let sign_ups = limits::limit(Duration::from_secs(10 * 60), 5);
    let reports = limits::limit(Duration::from_secs(60), 5);
    let calls = limits::limit(Duration::from_millis(500), 30);
    // Sign-in emails (and the address's own hourly limit, in `auth.rs`), and
    // tries at codes (each code has its own five, too).
    let emails = limits::limit(Duration::from_secs(60), 10);
    let codes = limits::limit(Duration::from_secs(5), 20);
    limits::spawn_cleanup(vec![sign_ups.clone(), reports.clone(), calls.clone(), emails.clone(), codes.clone()]);

    let account = Router::new()
        .route("/", get(account_pages::home))
        .route("/login", get(account_pages::login_page).post(account_pages::login).layer(limits::layer(&emails)))
        .route("/login/code", get(account_pages::code_page).post(account_pages::code).layer(limits::layer(&codes)))
        .route("/login/resend", post(account_pages::resend).layer(limits::layer(&emails)))
        .route("/login/email", get(account_pages::email_link).layer(limits::layer(&codes)))
        .route("/authorize", get(account_pages::authorize).layer(limits::layer(&calls)))
        .route("/authorize/{id}", get(account_pages::confirm_page).post(account_pages::confirm))
        .route("/done", get(account_pages::done))
        .route("/oauth/{provider}", get(account_pages::oauth_start).layer(limits::layer(&calls)))
        .route("/oauth/{provider}/callback", get(account_pages::oauth_back))
        .route("/sign-out", post(account_pages::sign_out))
        .route("/sessions/{id}/sign-out", post(account_pages::sign_out_session))
        .route("/unlink/{provider}", post(account_pages::unlink))
        .route("/plans", get(account_pages::plans_page))
        .route("/thanks", get(account_pages::thanks))
        .route("/billing/checkout", post(account_pages::checkout).layer(limits::layer(&calls)))
        .route("/billing/manage", post(account_pages::manage).layer(limits::layer(&calls)))
        .route("/delete", get(account_pages::delete_page).post(account_pages::delete))
        .route("/static/{name}", get(pages::asset));

    let router = Router::new()
        .route("/v1/uploaders", post(api::sign_up).layer(limits::layer(&sign_ups)))
        .merge(
            Router::new()
                .route("/v1/clips", post(api::share).get(api::list))
                .route("/v1/clips/{id}/complete", post(api::complete))
                .route("/v1/clips/{id}", axum::routing::delete(api::unshare).patch(api::rename))
                .route("/v1/clips/{id}/replace", post(api::replace))
                .route("/v1/clips/{id}/replace/complete", post(api::finish_replace))
                .route("/v1/auth/sign-out", post(account_api::sign_out))
                .route("/v1/me", get(account_api::me))
                .route("/v1/plans", get(account_api::plans))
                .route("/v1/billing/checkout", post(account_api::checkout))
                .route("/v1/billing/manage", post(account_api::manage))
                .layer(limits::layer(&calls)),
        )
        .route("/v1/auth/token", post(account_api::token).layer(limits::layer(&codes)))
        .route("/v1/billing/webhook", post(account_api::webhook))
        .nest("/_account", account)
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
        .with_graceful_shutdown(stopped())
        .await
        .map_err(|e| e.to_string())?;
    // Don't lose the last half minute of views and totals.
    app.views.write(&app.db).await;
    app.hourly.write(&app.db).await;
    Ok(())
}

/// Requests to the account host go to the account pages (mounted at
/// `/_account`); nothing else reaches them, so their cookies are only ever
/// set and sent there.
async fn by_host(State(app): State<Arc<App>>, mut req: Request, next: Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    let to_account = host.eq_ignore_ascii_case(&app.config.account_host);
    let path = req.uri().path();
    if path == "/_account" || path.starts_with("/_account/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    if to_account {
        let moved = match (path, req.uri().query()) {
            ("/", None) => "/_account".to_owned(),
            ("/", Some(q)) => format!("/_account?{q}"),
            (p, None) => format!("/_account{p}"),
            (p, Some(q)) => format!("/_account{p}?{q}"),
        };
        match moved.parse::<Uri>() {
            Ok(uri) => *req.uri_mut() = uri,
            Err(_) => return StatusCode::BAD_REQUEST.into_response(),
        }
    }
    next.run(req).await
}

/// Ctrl+C, or SIGTERM from Docker when Coolify stops or replaces us.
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
