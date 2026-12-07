//! Account mail: text and HTML bodies from the legacy templates
//! (`app/views/mailers/account/new_password.{text,html}.erb`,
//! `account/password_changed.text.erb`,
//! `signups/email_verification.{text,html}.erb`), with one shared HTML
//! layout in place of the legacy `Mail::*Component` markup.
//!
//! Every value spliced into HTML is escaped. Subjects and addresses are
//! checked for line breaks by the transport, not here.

use crate::ports::Mail;

/// HTML escaping for template values.
struct Html;

impl Html {
    fn escape(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&#39;"),
                _ => out.push(c),
            }
        }
        out
    }

    /// The shared layout: a header, the content and a footer line.
    fn layout(header: &str, content: &str, footer: &str) -> String {
        format!(
            "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>{h}</title></head>\n\
             <body style=\"margin:0;padding:0;background:#f6f8fa;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Helvetica,Arial,sans-serif;font-size:14px;line-height:1.5;color:#24292f\">\n\
             <table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\"><tr><td align=\"center\" style=\"padding:24px\">\n\
             <table role=\"presentation\" width=\"544\" cellpadding=\"0\" cellspacing=\"0\" style=\"max-width:544px;background:#ffffff;border:1px solid #d0d7de;border-radius:6px\">\n\
             <tr><td style=\"padding:24px 24px 0;font-size:20px;font-weight:600\">{h}</td></tr>\n\
             <tr><td style=\"padding:16px 24px 24px\">{content}</td></tr>\n\
             </table>\n\
             <p style=\"max-width:544px;color:#57606a;font-size:12px;padding:16px 24px\">{f}</p>\n\
             </td></tr></table></body></html>\n",
            h = Self::escape(header),
            f = Self::escape(footer),
        )
    }

    fn button(text: &str, url: &str) -> String {
        format!(
            "<p style=\"margin:24px 0\"><a href=\"{u}\" style=\"display:inline-block;padding:12px 24px;background:#1f883d;color:#ffffff;font-weight:600;text-decoration:none;border-radius:6px\">{t}</a></p>",
            u = Self::escape(url),
            t = Self::escape(text)
        )
    }
}

/// Builders for account mail.
pub struct AccountMail;

impl AccountMail {
    /// `pluralize(hours, "hour")`, or days above 24 hours, as the legacy
    /// template words the expiry.
    fn expiry(hours: u64) -> String {
        let plural = |n: u64, w: &str| if n == 1 { format!("1 {w}") } else { format!("{n} {w}s") };
        if hours > 24 {
            plural((hours as f64 / 24.0).round() as u64, "day")
        } else {
            plural(hours, "hour")
        }
    }

    /// The password reset link (`AccountMailer#new_password`).
    ///
    /// # Parameters:
    /// - `to`: the verified address.
    /// - `link`: the one-time reset link.
    /// - `hours`: hours until the link expires.
    /// - `web_base`: `GitVault.url`.
    ///
    /// # Returns
    /// The message.
    pub fn password_reset(to: &str, link: &str, hours: u64, web_base: &str) -> Mail {
        let expiry = Self::expiry(hours);
        let again = format!("{web_base}/password_reset");
        let text = format!(
            "We heard that you lost your GitVault password. Sorry about that!\n\n\
             But don\u{2019}t worry! You can use the following link to reset your password:\n\n\
             {link}\n\n\
             If you don\u{2019}t use this link within {expiry}, it will expire. To get a new password reset link, visit {again}\n\n\n\
             Thanks,\nThe GitVault Team\n"
        );
        let content = format!(
            "<p>We heard that you lost your GitVault password. Sorry about that!</p>\
             <p>But don\u{2019}t worry! You can use the following button to reset your password:</p>{button}\
             <p>If you don\u{2019}t use this link within {expiry}, it will expire. <a href=\"{again_h}\" style=\"text-decoration: underline;\">Click here to get a new password reset link</a>.</p>\
             <p>Thanks,<br>The GitVault Team</p>",
            button = Html::button("Reset your password", link),
            again_h = Html::escape(&again),
        );
        Mail {
            to: to.to_owned(),
            subject: "[GitVault] Please reset your password".into(),
            body: text,
            html: Some(Html::layout(
                "Reset your GitVault password",
                &content,
                "You're receiving this email because a password reset was requested for your account.",
            )),
            template: "account/new_password",
        }
    }

