//! What people open: a clip's page (`/<id>`), its video (`/<id>.mp4`,
//! passed on from the bucket) and thumbnail (`/<id>.jpg`, which sends you on
//! to the bucket), and the report form. No cookies, nothing tracked but a
//! view count, and no scripts but one: a cloud clip's page has the player's
//! own (`static/clip.js`, in the page), which picks between the clip itself
//! and its lighter version.
//!
//! The page's head is what a link shows in a chat: Discord plays the video
//! right there from its `og:video` and `twitter:player` tags (as FxEmbed's
//! do), with the clip's name, its game and length. No theme colour, so the
//! line down its side is Discord's own, plain.

use std::sync::{Arc, LazyLock};

use askama::Template;
use axum::Form;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use time::macros::format_description;

use crate::cloud::Which;
use crate::db::{self, Clip};
use crate::hourly::Event;
use crate::storage::WATCH_LINK_CACHE;
use crate::{App, ids};

const SITE: &str = "https://hasteclip.com";

pub async fn home() -> Redirect {
    Redirect::permanent(SITE)
}

pub async fn health() -> &'static str {
    "ok"
}

/// `/<id>`, `/<id>.mp4` or `/<id>.jpg`.
pub async fn clip(
    State(app): State<Arc<App>>,
    method: Method,
    headers: HeaderMap,
    uri: axum::http::Uri,
    Path(name): Path<String>,
) -> Response {
    // A cloud clip's file: the clip itself (`q=original`, or `original=1`
    // as pages had it), its lighter version (`q=light`), or by default the
    // one its link plays (what chats get). A player switching between them
    // (`switch=1`) isn't another play.
    let asked = |p: &str| uri.query().is_some_and(|q| q.split('&').any(|x| x == p));
    let original = asked("q=original") || asked("original=1");
    let light = asked("q=light");
    let switched = asked("switch=1");
    let (id, file) = match name.rsplit_once('.') {
        Some((id, "mp4")) => (id, Some(File::Video)),
        Some((id, "jpg")) => (id, Some(File::Thumb)),
        Some(_) => return gone(),
        None => (name.as_str(), None),
    };
    let clip = match ready_clip(&app, id).await {
        Ok(Some(clip)) => clip,
        Ok(None) => return gone(),
        Err(e) => return e.into_response(),
    };
    // A cloud clip's link: gone while the clip's in Recently deleted.
    let cloud = match &clip.cloud_clip_id {
        None => None,
        Some(cid) => match db::cloud::get(&app.db, cid).await {
            Ok(Some(c)) if c.is_ready() && c.deleted_at.is_none() => Some(c),
            Ok(_) => return gone(),
            Err(e) => {
                tracing::error!("cloud clip {cid}: {e}");
                return Broken.into_response();
            }
        },
    };
    match (file, &cloud) {
        (Some(file), _) if method == Method::HEAD => look(&clip, file),
        (Some(File::Video), Some(c)) => {
            if !switched {
                count_play(&app, &clip, &headers);
            }
            let web = !original && c.web_key.is_some() && (light || c.link_plays_web());
            crate::cloud::play_file(&app, c, if web { Which::Web } else { Which::Video }, &headers).await
        }
        (Some(File::Thumb), Some(c)) => match crate::cloud::decrypted_thumb(&app, c).await {
            Ok(Some(jpeg)) => {
                ([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "public, max-age=3600")], jpeg)
                    .into_response()
            }
            Ok(None) => gone(),
            Err(e) => e.into_response(),
        },
        (Some(File::Video), None) => play(&app, &clip, &headers).await,
        (Some(file), None) => watch(&app, &clip, file),
        (None, _) => {
            // A HEAD isn't someone opening the page: a link checker, or the
            // status page making sure clips' pages work.
            if method != Method::HEAD {
                app.views.page(&clip.id);
                app.hourly.count(Event::Open);
            }
            let p = ClipPage::new(&app, &clip, cloud.as_ref(), original);
            let script = p.versions.is_some().then(|| CLIP_JS_HASH.as_str());
            render(&p, Some(&app.storage.origin()), script)
        }
    }
}

enum File {
    Video,
    Thumb,
}

/// A play is its start; the rest is the same play seeking or reading on.
fn count_play(app: &App, clip: &Clip, headers: &HeaderMap) {
    let range = headers.get(header::RANGE).map(HeaderValue::as_bytes);
    if range.is_none_or(|r| r.starts_with(b"bytes=0-")) {
        app.views.play(&clip.id);
        if !is_status_check(headers) {
            app.hourly.count(Event::Play);
        }
    }
}

