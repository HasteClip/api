-- Cloud storage, for accounts with a plan: clips kept online, each
-- encrypted by the app with a key of its own before it's uploaded (see
-- crypt.rs). The server keeps that key wrapped by its master key.
create table cloud_clips (
    id              text primary key,
    account_id      bigint not null references accounts (id) on delete cascade,
    state           text not null default 'uploading' check (state in ('uploading', 'ready')),
    -- The clip's key, wrapped by the master key.
    wrapped_key     bytea not null,
    -- Its details, as JSON (name, game, markers, collections, what the app
    -- needs to put it back as it was), sealed with its key.
    meta            bytea not null,
    -- Its files in the bucket, encrypted, with their plain sizes: the clip as
    -- it is ("video"), a copy that plays in any browser and chat ("web"), its
    -- picture ("thumb"), and an edited clip's edit folder, with the recording
    -- it was cut from ("assets", a zip).
    video_key       text not null,
    video_size      bigint not null,
    web_key         text,
    web_size        bigint,
    thumb_key       text,
    thumb_size      bigint,
    assets_key      text,
    assets_size     bigint,
    -- The bucket's multipart uploads while it's uploading, by file.
    uploads         jsonb not null default '{}',
    duration_ms     integer not null,
    width           integer not null,
    height          integer not null,
    fps             real,
    -- When it was recorded: how it's sorted.
    recorded_at     timestamptz not null,
    created_at      timestamptz not null default now(),
    ready_at        timestamptz,
    -- In Recently deleted since then; gone for good 30 days after.
    deleted_at      timestamptz,
    -- The clip this one is a new version of (an edit), replaced once this
    -- one's uploaded.
    replaces        text
);

create index cloud_clips_by_account on cloud_clips (account_id, recorded_at desc);

-- A share link of a cloud clip: it plays the clip's web copy (or the clip
-- itself, for "Original"), decrypted as it goes out. Its files are the cloud
-- clip's: removing the link leaves them.
alter table clips add column cloud_clip_id text references cloud_clips (id) on delete cascade;

create index clips_by_cloud_clip on clips (cloud_clip_id) where cloud_clip_id is not null;
