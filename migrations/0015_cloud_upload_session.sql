-- The signed-in app sending a clip up, while it's on its way, and when that
-- upload was given up. An app sends one clip at a time and never picks an
-- upload up again, so when it starts another, the one before has stopped
-- for good (see `cloud::room_to_start`). Given up, it no longer counts
-- against the storage, and its files go a day after it started, as those of
-- every upload that never finished do. Signing out leaves the clip as it is.
alter table cloud_clips
    add column session_id bigint references sessions (id) on delete set null,
    add column given_up_at timestamptz;

create index cloud_clips_by_sending_session on cloud_clips (session_id) where session_id is not null;

-- Giving one up is a change too (see `0012_cloud_changes.sql`): the room it
-- took is free again.
drop trigger cloud_clips_changed on cloud_clips;
create trigger cloud_clips_changed after update of state, meta, deleted_at, deleted_everywhere, given_up_at on cloud_clips
    for each row execute function cloud_row_changed();
