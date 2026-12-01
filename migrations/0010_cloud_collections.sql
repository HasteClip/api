-- An account's collections (see collections.rs): your own groups of clips,
-- the same on every computer and on the web. By id (the app's own), the name
-- sealed with a key of the account's; a deleted one is kept, marked, so every
-- computer that knew it learns it's gone. A clip says which it's in by id,
-- in its details.
create table cloud_collections (
    account_id  bigint not null references accounts (id) on delete cascade,
    id          text not null,
    name        bytea not null,
    updated_at  timestamptz not null default now(),
    deleted_at  timestamptz,
    primary key (account_id, id)
);
