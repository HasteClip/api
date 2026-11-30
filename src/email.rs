//! Sign-in emails, sent with Resend. Without `RESEND_API_KEY` (running
//! locally), the code and link are written to the log instead.

use serde::Serialize;

use crate::App;

/// The sign-in email: the code in its subject too, so a phone's notification
/// shows it without opening anything. Its digits are never split by a space
/// (one copied or filled in is just the code); only the HTML shows them in
/// two groups of three, apart by styling.
pub async fn send_code(app: &App, to: &str, code: &str, link: &str) -> Result<(), String> {
    let Some(email) = &app.config.email else {
        tracing::info!(to, code, link, "sign-in code (not emailed: RESEND_API_KEY isn't set)");
        return Ok(());
    };
    let message = Message {
        from: &email.from,
        to: [to],
        subject: format!("{code} is your HasteClip code"),
        text: text(code, link),
        html: html(code, link),
    };
    let res = app
        .http
        .post("https://api.resend.com/emails")
        .bearer_auth(&email.resend_key)
        .json(&message)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if res.status().is_success() {
        return Ok(());
    }
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    Err(format!("Resend answered {status}: {body}"))
}

#[derive(Serialize)]
struct Message<'a> {
    from: &'a str,
    to: [&'a str; 1],
    subject: String,
    text: String,
    html: String,
}

fn text(code: &str, link: &str) -> String {
    format!(
        "Your HasteClip sign-in code is {code}\n\n\
         Type it where you asked to sign in, or open this link in the same browser:\n{link}\n\n\
         It works for 10 minutes. If you didn't ask to sign in, you can ignore this email: \
         nobody can sign in without the code.\n"
    )
}

/// Plain, with the code big and the button second: most people type the
/// code (on another device the link only shows it again). Its two halves are
/// spans with no space between them in the source, so copying it gives just
/// the digits.
fn html(code: &str, link: &str) -> String {
    let link = escape(link);
    let (a, b) = code.split_at(code.len() / 2);
    let code = format!(r#"<span>{a}</span><span style="padding-left:0.3em">{b}</span>"#);
    format!(
        r#"<!doctype html><html><body style="margin:0;padding:32px 16px;background:#111215;color:#ececee;font-family:-apple-system,'Segoe UI',Helvetica,Arial,sans-serif">
<div style="max-width:28rem;margin:0 auto">
<p style="margin:0 0 24px;font-weight:600;font-size:16px">HasteClip</p>
<p style="margin:0 0 8px;color:#a2a4ab;font-size:15px">Your sign-in code</p>
<p style="margin:0 0 24px;font-size:36px;font-weight:700;letter-spacing:0.06em;font-variant-numeric:tabular-nums">{code}</p>
<p style="margin:0 0 24px;color:#a2a4ab;font-size:15px;line-height:1.5">Type it where you asked to sign in. Or, in the same browser:</p>
<p style="margin:0 0 32px"><a href="{link}" style="display:inline-block;padding:10px 16px;border-radius:6px;background:#f2f2f3;color:#141518;font-weight:600;font-size:14px;text-decoration:none">Sign in to HasteClip</a></p>
<p style="margin:0;color:#6e7179;font-size:13px;line-height:1.5">It works for 10 minutes. If you didn't ask to sign in, ignore this email: nobody can sign in without the code.</p>
</div></body></html>"#
    )
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_email_has_the_code_and_a_safe_link() {
        let h = html("123456", "https://account.hasteclip.com/login/email?t=a&b=\"c\"");
        // Shown in two groups, copied as one: no whitespace between them.
        assert!(h.contains(r#"<span>123</span><span style="padding-left:0.3em">456</span>"#));
        assert!(!h.contains("123 456"));
        assert!(h.contains("t=a&amp;b=&quot;c&quot;"));
        assert!(text("123456", "https://x").contains("is 123456"));
    }
}
