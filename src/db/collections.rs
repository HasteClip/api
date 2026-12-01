//! An account's collections: the queries (see `collections.rs`, and
//! `0010_cloud_collections.sql` for the table).

use sqlx::PgPool;
use time::OffsetDateTime;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct CollectionRow {
    pub id: String,
    /// Sealed (see `collections::name_key`).
    pub name: Vec<u8>,
    pub updated_at: OffsetDateTime,
    pub deleted_at: Option<OffsetDateTime>,
}

/// Every collection the account has, the deleted ones too.
pub async fn of_account(db: &PgPool, account_id: i64) -> sqlx::Result<Vec<CollectionRow>> {
    sqlx::query_as("select id, name, updated_at, deleted_at from cloud_collections where account_id = $1 order by id")
        .bind(account_id)
        .fetch_all(db)
        .await
}

/// Make a collection, or give it a new name (one that was deleted comes
/// back).
pub async fn put(db: &PgPool, account_id: i64, id: &str, sealed_name: &[u8]) -> sqlx::Result<()> {
    sqlx::query(
        "insert into cloud_collections (account_id, id, name) values ($1, $2, $3) \
         on conflict (account_id, id) do update set name = excluded.name, updated_at = now(), deleted_at = null",
    )
    .bind(account_id)
    .bind(id)
    .bind(sealed_name)
    .execute(db)
    .await
    .map(drop)
}

/// Mark a collection deleted (kept, so every computer learns it's gone).
pub async fn delete(db: &PgPool, account_id: i64, id: &str) -> sqlx::Result<()> {
    sqlx::query("update cloud_collections set deleted_at = now(), updated_at = now() where account_id = $1 and id = $2 and deleted_at is null")
        .bind(account_id)
        .bind(id)
        .execute(db)
        .await
        .map(drop)
}
