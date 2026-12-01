-- Each clip's details have a version, raised with each save: a save made
-- from an older one is refused, so two computers saving at once both keep
-- their changes (the second merges with the first's, and saves again).
alter table cloud_clips add column meta_version bigint not null default 0;

-- A plan changed (bought, switched, cancelled, renewed, ended): word to
-- the account's computers and the web too (see `0012_cloud_changes.sql`),
-- whose plan and storage follow at once.
create function plan_changed() returns trigger language plpgsql as $$
begin
    perform cloud_changed(new.id);
    return null;
end
$$;

create trigger plan_changed
    after update of subscription_id, plan, plan_interval, plan_status, plan_period_end, plan_cancels, plan_ended_at, plan_next on accounts
    for each row
    when ((old.subscription_id, old.plan, old.plan_interval, old.plan_status, old.plan_period_end, old.plan_cancels, old.plan_ended_at, old.plan_next)
          is distinct from
          (new.subscription_id, new.plan, new.plan_interval, new.plan_status, new.plan_period_end, new.plan_cancels, new.plan_ended_at, new.plan_next))
    execute function plan_changed();
