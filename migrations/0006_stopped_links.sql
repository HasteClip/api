-- Links that stopped working, and why: so the app of whoever shared one can
-- say, and so a link that only stopped because nobody watched it gets its
-- address back when its clip is shared again (it works again wherever it was
-- posted). Never for one stopped on purpose or taken down.
create table stopped_links (
    id           text primary key,
    uploader_id  bigint not null,
    reason       text not null check (reason in ('unshared', 'unwatched', 'taken_down')),
    stopped_at   timestamptz not null default now()
);