/// What a file is, without sending anyone to it: a HEAD request, as a chat
/// app makes to see a video before it plays it. Answered here, not by the
/// bucket, whose links are signed for GET and refuse anything else (Discord
/// then showed nothing at all).
fn look(clip: &Clip, file: File) -> Response {
    let (size, content_type) = match file {
        File::Video => (Some(clip.size), "video/mp4"),
        File::Thumb => (clip.thumb_size.map(i64::from), "image/jpeg"),
    };
    let Some(size) = size else { return gone() };
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type.to_owned()),
            (header::CONTENT_LENGTH, size.to_string()),
            (header::ACCEPT_RANGES, "bytes".to_owned()),
            (header::CACHE_CONTROL, "public, max-age=300".to_owned()),
        ],
    )
        .into_response()
}

/// The video, passed on from the bucket as it comes (the part asked for, if
/// any), not a link to it there: Discord's media proxy, following that link,
/// got sent to the same link again and again by the bucket until it gave up
/// ("Too many redirects"), so a clip never played in a chat (#28). Browsers
/// following it never were.
async fn play(app: &App, clip: &Clip, headers: &HeaderMap) -> Response {
    let range = headers.get(header::RANGE).map(HeaderValue::as_bytes);
    count_play(app, clip, headers);
    let res =
        match app.storage.fetch(&clip.video_key, range, headers.get(header::IF_RANGE).map(HeaderValue::as_bytes)).await
        {
            Ok(res) => res,
            Err(e) => {
                tracing::warn!("couldn't fetch {}: {e}", clip.video_key);
                return StatusCode::BAD_GATEWAY.into_response();
            }
        };
    let status = res.status();
    if !(status.is_success() || status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE) {
        tracing::warn!("couldn't fetch {}: the bucket said {status}", clip.video_key);
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let mut out = Response::builder().status(status.as_u16());
    for name in [header::CONTENT_LENGTH, header::CONTENT_RANGE, header::ETAG, header::LAST_MODIFIED] {
        if let Some(v) = res.headers().get(name.as_str()).and_then(|v| HeaderValue::from_bytes(v.as_bytes()).ok()) {
            out = out.header(name, v);
        }
    }
    out.header(header::CONTENT_TYPE, "video/mp4")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, format!("public, max-age={WATCH_LINK_CACHE}"))
        // Cloudflare, in front, keeps .mp4s unless told not to: then a clip
        // that's unshared or taken down would play on from its cache.
        // Browsers and Discord still keep what they've fetched.
        .header("cdn-cache-control", "no-store")
        .body(Body::from_stream(res.bytes_stream()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// The status page's checks (Uptime Kuma's on the server, and the ones from
/// Cloudflare at status.hasteclip.com) start the test clip's video every
/// minute. That keeps it from expiring, but nobody's watching it.
fn is_status_check(headers: &HeaderMap) -> bool {
    let agent = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or_default();
    agent.starts_with("Uptime-Kuma") || agent.starts_with("HasteClip-Status")
}

/// Send the browser (or Discord) on to the file in the bucket, with a link
/// that expires.
fn watch(app: &App, clip: &Clip, file: File) -> Response {
    let (key, content_type) = match file {
        File::Video => (Some(&clip.video_key), "video/mp4"),
        File::Thumb => (clip.thumb_key.as_ref(), "image/jpeg"),
    };
    let Some(key) = key else { return gone() };
    app.views.play(&clip.id);
    let link = app.storage.watch_link(key, content_type);
    (
        StatusCode::FOUND,
        [(header::LOCATION, link.to_string()), (header::CACHE_CONTROL, format!("public, max-age={WATCH_LINK_CACHE}"))],
    )
        .into_response()
}

#[derive(Template)]
#[template(path = "clip.html")]
struct ClipPage {
    v: &'static str,
    id: String,
    title: String,
    /// What's under the title: game, length, date.
    meta: String,
    /// For link previews: game and length (the site's name shows beside).
    description: String,
    page_url: String,
    video_url: String,
    thumb_url: Option<String>,
    width: i32,
    height: i32,
    /// The size a chat shows it at: as recorded, halved past 1920 (as
    /// FxEmbed does: Discord made big ones bigger than the chat).
    embed_width: i32,
    embed_height: i32,
    /// A cloud clip's two versions, when it has a lighter one: the page
    /// plays the clip itself, and Quality (with the player's script)
    /// switches.
    versions: Option<Versions>,
    script: &'static str,
}

/// A cloud clip's versions, as its page shows them.
struct Versions {
    /// Their files.
    original_url: String,
    light_url: String,
    /// The clip itself's `<source>` type, with its codec when it's known: a
    /// browser that can't play it plays the lighter one.
    original_type: &'static str,
    codec: String,
    /// The clip itself's bitrate, kbit/s.
    kbps: i64,
    /// Their pictures' names ("1440p", "720p"), and as Quality lists them.
    original_name: String,
    light_name: String,
    light_label: String,
    /// The page was opened for the clip itself (`?original=1`): it starts
    /// with it, whatever Quality says.
    start: &'static str,
}

/// The share page's player (`static/clip.js`), put in the page itself, and
/// its hash: the one script the page's policy lets run.
const CLIP_JS: &str = include_str!("../static/clip.js");
static CLIP_JS_HASH: LazyLock<String> =
    LazyLock::new(|| format!("'sha256-{}'", STANDARD.encode(Sha256::digest(CLIP_JS.as_bytes()))));

/// A picture's name: its shorter side, as video sites name them.
fn picture_name(w: i32, h: i32) -> String {
    format!("{}p", w.min(h))
}

/// The `<source>` type of a video in `codec` (as the app names them).
fn source_type(codec: Option<&str>) -> &'static str {
    match codec {
        Some("av1") => r#"video/mp4; codecs="av01.0.08M.08""#,
        Some("hevc") => r#"video/mp4; codecs="hvc1.1.6.L120.90""#,
        Some("vp9") => r#"video/mp4; codecs="vp09.00.40.08""#,
        _ => "video/mp4",
    }
}

impl ClipPage {
    fn new(app: &App, clip: &Clip, cloud: Option<&crate::db::cloud::CloudClip>, original: bool) -> Self {
        let versions = cloud.filter(|c| c.web_key.is_some()).map(|c| {
            let file = |q: &str| app.link(&format!("{}.mp4?v={}&q={q}", clip.id, clip.version));
            let original_name = picture_name(c.width, c.height);
            let light_name =
                c.web_width.zip(c.web_height).map_or_else(|| "Lighter".to_owned(), |(w, h)| picture_name(w, h));
            Versions {
                original_url: file("original"),
                light_url: file("light"),
                original_type: source_type(c.codec.as_deref()),
                codec: c.codec.clone().unwrap_or_default(),
                kbps: if c.duration_ms > 0 { c.video_size * 8 / i64::from(c.duration_ms) } else { 0 },
                light_label: if light_name == original_name {
                    format!("{light_name} (lighter)")
                } else {
                    light_name.clone()
                },
                original_name,
                light_name,
                start: if original { "original" } else { "" },
            }
        });
        let thumb = clip.thumb_key.is_some() || cloud.is_some_and(|c| c.thumb_key.is_some());
        let length = duration(clip.duration_ms);
        let date = clip
            .ready_at
            .unwrap_or(clip.created_at)
            .format(format_description!("[day padding:none] [month repr:short] [year]"))
            .unwrap_or_default();
        let game = clip.game.as_deref().map(|g| format!("{g} · ")).unwrap_or_default();
        Self {
            v: asset_version(),
            id: clip.id.clone(),
            title: clip.title.clone(),
            meta: format!("{game}{length} · {date}"),
            description: format!("{game}{length}"),
            page_url: app.link(&clip.id),
            // By version: a link to a file of one that's been replaced may
            // still be cached (the server always sends the newest).
            video_url: app.link(&format!("{}.mp4?v={}", clip.id, clip.version)),
            thumb_url: thumb.then(|| app.link(&format!("{}.jpg?v={}", clip.id, clip.version))),
            versions,
            script: CLIP_JS,
            width: clip.width,
            height: clip.height,
            embed_width: embed_size(clip.width, clip.height).0,
            embed_height: embed_size(clip.width, clip.height).1,
        }
    }
}

/// The size a chat shows a `w`×`h` clip at: halved past 1920 either way.
fn embed_size(w: i32, h: i32) -> (i32, i32) {
    if w > 1920 || h > 1920 { (w / 2, h / 2) } else { (w, h) }
}

#[derive(Template)]
#[template(path = "gone.html")]
struct Gone {
    v: &'static str,
}

fn gone() -> Response {
    let mut res = render(&Gone { v: asset_version() }, None, None);
    *res.status_mut() = StatusCode::NOT_FOUND;
    res
}

/// What can be reported, and how the form puts it.
const REASONS: [(&str, &str); 8] = [
    ("child-safety", "It sexualizes or harms a child"),
    ("sexual", "Sexual content or nudity"),
    ("violence", "Real violence or gore"),
    ("hate", "Hate or harassment"),
    ("private", "It shares someone's private information"),
    ("copyright", "It's my work, shared without my permission"),
    ("spam", "Spam or a scam"),
    ("other", "Something else"),
];

#[derive(Template)]
#[template(path = "report.html")]
struct ReportForm {
    v: &'static str,
    id: String,
    title: String,
    reasons: &'static [(&'static str, &'static str)],
}

#[derive(Template)]
#[template(path = "reported.html")]
struct Reported {
    v: &'static str,
    id: String,
}

pub async fn report_form(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    match ready_clip(&app, &id).await {
        Ok(Some(clip)) => {
            let form = ReportForm { v: asset_version(), id: clip.id, title: clip.title, reasons: &REASONS };
            page(&app, &form)
        }
        Ok(None) => gone(),
        Err(e) => e.into_response(),
    }
}

#[derive(Deserialize)]
pub struct Report {
    reason: String,
    #[serde(default)]
    details: String,
    #[serde(default)]
    email: String,
}

pub async fn report(State(app): State<Arc<App>>, Path(id): Path<String>, Form(r): Form<Report>) -> Response {
    let clip = match ready_clip(&app, &id).await {
        Ok(Some(clip)) => clip,
        Ok(None) => return gone(),
        Err(e) => return e.into_response(),
    };
    let Some(&(reason, label)) = REASONS.iter().find(|(r_, _)| *r_ == r.reason) else {
        return (StatusCode::BAD_REQUEST, "Pick what's wrong with the clip.").into_response();
    };
    let details: String = r.details.trim().chars().take(2000).collect();
    let email: String = r.email.trim().chars().take(200).collect();
    let email = (!email.is_empty()).then_some(email);
    if let Err(e) = db::add_report(&app.db, &clip.id, reason, &details, email.as_deref()).await {
        tracing::error!("report: {e}");
        return (StatusCode::INTERNAL_SERVER_ERROR, "Couldn't send the report. Try again in a bit.").into_response();
    }
    tracing::warn!(clip = clip.id, reason, "reported");
    if let Some(hook) = app.config.report_webhook.clone() {
        let urgent = if reason == "child-safety" { "🚨 **Urgent** · " } else { "" };
        let mut text = format!("{urgent}🚩 **{label}**: <{}>", app.link(&clip.id));
        if !details.is_empty() {
            text += &format!("\n> {}", details.replace('\n', "\n> "));
        }
        if let Some(email) = &email {
            text += &format!("\nReply to: {email}");
        }
        text = text.chars().take(1900).collect();
        let http = app.http.clone();
        tokio::spawn(async move {
            // No pings: the text is partly someone else's.
            let body = serde_json::json!({ "content": text, "allowed_mentions": { "parse": [] } });
            if let Err(e) = http.post(hook).json(&body).send().await.and_then(|r| r.error_for_status()) {
                tracing::warn!("report webhook: {e}");
            }
        });
    }
    page(&app, &Reported { v: asset_version(), id: clip.id })
}

/// A clip that's shared and finished uploading; `Ok(None)` for anything
/// else (a wrong id, unshared, still uploading).
async fn ready_clip(app: &App, id: &str) -> Result<Option<Clip>, Broken> {
    if !ids::is_clip_id(id) {
        return Ok(None);
    }
    match db::clip(&app.db, id).await {
        Ok(clip) => Ok(clip.filter(Clip::is_ready)),
        Err(e) => {
            tracing::error!("page: {e}");
            Err(Broken)
        }
    }
}

/// The database didn't answer.
struct Broken;

impl IntoResponse for Broken {
    fn into_response(self) -> Response {
        (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on our side. Try again in a bit.").into_response()
    }
}

/// A page as HTML with the headers every page gets: scripts and plugins
/// off, media only from here and the bucket, not indexed by search engines.
fn page(app: &App, t: &impl Template) -> Response {
    render(t, Some(&app.storage.origin()), None)
}

/// A page, with the one script it may run (its hash), if any.
fn render(t: &impl Template, bucket: Option<&str>, script: Option<&str>) -> Response {
    let html = match t.render() {
        Ok(html) => html,
        Err(e) => {
            tracing::error!("template: {e}");
            return (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on our side.").into_response();
        }
    };
    let media = bucket.unwrap_or("");
    let scripts = script.map(|s| format!("script-src {s}; ")).unwrap_or_default();
    let csp = format!(
        "default-src 'none'; {scripts}style-src 'self'; font-src 'self'; img-src 'self' {media}; media-src 'self' {media}; \
         form-action 'self'; base-uri 'none'; frame-ancestors 'none'"
    );
    let mut res = Html(html).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_str(&csp).expect("a valid header"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=60"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert("x-robots-tag", HeaderValue::from_static("noindex"));
    res
}

/// `1:05`, or `1:02:05` past an hour.
fn duration(ms: i32) -> String {
    let s = (ms.max(0) + 500) / 1000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

const STYLE: &[u8] = include_bytes!("../static/style.css");
const FONT: &[u8] = include_bytes!("../static/HankenGrotesk.ttf");
const GLYPH: &[u8] = include_bytes!("../static/glyph.svg");

/// Changes whenever the stylesheet does, so pages can ask for
/// `style.css?v=…` and browsers keep it for a week.
pub fn asset_version() -> &'static str {
    static V: LazyLock<String> = LazyLock::new(|| {
        let hash = Sha256::digest(STYLE);
        hash[..4].iter().map(|b| format!("{b:02x}")).collect()
    });
    &V
}

pub async fn asset(Path(name): Path<String>) -> Response {
    let (body, content_type) = match name.as_str() {
        "style.css" => (STYLE, "text/css; charset=utf-8"),
        "HankenGrotesk.ttf" => (FONT, "font/ttf"),
        "glyph.svg" => (GLYPH, "image/svg+xml"),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    ([(header::CONTENT_TYPE, content_type), (header::CACHE_CONTROL, "public, max-age=604800")], body).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_right() {
        assert_eq!(duration(0), "0:00");
        assert_eq!(duration(32_400), "0:32");
        assert_eq!(duration(65_000), "1:05");
        assert_eq!(duration(3_725_000), "1:02:05");
    }

    /// A cloud clip with a lighter version: both are on its page, the clip
    /// itself first (a browser that can't play AV1 goes on to the other),
    /// with Quality, and the player script in the page is the one whose
    /// hash its policy lets run.
    #[test]
    fn a_cloud_clips_page_has_both_versions_and_its_script() {
        let versions = Versions {
            original_url: "https://clips.hasteclip.com/abc.mp4?v=1&q=original".into(),
            light_url: "https://clips.hasteclip.com/abc.mp4?v=1&q=light".into(),
            original_type: source_type(Some("av1")),
            codec: "av1".into(),
            kbps: 40_000,
            original_name: picture_name(2560, 1440),
            light_name: picture_name(1280, 720),
            light_label: "720p".into(),
            start: "",
        };
        let page = ClipPage {
            v: "1",
            id: "abc".into(),
            title: "Ace".into(),
            meta: String::new(),
            description: String::new(),
            page_url: "https://clips.hasteclip.com/abc".into(),
            video_url: "https://clips.hasteclip.com/abc.mp4?v=1".into(),
            thumb_url: None,
            width: 2560,
            height: 1440,
            embed_width: 1280,
            embed_height: 720,
            versions: Some(versions),
            script: CLIP_JS,
        };
        let html = page.render().unwrap();
        let original = html.find(r#"<source src="https://clips.hasteclip.com/abc.mp4?v=1&#38;q=original" type="video/mp4; codecs=&#34;av01.0.08M.08&#34;">"#);
        let light = html.find(r#"<source src="https://clips.hasteclip.com/abc.mp4?v=1&#38;q=light" type="video/mp4">"#);
        assert!(original.is_some_and(|o| light.is_some_and(|l| o < l)), "{html}");
        assert!(html.contains(r#"<option value="original" data-name="1440p">1440p (Original)</option>"#), "{html}");
        // Chats still get the file the link plays.
        assert!(
            html.contains(r#"<meta property="og:video" content="https://clips.hasteclip.com/abc.mp4?v=1">"#),
            "{html}"
        );
        let script =
            html.split_once("<script>").and_then(|(_, rest)| rest.split_once("</script>")).map(|(s, _)| s).unwrap();
        assert_eq!(script, CLIP_JS);
        let hash = format!("'sha256-{}'", STANDARD.encode(Sha256::digest(script.as_bytes())));
        assert_eq!(hash, *CLIP_JS_HASH);
    }

    #[test]
    fn pictures_are_named_by_their_shorter_side() {
        assert_eq!(picture_name(2560, 1440), "1440p");
        assert_eq!(picture_name(1080, 1920), "1080p");
        assert_eq!(source_type(Some("h264")), "video/mp4");
        assert_eq!(source_type(None), "video/mp4");
    }

    #[test]
    fn big_clips_are_shown_smaller_in_a_chat() {
        assert_eq!(embed_size(1920, 1080), (1920, 1080));
        assert_eq!(embed_size(2560, 1440), (1280, 720));
        assert_eq!(embed_size(1080, 1920), (1080, 1920));
        assert_eq!(embed_size(1440, 2560), (720, 1280));
    }
}
