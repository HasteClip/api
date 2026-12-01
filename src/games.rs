//! Games' icons for the web app's library, as the desktop app shows them
//! (`discord.rs` there): Discord's public list of the games it detects,
//! matched by the library folder a game's clips go in, each icon fetched
//! from Discord's CDN once and kept. Browsers ask this server, never Discord:
//! nobody's games or address go there from the web app.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::body::Bytes;

use crate::App;

/// Discord's list again after this long (it's ~13 MB).
const LIST_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Not again for this long after the list couldn't be had.
const RETRY_AFTER: Duration = Duration::from_secs(10 * 60);
/// Icons kept (a few KB each at the size asked for).
const ICONS_KEPT: usize = 4000;
/// The biggest icon taken.
const ICON_MAX: usize = 256 * 1024;

/// Discord's games by folder name (lowercase): each one's id and icon.
type ByFolder = HashMap<String, (String, String)>;

/// What's known of Discord's games, and the icons fetched.
#[derive(Default)]
pub struct Games {
    /// The games, and when the list was fetched (or last failed to be).
    list: tokio::sync::Mutex<Option<(Instant, ByFolder)>>,
    icons: Mutex<HashMap<String, Bytes>>,
}

/// A folder name for a game, as the desktop app names them (`clips::
/// folder_name`): what Windows allows, spaces squeezed, no dots at the ends.
pub fn folder_name(game: &str) -> String {
    const FORBIDDEN: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];
    let kept: String = game.chars().filter(|&c| !c.is_control() && !FORBIDDEN.contains(&c)).collect();
    let mut name = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    name = name.trim_start_matches('.').trim_end_matches(['.', ' ']).to_owned();
    if name.chars().count() > 80 {
        name = name.chars().take(80).collect::<String>().trim_end_matches(['.', ' ']).to_owned();
    }
    if name.is_empty() {
        return "Desktop".into();
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if device {
        name.push('_');
    }
    name
}

/// Discord's games as folder names to their ids and icons: the first of a
/// name kept, as the desktop app does.
fn by_folder(apps: Vec<serde_json::Value>) -> ByFolder {
    let mut out = HashMap::new();
    for app in apps {
        let (Some(id), Some(name), Some(icon)) = (app["id"].as_str(), app["name"].as_str(), app["icon_hash"].as_str())
        else {
            continue;
        };
        out.entry(folder_name(name).to_lowercase()).or_insert_with(|| (id.to_owned(), icon.to_owned()));
    }
    out
}

impl Games {
    /// The game a folder is (its id and icon), from the list fetched when
    /// it's first asked for (and weekly after).
    async fn find(&self, app: &App, folder: &str) -> Option<(String, String)> {
        let mut list = self.list.lock().await;
        let stale = match &*list {
            Some((at, map)) => at.elapsed() > if map.is_empty() { RETRY_AFTER } else { LIST_MAX_AGE },
            None => true,
        };
        if stale {
            match fetch_list(app).await {
                Ok(map) => *list = Some((Instant::now(), map)),
                Err(e) => {
                    tracing::warn!("discord's games list: {e}");
                    // An old list beats none; none is tried again in a while.
                    let old = list.take().map(|(_, m)| m).unwrap_or_default();
                    *list = Some((Instant::now(), old));
                }
            }
        }
        list.as_ref()?.1.get(&folder.to_lowercase()).cloned()
    }

    /// A folder's game's icon (a PNG), if Discord has one.
    pub async fn icon(&self, app: &App, folder: &str) -> Option<Bytes> {
        let (id, hash) = self.find(app, folder).await?;
        let key = format!("{id}/{hash}");
        if let Some(b) = self.icons.lock().ok()?.get(&key) {
            return Some(b.clone());
        }
        let url = format!("https://cdn.discordapp.com/app-icons/{id}/{hash}.png?size=64");
        let res = app.http.get(url).timeout(Duration::from_secs(10)).send().await.ok()?;
        if !res.status().is_success() {
            return None;
        }
        let bytes = res.bytes().await.ok()?;
        if bytes.len() > ICON_MAX || !bytes.starts_with(b"\x89PNG") {
            return None;
        }
        let mut icons = self.icons.lock().ok()?;
        if icons.len() >= ICONS_KEPT {
            icons.clear();
        }
        icons.insert(key, bytes.clone());
        Some(bytes)
    }
}

async fn fetch_list(app: &App) -> Result<ByFolder, String> {
    let res = app
        .http
        .get("https://discord.com/api/v9/applications/detectable")
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("it answered {}", res.status()));
    }
    let apps: Vec<serde_json::Value> = res.json().await.map_err(|e| e.to_string())?;
    Ok(by_folder(apps))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_named_as_the_app_names_them() {
        assert_eq!(folder_name("Counter-Strike: Global Offensive"), "Counter-Strike Global Offensive");
        assert_eq!(folder_name("  osu!  "), "osu!");
        assert_eq!(folder_name("...Dots..."), "Dots");
        assert_eq!(folder_name("CON"), "CON_");
        assert_eq!(folder_name(""), "Desktop");
    }

    #[test]
    fn games_are_found_by_their_folder() {
        let apps = vec![
            serde_json::json!({ "id": "1", "name": "Counter-Strike 2", "icon_hash": "a" }),
            serde_json::json!({ "id": "2", "name": "counter-strike 2", "icon_hash": "b" }),
            serde_json::json!({ "id": "3", "name": "No Icon" }),
        ];
        let map = by_folder(apps);
        assert_eq!(map.get("counter-strike 2"), Some(&("1".to_owned(), "a".to_owned())), "the first of a name");
        assert!(!map.contains_key("no icon"));
    }
}
