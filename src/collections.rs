//! An account's collections in the cloud: your own groups of clips, the same
//! on every computer and on the web. A clip says which it's in by id, in its
//! details; a collection here is its id and its name, so renaming or deleting
//! one is a single change everywhere, and one with nothing in it is still
//! there. A deleted one stays, marked, so a computer that knew it learns it's
//! gone. Names are sealed with a key of the account's own (from the master
//! key), as clips' details are with theirs.
//!
//! `GET /v1/cloud/collections` lists them, `PUT /v1/cloud/collections/{id}`
//! (`{"name"}`) makes or renames one, `DELETE` deletes it; the web app's are
//! the same under `/api/cloud/collections`.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use time::format_description::well_known::Rfc3339;

use crate::account_api::Signed;
use crate::api::ApiError;
use crate::db::accounts::Account;
use crate::db::collections as db;
use crate::{App, crypt};

/// The most collections an account has.
const MAX_COLLECTIONS: usize = 1000;
/// The longest name, in characters (as the app's).
const MAX_NAME: usize = 80;

/// The key an account's collections' names are sealed with.
fn name_key(master: &[u8; 32], account_id: i64) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(master).expect("HMAC takes any key");
    mac.update(b"hasteclip collection names");
    mac.update(&account_id.to_be_bytes());
    mac.finalize().into_bytes().into()
}

fn master(app: &App) -> Result<&[u8; 32], ApiError> {
    app.config.master_key.as_ref().ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "Cloud storage isn't here yet."))
}

#[derive(Serialize)]
pub struct Listed {
    id: String,
    name: String,
    updated_at: String,
    /// Deleted: gone from every computer.
    deleted: bool,
}

/// The account's collections, the deleted ones too (marked).
pub async fn list_of(app: &App, account: &Account) -> Result<Vec<Listed>, ApiError> {
    let key = name_key(master(app)?, account.id);
    let rows = db::of_account(&app.db, account.id).await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let name = String::from_utf8(crypt::open(&key, &r.name)?).ok()?;
            Some(Listed {
                id: r.id,
                name,
                updated_at: r.updated_at.format(&Rfc3339).unwrap_or_default(),
                deleted: r.deleted_at.is_some(),
            })
        })
        .collect())
}

/// A collection's name, as it's kept, or why it can't be one.
pub fn check_name(name: &str) -> Result<String, &'static str> {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err("Give the collection a name.");
    }
    if name.chars().count() > MAX_NAME {
        return Err("That name is too long.");
    }
    Ok(name)
}

/// Whether `id` is one a collection can have (the app's are 32 hex digits).
fn good_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Make collection `id`, or rename it, as `name`: no other collection of
/// the account's can have that name (any case).
pub async fn put(app: &App, account: &Account, id: &str, name: &str) -> Result<(), ApiError> {
    if !good_id(id) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "That isn't a collection's id."));
    }
    let name = check_name(name).map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e))?;
    let existing = list_of(app, account).await?;
    let live: Vec<&Listed> = existing.iter().filter(|c| !c.deleted).collect();
    if live.iter().any(|c| c.id != id && c.name.to_lowercase() == name.to_lowercase()) {
        return Err(ApiError::new(StatusCode::CONFLICT, "You already have a collection with that name."));
    }
    if !live.iter().any(|c| c.id == id) && live.len() >= MAX_COLLECTIONS {
        return Err(ApiError::new(StatusCode::CONFLICT, "That's as many collections as an account can have."));
    }
    let sealed = crypt::seal(&name_key(master(app)?, account.id), name.as_bytes());
    db::put(&app.db, account.id, id, &sealed).await?;
    Ok(())
}

/// Delete collection `id` (its clips stay; nothing if it isn't there).
pub async fn remove(app: &App, account: &Account, id: &str) -> Result<(), ApiError> {
    master(app)?;
    db::delete(&app.db, account.id, id).await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct Named {
    pub name: String,
}

pub async fn list(State(app): State<Arc<App>>, signed: Signed) -> Result<Json<Vec<Listed>>, ApiError> {
    list_of(&app, &signed.account).await.map(Json)
}

pub async fn set(
    State(app): State<Arc<App>>,
    signed: Signed,
    Path(id): Path<String>,
    Json(n): Json<Named>,
) -> Result<StatusCode, ApiError> {
    put(&app, &signed.account, &id, &n.name).await.map(|()| StatusCode::NO_CONTENT)
}

pub async fn delete(
    State(app): State<Arc<App>>,
    signed: Signed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    remove(&app, &signed.account, &id).await.map(|()| StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked_as_the_app_checks_them() {
        assert_eq!(check_name("  Best   of  the week "), Ok("Best of the week".into()));
        assert!(check_name(" \n ").is_err());
        assert!(check_name(&"x".repeat(81)).is_err());
        assert!(check_name(&"x".repeat(80)).is_ok());
    }

    #[test]
    fn ids_are_the_apps() {
        assert!(good_id("0123456789abcdef0123456789abcdef"));
        assert!(!good_id(""));
        assert!(!good_id("a/b"));
        assert!(!good_id(&"a".repeat(65)));
    }

    #[test]
    fn each_account_has_its_own_key() {
        let master = [7u8; 32];
        assert_ne!(name_key(&master, 1), name_key(&master, 2));
        let sealed = crypt::seal(&name_key(&master, 1), b"Best");
        assert_eq!(crypt::open(&name_key(&master, 1), &sealed).as_deref(), Some(&b"Best"[..]));
        assert!(crypt::open(&name_key(&master, 2), &sealed).is_none());
    }
}
