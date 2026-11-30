-- A plan change that waits for the end of what's paid for (a move down: Pro
-- to Plus, yearly to monthly): what it changes to, and when.
alter table accounts add column plan_next text, add column plan_next_interval text, add column plan_next_at timestamptz;