    /// The notice after a password change (`AccountMailer#password_changed`).
    ///
    /// # Parameters:
    /// - `to`: a verified address of the account.
    /// - `login`: the account's login.
    /// - `explanation`: what happened, such as `was reset`.
    /// - `web_base`: `GitVault.url`.
    ///
    /// # Returns
    /// The message (text only, as legacy).
    pub fn password_changed(to: &str, login: &str, explanation: &str, web_base: &str) -> Mail {
        let text = format!(
            "Hello {login},\n\n\
             We wanted to let you know that your GitVault password {explanation}.\n\n\
             If you did not perform this action, you can recover access by entering {to} into the form at {web_base}/password_reset\n\n\
             To see this and other security events for your account, visit {web_base}/settings/security-log\n\n\
             Please do not reply to this email with your password. We will never ask for your password, and we strongly discourage you from sharing it with anyone.\n"
        );
        Mail { to: to.to_owned(), subject: "[GitVault] Your password was reset".into(), body: text, html: None, template: "account/password_changed" }
    }

    /// The email address verification link (`SignupsMailer#email_verification`).
    ///
    /// # Parameters:
    /// - `to`: the address to verify.
    /// - `login`: the account's login.
    /// - `link`: the one-time verification link.
    ///
    /// # Returns
    /// The message.
    pub fn email_verification(to: &str, login: &str, link: &str) -> Mail {
        let text = format!(
            "Almost done, @{login}!\n\n\
             To secure your GitVault account, we just need to verify your email address: {to}.\n\n\
             Click the link below to verify your email address:\n{link}\n\n\
             This will let you receive notifications and password resets from GitVault.\n\n\n\n\
             You're receiving this email because you recently created a new GitVault account or added a new email address. If this wasn\u{2019}t you, please ignore this email.\n"
        );
        let content = format!(
            "<p>To secure your GitVault account, we just need to verify your email address: <strong>{to_h}</strong>.</p>{button}\
             <p>This will let you receive notifications and password resets from GitVault.</p>\
             <p>Button not working? Paste the following link into your browser: <br><a href=\"{link_h}\" style=\"word-break:break-all\">{link_h}</a></p>",
            to_h = Html::escape(to),
            link_h = Html::escape(link),
            button = Html::button("Verify email address", link),
        );
        Mail {
            to: to.to_owned(),
            subject: "[GitVault] Please verify your email address.".into(),
            body: text,
            html: Some(Html::layout(
                "Almost done!",
                &content,
                "You\u{2019}re receiving this email because you recently created a new GitVault account or added a new email address. If this wasn\u{2019}t you, please ignore this email.",
            )),
            template: "signups/email_verification",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_mail_has_text_and_escaped_html() {
        let m = AccountMail::password_reset("a@example.test", "https://gv.test/password_reset/abc", 3, "https://gv.test");
        assert!(m.body.contains("https://gv.test/password_reset/abc"));
        assert!(m.body.contains("within 3 hours"));
        let html = m.html.unwrap();
        assert!(html.contains("href=\"https://gv.test/password_reset/abc\""));
        assert!(html.contains("Reset your password"));
        assert_eq!(AccountMail::expiry(1), "1 hour");
        assert_eq!(AccountMail::expiry(72), "3 days");
        let v = AccountMail::email_verification("x@example.test", "o<b>", "https://gv.test/v?a=1&b=2");
        assert!(v.html.as_deref().unwrap().contains("https://gv.test/v?a=1&amp;b=2"));
        assert!(v.body.contains("@o<b>"));
        let c = AccountMail::password_changed("x@example.test", "octo", "was reset", "https://gv.test");
        assert!(c.body.starts_with("Hello octo,") && c.html.is_none());
        assert!(!format!("{m:?}", m = AccountMail::password_reset("a@b", "SECRETLINK", 1, "x")).contains("SECRETLINK"));
    }
}
