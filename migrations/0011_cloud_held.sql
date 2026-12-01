-- How a clip went to Recently deleted: deleted everywhere (the account's
-- computers that have it put their copy in the Bin too), or only from the
-- cloud, to free its room (they keep theirs).
alter table cloud_clips add column deleted_everywhere boolean not null default true;

-- Which of the account's computers have which clips, the exact version, as
-- each last said: "Delete from cloud" is offered for a clip one of them has,
-- and says which.
create table cloud_held (
    session_id  bigint not null references sessions (id) on delete cascade,
    clip_id     text not null references cloud_clips (id) on delete cascade,
    primary key (session_id, clip_id)
);
create index cloud_held_clip on cloud_held (clip_id);

-- When a computer last said which clips it has: one that hasn't for a long
-- while doesn't count.
alter table sessions add column held_at timestamptz;
