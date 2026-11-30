-- An edited clip's original recording, apart from the rest of its edit
-- folder: it doesn't change when the clip is edited again, so a new version
-- keeps the one already uploaded (and the key it's encrypted with) instead
-- of uploading it again.
alter table cloud_clips add column original_key text, add column original_size bigint;

-- What each replaced version became, so a computer that still knows the old
-- one finds the new one.
create table cloud_replaced (
    old_id      text primary key,
    new_id      text not null references cloud_clips (id) on delete cascade,
    account_id  bigint not null references accounts (id) on delete cascade
);

create index cloud_replaced_by_account on cloud_replaced (account_id);
