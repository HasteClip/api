# HasteClip API

Share links for [HasteClip](https://hasteclip.com) clips, and HasteClip accounts and plans. In the app, **Share → Copy link** uploads a clip and copies a link like `https://clips.hasteclip.com/aB3xY9k2Qp`. The link opens a page with the clip, and plays the clip right in Discord and other chats.

One Rust server ([axum](https://github.com/tokio-rs/axum)) does both jobs: it serves the pages at `clips.hasteclip.com` and the JSON API the app calls at `api.hasteclip.com`. Clips are stored in a private S3 bucket (Hetzner Object Storage) and everything else in Postgres.

## How sharing works

1. Once per app, `POST /v1/uploaders` returns a token (send it as `Authorization: Bearer …`). There's no account: the token *is* the app's identity. We store only its SHA-256.
2. `POST /v1/clips` with the clip's size and details (`size`, `duration_ms`, `width`, `height`, `fps`, `title`, `game`, `thumb_size`). It returns the clip's link, plus links to upload the video in parts and the thumbnail.
3. The app uploads straight to the bucket, so the bytes never pass through this server. Every part is `part_size` bytes except the last one, and each upload link is signed for its exact size and type. The app keeps each part's `ETag`.
4. `POST /v1/clips/{id}/complete` with `{"etags": [...]}` in part order. The server joins the parts and checks the file is the right size and is an MP4. From then on the link works.

`GET /v1/clips` lists the app's shared clips. `DELETE /v1/clips/{id}` unshares one and deletes its files.

The bucket stays private. `clips.hasteclip.com/<id>.mp4` passes the video on from the bucket, and `.jpg` redirects to a bucket link that expires within two hours. That's why unsharing is final, and why storage can move without breaking links people have already posted. Cloudflare is in front of the server, and videos are sent with `CDN-Cache-Control: no-store` so it doesn't keep them: an unshared or removed clip stops playing at once.

## Accounts and plans

Sharing needs no account. An account is for a plan, and for links that follow you to every computer you sign in on. Signing in, the account and the plans are in the web app, at `clips.hasteclip.com`, the same site as the shared clips: a single-page app (`web/`, Vite, React and TypeScript) built into this server's binary and served by it. On that host, shared clips' pages (`/<id>`, `/<id>.mp4`, `/<id>.jpg`, `/<id>/report`), the API (`/v1/`) and the health and stats pages keep their addresses, and everything else is the web app (see `by_host` in `main.rs`). The share pages run no scripts at all, and the session cookie is `HttpOnly` and `SameSite=Lax`. It reads and changes things through JSON under `/api/` on its own host, signed in by its session cookie; what changes something is only taken as JSON from its own `Origin`. A few steps stay the server's own, because they send the browser elsewhere or set its cookie on the way: `/authorize` (the desktop app asking to sign in), `/login/email` (the link in a sign-in email), and `/oauth/<provider>` with its `/callback`. See `web.rs`.

**Signing in.** There are no passwords. You get a 6-digit code by email (the same email has a link, which signs in only the browser that asked for it; elsewhere it says to type the code), or you continue with Google or Discord. A code is one in a million a guess, so guesses are what's limited: five per code, ten a day per address across all its codes (then codes for it stop working until the next day, though the link still does), and only the newest code works, for 10 minutes. An address gets at most 6 codes an hour and 20 a day. Those sign in to the account with the same email address, but only when they say it's verified; after that they're known by their own id for you, not your email.

**The app signs in through the browser** ([RFC 8252](https://www.rfc-editor.org/rfc/rfc8252)). It listens at `http://127.0.0.1:<port>/cb`, opens `clips.hasteclip.com/authorize` with that address, a PKCE challenge and a state, and gets the browser back with a one-time code, which it trades at `POST /v1/auth/token` (with the secret behind the challenge, and its old uploader token) for its own token. That token works until it goes a year unused: nothing to refresh, and only the server can end it (signing out, or "Sign out" beside that computer on the account page). The clips it shared before join the account, and the old token stops working. A signed-in app shares with its token too; any of the account's computers can rename, update or unshare any of its links. See `auth.rs`.

**Plans** are sold with [Stripe Checkout and Managed Payments](https://docs.stripe.com/payments/managed-payments): Stripe is the seller, so it handles sales tax and VAT and sends the receipts. The prices are in Stripe, found by lookup key (`plus_month`, `plus_year`, `pro_month`, `pro_year`); what each plan gives is in `billing.rs`. The app and the plans page ask for a Checkout page (`POST /v1/billing/checkout`) and open it in the browser; Stripe tells us how it went with webhooks (`POST /v1/billing/webhook`), and each time we fetch the subscription as it is and write that down. Changing plan (another plan, or monthly to yearly and back) is on Stripe's page confirming that one change (`POST /v1/billing/switch`), which shows what's due: a move up happens at once, the difference for the rest of the period paid then; a move down waits for the end of what's paid for (a subscription schedule, shown as the plan's `next`), and until then it can be called off (`POST /v1/billing/keep`). Cards, receipts and cancelling are in Stripe's customer portal (`POST /v1/billing/manage`). While there's a plan (paid, or a payment Stripe is still trying), links never stop working; when it ends, they get 90 days from then before the usual rule applies again.

**Deleting an account** (on the account page) ends the plan at once, takes down every link it shared, and forgets everything about it.

## Cloud storage

With a plan, the library lives in the cloud: every computer signed in to the account shows all of it, and keeps on the computer only the clips used there (the rest play from the cloud). Each clip is encrypted by the app before it's uploaded, with a key of its own, in 64 KiB chunks (AES-256-GCM, the format in `crypt.rs`), so any part of it can be read without the rest and seeking works. This server keeps each key wrapped by its master key (`MASTER_KEY`): the bucket, and a copy of the database without that key, hold nothing anyone can read. Deleting a clip for good deletes its key too.

Each clip is up to five files: the clip as it is, a copy that plays in any browser and chat, its picture, an edited clip's original recording, and the rest of its edit folder. Only the clip, its original and its edit folder count against the plan's storage. An edit goes up as the clip's new version: it keeps the original that's up already (and the key it's encrypted with) instead of uploading it again, and the server keeps which version replaced which, so a computer that still knows the old one finds the new one (the list's `replaced`). The list also carries each clip's details (its place in the library, its collections and markers), for computers that don't have it to show it where it belongs. A clip is in the list once it's all up, as a file is in a cloud drive: its files go straight to the bucket, so the server can't tell an upload that's going on from one that stopped (the app closed, its connection gone), and one that never finished goes for good a day on. An upload counts against the storage from the start, so two can't both take the last of the room. But an app sends one clip at a time and never picks an upload up again, so when it starts another, the one before has stopped for good. That one is given up, and the room it took is free at once, so trying a clip again near the limit isn't refused because the try before still counts. One given up that finishes after all (a second copy of the app, signed in with the same token, was still sending it) is kept only if there's room for it then. The app plays a clip that's only in the cloud from a play link (`POST /v1/cloud/clips/{id}/play`): a signed path, for 12 hours, to one file of one clip (`/v1/cloud/play/{id}/video` or `/original`), decrypted as it's read in the ranges asked for, which it hands to ffmpeg as it would a file. A share link of a cloud clip is there at once: it plays the copy that's already uploaded (or, with "Original quality", the clip itself), decrypted on its way out. Deleted clips stay in Recently deleted for 30 days, and their links stop until they're restored.

In the web app, **Your clips** (`clips.hasteclip.com/`) lists them by day, with the storage used, and plays them: the copy made for watching, or with "Original quality" the clip itself, decrypted on the way out for their owner only (`Cache-Control: private`, and never kept by Cloudflare). They can be downloaded (the clip itself, under its own file name), shared (the link is there at once), renamed and deleted, and Recently deleted has Restore and Delete now. Its JSON, signed in by the browser's session cookie, goes through the same functions as the app's `/v1/cloud/…`: `GET /api/cloud` (storage), `GET /api/cloud/clips`, `GET /api/cloud/clips/{id}/thumb`, `…/video` (`?original=1`), `…/download`, `POST …/link`, `POST …/restore`, `PATCH /api/cloud/clips/{id}` (`{"title"}`) and `DELETE /api/cloud/clips/{id}` (`?now=1`). The account page is `clips.hasteclip.com/account`. When a plan ends, its clips stay 90 days to download, or to keep with a new plan; nothing new uploads meanwhile. See `cloud.rs`.

## Privacy

Nothing is stored about who watches or shares beyond:

- a view count per clip
- when the clip was last watched
- the hash of each app's token

Rate limits key on IP addresses in memory only, and those addresses are never written down or logged. The pages have no scripts, cookies or analytics.

For an account, we keep: its email address; for each signed-in app or browser, the hash of its token, what the account page calls it ("Mikael's MacBook Pro", "Firefox on Windows") and the day it was last used; the Google or Discord accounts linked to it (their id for you, and the email they gave); and, with a plan, Stripe's ids for you and your subscription, which plan, and when it renews or ends. Sign-in codes are kept as hashes, for a day. The web app has two cookies, both `HttpOnly`: the session, and a random one that ties an emailed sign-in link to the browser that asked for it. Its only scripts are its own, and there are no analytics.

Charts on the status page come from totals per hour (`hourly`): clips shared, pages opened, videos started, apps signed up, uploads refused and shared clips removed, and how many clips were up. Only how many, never who or which clip. The status page's own checks of the test clip aren't counted.

## Status

[status.hasteclip.com](https://status.hasteclip.com) is a Cloudflare Worker (`status/`), so it answers even when this server doesn't. Every minute it checks, from Cloudflare:

- `/readyz`: `ok`, or a 503 saying whether the database or the bucket isn't answering. The answer is reused for 10 seconds.
- A test clip's page (a `HEAD`, which isn't counted as a view) and its video (the first KiB, which reaches the bucket: Cloudflare doesn't keep videos, see above). Its checks keep it from expiring; take it down like any other with `hasteclip-api remove <clip>`.
- hasteclip.com, and the GitHub releases the app updates from.

It shows `/stats.json` beside them: totals (clips up, ever shared, opened, how much video and storage, apps), the most shared games (only games at least three apps shared clips of; Desktop and Other aren't games), the last 30 days of `hourly`, and each release's downloads from GitHub (installers only, not updates). The answer is reused for a minute. `/stats` sends you to the status page.

[Uptime Kuma](https://kuma.hasteclip.com), in Coolify beside this server, checks the same from here and posts to Discord when something's down; incidents written there show on the status page. When the whole server is down Kuma is too, so the Worker posts that one itself.

`/healthz` is Coolify's health check and only says the server is up, so a database that's away for a minute doesn't make Coolify replace the server.

## Settings

Everything comes from environment variables:

| Variable | Default | |
|---|---|---|
| `DATABASE_URL` | (required) | Postgres |
| `S3_BUCKET`, `S3_ACCESS_KEY`, `S3_SECRET_KEY` | (required) | The bucket, which must already exist. On start, the server sets its rule that unfinished uploads are thrown away after a day |
| `S3_REGION` | `fsn1` | |
| `S3_ENDPOINT` | `https://<region>.your-objectstorage.com` | |
| `SHARE_URL` | `https://clips.hasteclip.com` | Where links point |
| `MAX_CLIP_MB` | `100` | Largest clip, in MiB (the app makes a copy that fits; up to about this a link plays right in a chat) |
| `MAX_UPLOADER_GB` | `10` | Most one app can have shared at once |
| `MAX_CLIPS_PER_DAY` | `100` | Per app |
| `RETENTION_DAYS` | `90` | Remove clips nobody has opened or played in this long (`0`: keep them until unshared) |
| `REPORT_WEBHOOK` | | A Discord webhook that's told about every report |
| `APP_URL` | `https://clips.hasteclip.com` | The web app. Its host must be one of this server's |
| `RESEND_API_KEY` | | [Resend](https://resend.com), for sign-in emails. Without it, codes are written to the log (for running locally) |
| `EMAIL_FROM` | `HasteClip <sign-in@hasteclip.com>` | Who sign-in emails are from (a domain verified in Resend) |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | | "Continue with Google" (a web OAuth client, redirect URI `<APP_URL>/oauth/google/callback`). Without them, the button isn't there |
| `DISCORD_CLIENT_ID`, `DISCORD_CLIENT_SECRET` | | "Continue with Discord" (redirect `<APP_URL>/oauth/discord/callback`) |
| `STRIPE_SECRET_KEY`, `STRIPE_WEBHOOK_SECRET` | | Stripe, for plans. Without them, the plans show but can't be bought |
| `MASTER_KEY` | | 32 bytes, base64: wraps every cloud clip's key. Without it, there's no cloud storage. **Lose it and no cloud clip can be read again**: keep a copy somewhere safe, apart from the database's backups |
| `S3_PATH_STYLE` | `false` | The bucket in the path, not the host name: for an S3 server on your own computer |
| `STRIPE_MANAGED_PAYMENTS` | `true` | `false` only to try Checkout on an account Managed Payments isn't on for yet |
| `PORT` | `8080` | |

## Running it

On your own computer, `scripts/dev.sh` runs it with a Postgres of its own (in `.dev/`, made the first time): the API and share pages at `http://localhost:8080`, the web app at `http://127.0.0.1:8080` (another host, as in production). Sign-in codes are written to the log instead of emailed. It runs an S3 server of its own too (versitygw, fetched the first time, files in `.dev/s3`), and makes a master key for cloud storage (`.dev/master-key`), so sharing and cloud storage work as they do in production. The web app is built the first time; after changing it, `npm run build` in `web/` (a development server reads the new build without being restarted; `npm run dev` there gives a page that reloads as you edit, passing the server's own paths on to it). Point the app at it with `HASTECLIP_API=http://localhost:8080`. `scripts/dev.sh test` runs the tests.

Settings of your own go in `.dev/env` (`export NAME=value` lines): a bucket to share clips to, and for plans, a Stripe sandbox's keys. For those, sign the Stripe CLI in to the sandbox (`stripe login`), run `scripts/stripe-setup.sh` once (the products, prices and portal), then keep `stripe listen --forward-to localhost:8080/v1/billing/webhook --events checkout.session.completed,customer.subscription.created,customer.subscription.updated,customer.subscription.deleted` running and put the `whsec_…` it prints in `.dev/env` as `STRIPE_WEBHOOK_SECRET`. Test card: `4242 4242 4242 4242`.

By hand:

```sh
export DATABASE_URL=postgres://… S3_BUCKET=hasteclip-clips-dev S3_ACCESS_KEY=… S3_SECRET_KEY=…
# Once: make the bucket (or make it in Hetzner's Console)
curl -X PUT --aws-sigv4 aws:amz:fsn1:s3 --user "$S3_ACCESS_KEY:$S3_SECRET_KEY" https://$S3_BUCKET.fsn1.your-objectstorage.com/
cargo run
```

Migrations (`migrations/`) are built into the binary and run when it starts.

Tests need a Postgres they can create databases on, because each test gets a fresh one: `DATABASE_URL=postgres://postgres:postgres@localhost/postgres cargo test`.

## Reports

Every share page has a **Report** link. Reports are saved in the database and, if `REPORT_WEBHOOK` is set, posted to Discord. To deal with them, open a terminal in the container (Coolify → the app → Terminal):

```sh
hasteclip-api reports          # what's open
hasteclip-api remove <clip>    # take a clip down and close its reports
hasteclip-api ban <clip>       # take down everything its uploader shared and stop them sharing more
hasteclip-api dismiss <clip>   # close a clip's reports and keep it up
```

## Deploying

Every push to `main` runs the tests. If they pass, it builds the image, publishes it as `ghcr.io/hasteclip/api`, and tells Coolify to deploy it (see `.github/workflows/ci.yml`).

The web app is at `clips.hasteclip.com`, which is already among the app's domains in Coolify for the shared clips (as `api` is). It needs `RESEND_API_KEY` with hasteclip.com verified in Resend, and for plans, Stripe's live keys and a webhook endpoint at `https://api.hasteclip.com/v1/billing/webhook` sending `checkout.session.completed` and `customer.subscription.*`.

Pushes that change `status/` deploy the status page to Cloudflare and apply its D1 migrations (`.github/workflows/status.yml`, with the `CLOUDFLARE_API_TOKEN` secret and `CLOUDFLARE_ACCOUNT_ID` variable). By hand: `cd status && npm ci && npx wrangler deploy`.

## License

[AGPL-3.0-or-later](LICENSE). If you run a changed copy of this server for others, you have to share its source. The HasteClip name and icon aren't covered by the license; see the app's [TRADEMARKS.md](https://github.com/hasteclip/hasteclip/blob/main/TRADEMARKS.md). Hanken Grotesk (`static/`, `status/public/static/`) is under the SIL Open Font License.
