-- An account's cloud changes, counted: the app and the web app wait for the
-- count to move (`changes.rs`) instead of asking for every clip every few
-- minutes. The database raises it itself, from triggers, on everything they
-- show: clips and their details, Recently deleted, collections, share links,
-- and which computers have which clips. Not on what nobody sees change (a
-- clip's waveform filled in, a link's views).
alter table accounts add column cloud_version bigint not null default 0;

-- Raise account's count, and tell whoever's listening once the change
-- commits (several in one transaction are one word).
create function cloud_changed(account bigint) returns void language plpgsql as $$
begin
    if account is null then
        return;
    end if;
    update accounts set cloud_version = cloud_version + 1 where id = account;
    perform pg_notify('cloud_changed', account::text);
end
$$;

-- A clip or a collection (each has its account).
create function cloud_row_changed() returns trigger language plpgsql as $$
begin
    if tg_op = 'DELETE' then
        perform cloud_changed(old.account_id);
    else
        perform cloud_changed(new.account_id);
    end if;
    return null;
end
$$;

create trigger cloud_clips_added_or_gone after insert or delete on cloud_clips
    for each row execute function cloud_row_changed();
create trigger cloud_clips_changed after update of state, meta, deleted_at, deleted_everywhere on cloud_clips
    for each row execute function cloud_row_changed();
create trigger cloud_collections_changed after insert or update or delete on cloud_collections
    for each row execute function cloud_row_changed();

-- A computer has a clip now, or doesn't (its account through its session).
create function cloud_held_changed() returns trigger language plpgsql as $$
begin
    perform cloud_changed((select account_id from sessions where id = case when tg_op = 'DELETE' then old.session_id else new.session_id end));
    return null;
end
$$;

create trigger cloud_held_changed after insert or delete on cloud_held
    for each row execute function cloud_held_changed();

-- A cloud clip's share link made, stopped, or moved to its new version.
create function cloud_link_changed() returns trigger language plpgsql as $$
begin
    if tg_op <> 'INSERT' and old.cloud_clip_id is not null then
        perform cloud_changed((select account_id from cloud_clips where id = old.cloud_clip_id));
    end if;
    if tg_op <> 'DELETE' and new.cloud_clip_id is not null then
        perform cloud_changed((select account_id from cloud_clips where id = new.cloud_clip_id));
    end if;
    return null;
end
$$;

create trigger cloud_link_changed after insert or delete or update of cloud_clip_id on clips
    for each row execute function cloud_link_changed();
