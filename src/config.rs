//! Settings, all from environment variables (Coolify sets them in
//! production; a `.env` file is not read, export them yourself locally).

use std::env;

use url::Url;

pub struct Config {
    pub port: u16,
    pub database_url: String,
    /// Where share pages live, like `https://clips.hasteclip.com` (no
    /// trailing slash).
    pub share_url: String,
    /// The web app on the share pages' host (one site, clips.hasteclip.com):
    /// there the share pages and the API keep their addresses, and the rest
    /// is the web app (see `by_host` in `main.rs`).
    pub one_site: bool,
    pub s3: S3,
    pub limits: Limits,
    /// Delete a clip once nobody has opened or played it for this many days.
    /// `None` keeps clips until they're unshared.
    pub retention_days: Option<i32>,
    /// A Discord webhook that hears about new reports.
    pub report_webhook: Option<String>,
    /// The web app, like `https://clips.hasteclip.com`: signing in, the
    /// account, plans (and later people's clips). Its own host, so its
    /// cookies are never sent to the share pages (people's uploads).
    pub app_url: String,
    /// `app_url`'s host (and port, if it has one), which requests for the
    /// web app arrive at.
    pub app_host: String,
    /// Resend, for sign-in codes. Without it, codes are written to the log
    /// instead (for running locally).
    pub email: Option<Email>,
    pub google: Option<OauthApp>,
    pub discord: Option<OauthApp>,
    /// Stripe, for paid plans. Without it, the plans show but can't be
    /// bought.
    pub stripe: Option<Stripe>,
    /// Wraps every cloud clip's key (`MASTER_KEY`, 32 bytes as base64).
    /// Without it, there's no cloud storage. Lose it and no cloud clip can be
    /// read again: keep a copy somewhere safe.
    pub master_key: Option<[u8; 32]>,
}

pub struct Email {
    pub resend_key: String,
    /// Like `HasteClip <sign-in@hasteclip.com>`.
    pub from: String,
}

/// An app registered with Google or Discord for "Continue with …".
pub struct OauthApp {
    pub client_id: String,
    pub client_secret: String,
}

pub struct Stripe {
    pub secret_key: String,
    pub webhook_secret: String,
    /// Stripe as the seller (it handles sales tax and VAT everywhere).
    /// Off only for trying Checkout on an account that isn't approved for
    /// it yet.
    pub managed_payments: bool,
}

pub struct S3 {
    /// Like `https://fsn1.your-objectstorage.com`.
    pub endpoint: Url,
    pub region: String,
    pub bucket: String,
    pub access_key: String,
    pub secret_key: String,
    /// The bucket in the path, not the host name (`S3_PATH_STYLE`): for S3
    /// servers on this computer, which have no host names to give it.
    pub path_style: bool,
}

pub struct Limits {
    pub clip_bytes: i64,
    pub uploader_bytes: i64,
    pub clips_per_day: i64,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let region = optional("S3_REGION").unwrap_or_else(|| "fsn1".into());
        let endpoint = optional("S3_ENDPOINT").unwrap_or_else(|| format!("https://{region}.your-objectstorage.com"));
        let retention_days = number("RETENTION_DAYS", 90)?;
        let app_url = url("APP_URL", "https://clips.hasteclip.com")?;
        let share_url = url("SHARE_URL", "https://clips.hasteclip.com")?;
        let one_site = host_of(&share_url)? == host_of(&app_url)?;
        Ok(Self {
            port: number("PORT", 8080)?,
            database_url: required("DATABASE_URL")?,
            share_url,
            one_site,
            s3: S3 {
                endpoint: endpoint.parse().map_err(|e| format!("S3_ENDPOINT: {e}"))?,
                region,
                bucket: required("S3_BUCKET")?,
                access_key: required("S3_ACCESS_KEY")?,
                secret_key: required("S3_SECRET_KEY")?,
                path_style: optional("S3_PATH_STYLE").is_some_and(|v| v == "1" || v == "true"),
            },
            limits: Limits {
                clip_bytes: number::<i64>("MAX_CLIP_MB", 100)? * 1024 * 1024,
                uploader_bytes: number::<i64>("MAX_UPLOADER_GB", 10)? * 1024 * 1024 * 1024,
                clips_per_day: number("MAX_CLIPS_PER_DAY", 100)?,
            },
            retention_days: (retention_days > 0).then_some(retention_days),
            report_webhook: optional("REPORT_WEBHOOK"),
            app_host: host_of(&app_url)?,
            app_url,
            email: optional("RESEND_API_KEY").map(|resend_key| Email {
                resend_key,
                from: optional("EMAIL_FROM").unwrap_or_else(|| "HasteClip <sign-in@hasteclip.com>".into()),
            }),
            google: oauth_app("GOOGLE")?,
            discord: oauth_app("DISCORD")?,
            stripe: match optional("STRIPE_SECRET_KEY") {
                Some(secret_key) => Some(Stripe {
                    secret_key,
                    webhook_secret: required("STRIPE_WEBHOOK_SECRET")?,
                    managed_payments: optional("STRIPE_MANAGED_PAYMENTS").is_none_or(|v| v != "0" && v != "false"),
                }),
                None => None,
            },
            master_key: optional("MASTER_KEY").map(|k| crate::crypt::master_key(&k)).transpose()?,
        })
    }
}

/// `<NAME>_CLIENT_ID` and `<NAME>_CLIENT_SECRET`, both or neither.
fn oauth_app(name: &str) -> Result<Option<OauthApp>, String> {
    match (optional(&format!("{name}_CLIENT_ID")), optional(&format!("{name}_CLIENT_SECRET"))) {
        (Some(client_id), Some(client_secret)) => Ok(Some(OauthApp { client_id, client_secret })),
        (None, None) => Ok(None),
        _ => Err(format!("set both {name}_CLIENT_ID and {name}_CLIENT_SECRET, or neither")),
    }
}

/// `https://app.hasteclip.com` → `app.hasteclip.com`;
/// `http://127.0.0.1:8080` → `127.0.0.1:8080`.
fn host_of(url: &str) -> Result<String, String> {
    let u = Url::parse(url).map_err(|e| e.to_string())?;
    let host = u.host_str().ok_or_else(|| format!("{url} has no host"))?;
    Ok(match u.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}

fn optional(name: &str) -> Option<String> {
    env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn required(name: &str) -> Result<String, String> {
    optional(name).ok_or_else(|| format!("{name} isn't set"))
}

fn number<T: std::str::FromStr>(name: &str, default: T) -> Result<T, String> {
    match optional(name) {
        Some(v) => v.parse().map_err(|_| format!("{name} isn't a number: {v}")),
        None => Ok(default),
    }
}

fn url(name: &str, default: &str) -> Result<String, String> {
    let v = optional(name).unwrap_or_else(|| default.into());
    Url::parse(&v).map_err(|e| format!("{name}: {e}"))?;
    Ok(v.trim_end_matches('/').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_keep_their_port() {
        assert_eq!(host_of("https://app.hasteclip.com").unwrap(), "app.hasteclip.com");
        assert_eq!(host_of("http://127.0.0.1:8080").unwrap(), "127.0.0.1:8080");
    }
}
