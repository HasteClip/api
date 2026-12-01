-- Accounts: for HasteClip's paid plans, and for anyone who wants their
-- links to follow them between computers. Sharing a clip still needs none.
-- There are no passwords: people sign in with a code we email them, or
-- with Google or Discord.
create table accounts (
    id                  bigint generated always as identity primary key,
    -- Lowercased. The address codes are sent to.
    email               text not null unique,
    created_at          timestamptz not null default now(),
    banned_at           timestamptz,
    -- Stripe: the customer, once they've been to Checkout, and their
    -- subscription as Stripe last told us about it.
    stripe_customer_id  text unique,
    subscription_id     text,
    -- 'plus' or 'pro' while there's a subscription, whatever its state.
    plan                text,
    -- 'month' or 'year'.
    plan_interval       text,
    -- Stripe's word for the subscription: active, past_due, canceled, …
    plan_status         text,
    -- The end of the time paid for: it renews then, or ends then if
    -- plan_cancels.
    plan_period_end     timestamptz,
    plan_cancels        boolean not null default false,
    -- When the last plan ended. Free links' 90 days without a view start
    -- counting from here, not from their last view months ago.
    plan_ended_at       timestamptz
);

-- A Google or Discord account that signs in to one of ours, by the
-- provider's own id for the person (an email address can change).
create table identities (
    provider    text not null check (provider in ('google', 'discord')),
    subject     text not null,
    account_id  bigint not null references accounts (id) on delete cascade,
    email       text not null,
    created_at  timestamptz not null default now(),
    primary key (provider, subject)
);

create index identities_by_account on identities (account_id);

-- A signed-in app or browser. As for uploaders, we store the token's
-- SHA-256, never the token.
create table sessions (
    id            bigint generated always as identity primary key,
    account_id    bigint not null references accounts (id) on delete cascade,
    token_hash    bytea not null unique,
    kind          text not null check (kind in ('app', 'web')),
    -- What the account page calls it: "Mikael's MacBook Pro" (an app, as
    -- it named its computer), "Firefox on Windows" (a browser).
    device        text not null default '',
    -- An app's: who it shares clips as (the uploader it was before it
    -- signed in, or a new one).
    uploader_id   bigint references uploaders (id),
    created_at    timestamptz not null default now(),
    -- An app stays signed in until it goes a year without being used.
    last_used_at  timestamptz not null default now()
);

create index sessions_by_account on sessions (account_id);

-- An app that signed in brings its clips along.
alter table uploaders add column account_id bigint references accounts (id) on delete set null;

create index uploaders_by_account on uploaders (account_id) where account_id is not null;

-- An app asking to be signed in, kept while its person signs in on the
-- website. The app hears how it went at its own address on the computer
-- (redirect_uri, always http://127.0.0.1:<port>/…), with a code it trades
-- for its token using the secret behind code_challenge (PKCE).
create table sign_in_requests (
    id              text primary key,
    redirect_uri    text not null,
    code_challenge  text not null,
    state           text not null,
    device          text not null default '',
    created_at      timestamptz not null default now()
);

-- A code emailed to someone so they can sign in: typed in, or the link in
-- the same email, which signs in only the browser that asked for it
-- (browser_hash, from a cookie). Elsewhere, the link just shows the code.
create table email_codes (
    id            bigint generated always as identity primary key,
    email         text not null,
    code_hash     bytea not null,
    link_hash     bytea not null unique,
    browser_hash  bytea not null,
    request_id    text,
    -- Where on the account site to go once signed in (a path).
    next          text,
    tries         integer not null default 0,
    created_at    timestamptz not null default now(),
    used_at       timestamptz
);

create index email_codes_by_email on email_codes (email, created_at);

-- Someone away at Google or Discord to sign in: where they come back to.
create table oauth_states (
    state         text primary key,
    provider      text not null,
    -- PKCE's secret, for the provider's half of the trade.
    verifier      text not null,
    request_id    text,
    next          text,
    -- Set when they're linking it to the account they're signed in to.
    link_to       bigint references accounts (id) on delete cascade,
    browser_hash  bytea not null,
    created_at    timestamptz not null default now()
);

-- The one-time code the website hands an app, traded within a minute for
-- the app's token.
create table app_grants (
    code_hash       bytea primary key,
    account_id      bigint not null references accounts (id) on delete cascade,
    redirect_uri    text not null,
    code_challenge  text not null,
    device          text not null default '',
    created_at      timestamptz not null default now()
);
