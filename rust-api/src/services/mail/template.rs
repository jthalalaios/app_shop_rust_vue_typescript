//! Email templates: one responsive, themed layout and the messages built on it.
//!
//! * Table layout with inline styles: Outlook, Gmail and Apple Mail all render it the same.
//! * The theme comes from configuration (`APP_NAME`, `MAIL_BRAND_COLOR`). Text colour on the
//!   accent is picked for WCAG contrast, and tints are derived from the accent, so any brand
//!   colour gives a readable email.
//! * Dark mode follows the reader's system (`prefers-color-scheme`); clients that recolour
//!   emails themselves get colours that survive inversion.
//! * Text comes from the `mail.*` keys of the language catalogs, in the recipient's
//!   language. Every dynamic value is HTML-escaped. Each email also has a plain-text part.

use std::fmt::Write as _;

use chrono::Datelike;

use crate::support::i18n::{Locale, translate};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    pub subject: String,
    pub html: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rgb(u8, u8, u8);

impl Rgb {
    fn parse(hex: &str) -> Option<Self> {
        let hex = hex.strip_prefix('#')?;
        if hex.len() != 6 {
            return None;
        }
        let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        Some(Rgb(channel(0)?, channel(2)?, channel(4)?))
    }

    fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }

    /// `amount` of `other` mixed into this colour (0.0 to 1.0)
    fn mix(self, other: Rgb, amount: f64) -> Rgb {
        let blend = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * amount).round() as u8;
        Rgb(blend(self.0, other.0), blend(self.1, other.1), blend(self.2, other.2))
    }

    /// WCAG 2 relative luminance
    fn luminance(self) -> f64 {
        let linear = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.039_28 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * linear(self.0) + 0.7152 * linear(self.1) + 0.0722 * linear(self.2)
    }

    fn contrast(self, other: Rgb) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

const WHITE: Rgb = Rgb(255, 255, 255);
const INK: Rgb = Rgb(17, 24, 39);

/// The brand look of every email, built once from configuration
#[derive(Debug, Clone)]
pub struct Theme {
    pub app_name: String,
    pub app_url: String,
    accent: String,
    /// Text drawn on the accent (white or near-black, whichever reads better)
    on_accent: String,
    /// Pale tint of the accent (light mode panels)
    accent_soft: String,
    /// Dark tint of the accent (dark mode panels)
    accent_deep: String,
    /// The accent lightened for links on a dark background
    accent_light: String,
}

impl Theme {
    pub fn new(app_name: &str, app_url: &str, brand_color: &str) -> Self {
        // Configuration validates the colour; the default is the storefront's indigo
        let accent = Rgb::parse(brand_color).unwrap_or(Rgb(0x4f, 0x46, 0xe5));
        let on_accent = if accent.contrast(WHITE) >= accent.contrast(INK) { WHITE } else { INK };
        Self {
            app_name: app_name.to_owned(),
            app_url: app_url.to_owned(),
            accent: accent.hex(),
            on_accent: on_accent.hex(),
            accent_soft: accent.mix(WHITE, 0.9).hex(),
            accent_deep: accent.mix(Rgb(15, 17, 26), 0.75).hex(),
            accent_light: accent.mix(WHITE, 0.45).hex(),
        }
    }
}

/// Escapes text for HTML element content and quoted attribute values
pub fn escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    for c in raw.chars() {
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

/// One localised string with its arguments filled in (plain text, not escaped)
fn tr(locale: Locale, key: &str, args: &[(&'static str, String)]) -> String {
    translate(locale, key, args)
}

/// "24 hours", "1 ώρα", "90 minutes"
pub fn duration_text(locale: Locale, minutes: u64) -> String {
    let (count, one, other) = if minutes >= 60 && minutes.is_multiple_of(60) {
        (minutes / 60, "mail.duration.hours_one", "mail.duration.hours_other")
    } else {
        (minutes, "mail.duration.minutes_one", "mail.duration.minutes_other")
    };
    tr(locale, if count == 1 { one } else { other }, &[("count", count.to_string())])
}

/// Building blocks of the email body. Every method escapes its text.
struct Body<'a> {
    theme: &'a Theme,
    html: String,
    text: String,
}

impl<'a> Body<'a> {
    fn new(theme: &'a Theme) -> Self {
        Self { theme, html: String::new(), text: String::new() }
    }

    fn heading(&mut self, text: &str) -> &mut Self {
        let _ = write!(
            self.html,
            r#"<h1 class="em-ink" style="margin:0 0 16px;font-size:24px;line-height:32px;font-weight:700;color:#111827;">{}</h1>"#,
            escape(text)
        );
        let _ = write!(self.text, "{text}\n{}\n\n", "=".repeat(text.chars().count().min(60)));
        self
    }

    fn paragraph(&mut self, text: &str) -> &mut Self {
        let _ = write!(
            self.html,
            r#"<p class="em-ink" style="margin:0 0 16px;font-size:16px;line-height:26px;color:#1f2937;">{}</p>"#,
            escape(text)
        );
        let _ = write!(self.text, "{text}\n\n");
        self
    }

    fn muted(&mut self, text: &str) -> &mut Self {
        let _ = write!(
            self.html,
            r#"<p class="em-muted" style="margin:0 0 12px;font-size:14px;line-height:22px;color:#6b7280;">{}</p>"#,
            escape(text)
        );
        let _ = write!(self.text, "{text}\n\n");
        self
    }

    /// Bulletproof button: a table cell with the accent background, so it shows even when
    /// images and CSS backgrounds are blocked
    fn button(&mut self, url: &str, label: &str) -> &mut Self {
        let t = self.theme;
        let _ = write!(
            self.html,
            r#"<table role="presentation" border="0" cellspacing="0" cellpadding="0" style="margin:8px 0 24px;"><tr><td align="center" bgcolor="{accent}" style="border-radius:10px;background:{accent};"><a href="{url}" target="_blank" rel="noopener" class="em-button" style="display:inline-block;padding:14px 28px;font-size:16px;line-height:20px;font-weight:600;color:{on};text-decoration:none;border-radius:10px;">{label}</a></td></tr></table>"#,
            accent = t.accent,
            on = t.on_accent,
            url = escape(url),
            label = escape(label),
        );
        let _ = write!(self.text, "{label}:\n{url}\n\n");
        self
    }

    /// A highlighted note on a tint of the accent
    fn callout(&mut self, text: &str) -> &mut Self {
        let t = self.theme;
        let _ = write!(
            self.html,
            r#"<table role="presentation" width="100%" border="0" cellspacing="0" cellpadding="0" style="margin:0 0 20px;"><tr><td class="em-soft" style="padding:12px 16px;border-radius:10px;background:{soft};border-left:4px solid {accent};font-size:14px;line-height:22px;color:#1f2937;"><span class="em-ink">{text}</span></td></tr></table>"#,
            soft = t.accent_soft,
            accent = t.accent,
            text = escape(text),
        );
        let _ = write!(self.text, "{text}\n\n");
        self
    }

    /// The link written out, for clients that hide or break the button
    fn link_fallback(&mut self, intro: &str, url: &str) -> &mut Self {
        let t = self.theme;
        let _ = write!(
            self.html,
            r#"<p class="em-muted" style="margin:0 0 6px;font-size:13px;line-height:20px;color:#6b7280;">{intro}</p><p style="margin:0 0 20px;font-size:13px;line-height:20px;word-break:break-all;"><a href="{url}" target="_blank" rel="noopener" class="em-link" style="color:{accent};text-decoration:underline;">{url}</a></p>"#,
            intro = escape(intro),
            url = escape(url),
            accent = t.accent,
        );
        self
    }

    fn divider(&mut self) -> &mut Self {
        self.html.push_str(r#"<hr class="em-rule" style="border:0;border-top:1px solid #e5e7eb;margin:8px 0 20px;">"#);
        self.text.push_str("--\n\n");
        self
    }
}

/// Wraps a body in the themed page: preheader, brand header, card, footer
fn layout(theme: &Theme, locale: Locale, subject: &str, preheader: &str, body: Body<'_>) -> (String, String) {
    let year = chrono::Utc::now().year().to_string();
    let app = theme.app_name.clone();
    let footer_auto = tr(locale, "mail.footer.automated", &[]);
    let footer_copy = tr(locale, "mail.footer.copyright", &[("year", year), ("app", app.clone())]);
    let initial = app.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="{lang}" xmlns="http://www.w3.org/1999/xhtml">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="X-UA-Compatible" content="IE=edge">
<meta name="x-apple-disable-message-reformatting">
<meta name="color-scheme" content="light dark">
<meta name="supported-color-schemes" content="light dark">
<title>{subject}</title>
<style>
  :root {{ color-scheme: light dark; supported-color-schemes: light dark; }}
  body {{ margin: 0; padding: 0; width: 100% !important; -webkit-text-size-adjust: 100%; -ms-text-size-adjust: 100%; }}
  table, td {{ border-collapse: collapse; mso-table-lspace: 0; mso-table-rspace: 0; }}
  a {{ text-decoration: none; }}
  @media only screen and (max-width: 620px) {{
    .em-container {{ width: 100% !important; }}
    .em-pad {{ padding-left: 20px !important; padding-right: 20px !important; }}
  }}
  @media (prefers-color-scheme: dark) {{
    .em-bg {{ background: #0b0d14 !important; }}
    .em-card {{ background: #151826 !important; border-color: #262a3d !important; }}
    .em-ink {{ color: #e5e7eb !important; }}
    .em-muted {{ color: #9ca3af !important; }}
    .em-soft {{ background: {deep} !important; color: #e5e7eb !important; }}
    .em-link {{ color: {light} !important; }}
    .em-rule {{ border-top-color: #262a3d !important; }}
  }}
  [data-ogsc] .em-ink {{ color: #e5e7eb !important; }}
  [data-ogsc] .em-muted {{ color: #9ca3af !important; }}
  [data-ogsc] .em-link {{ color: {light} !important; }}
</style>
</head>
<body class="em-bg" style="margin:0;padding:0;background:#f3f4f8;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,'Helvetica Neue',Arial,sans-serif;">
<div style="display:none;max-height:0;overflow:hidden;mso-hide:all;font-size:1px;line-height:1px;color:transparent;opacity:0;">{preheader}&#8199;&#847;&#8199;&#847;&#8199;&#847;&#8199;&#847;&#8199;&#847;&#8199;&#847;</div>
<table role="presentation" class="em-bg" width="100%" border="0" cellspacing="0" cellpadding="0" style="background:#f3f4f8;">
<tr><td align="center" style="padding:32px 12px;">
  <table role="presentation" class="em-container" width="600" border="0" cellspacing="0" cellpadding="0" style="width:600px;max-width:600px;">
    <tr><td class="em-pad" style="padding:0 8px 20px;">
      <a href="{url}" target="_blank" rel="noopener" style="text-decoration:none;">
        <table role="presentation" border="0" cellspacing="0" cellpadding="0"><tr>
          <td width="36" height="36" align="center" bgcolor="{accent}" style="width:36px;height:36px;border-radius:10px;background:{accent};color:{on};font-size:18px;font-weight:700;line-height:36px;">{initial}</td>
          <td class="em-ink" style="padding-left:10px;font-size:18px;font-weight:700;color:#111827;">{app_html}</td>
        </tr></table>
      </a>
    </td></tr>
    <tr><td>
      <!-- separate borders: border-radius is ignored on collapsed table borders -->
      <table role="presentation" class="em-card" width="100%" border="0" cellspacing="0" cellpadding="0" style="border-collapse:separate;background:#ffffff;border:1px solid #e5e7eb;border-radius:16px;overflow:hidden;">
        <tr><td height="6" bgcolor="{accent}" style="height:6px;line-height:6px;font-size:0;background:{accent};border-radius:15px 15px 0 0;">&nbsp;</td></tr>
        <tr><td class="em-pad" style="padding:36px 40px 20px;">{body}</td></tr>
      </table>
    </td></tr>
    <tr><td class="em-pad" align="center" style="padding:24px 8px 0;">
      <p class="em-muted" style="margin:0 0 6px;font-size:12px;line-height:18px;color:#6b7280;">{footer_auto}</p>
      <p class="em-muted" style="margin:0;font-size:12px;line-height:18px;color:#6b7280;">{footer_copy} · <a href="{url}" target="_blank" rel="noopener" class="em-link" style="color:{accent};">{host}</a></p>
    </td></tr>
  </table>
</td></tr>
</table>
</body>
</html>
"#,
        lang = locale.as_str(),
        subject = escape(subject),
        preheader = escape(preheader),
        url = escape(&theme.app_url),
        host = escape(theme.app_url.split_once("://").map_or(theme.app_url.as_str(), |(_, h)| h)),
        accent = theme.accent,
        on = theme.on_accent,
        deep = theme.accent_deep,
        light = theme.accent_light,
        initial = escape(&initial),
        app_html = escape(&app),
        body = body.html,
        footer_auto = escape(&footer_auto),
        footer_copy = escape(&footer_copy),
    );

    let text = format!("{}--\n{footer_auto}\n{footer_copy}\n{}\n", body.text, theme.app_url);
    (html, text)
}

/// "Confirm your email address" after a password registration
pub fn verify_email(theme: &Theme, locale: Locale, name: &str, email: &str, url: &str, valid_minutes: u64) -> Rendered {
    let app = || ("app", theme.app_name.clone());
    let subject = tr(locale, "mail.verify.subject", &[app()]);
    let preheader = tr(locale, "mail.verify.preheader", &[app()]);
    let expiry = tr(locale, "mail.verify.expiry", &[("duration", duration_text(locale, valid_minutes))]);

    let mut body = Body::new(theme);
    body.heading(&tr(locale, "mail.verify.heading", &[]))
        .paragraph(&tr(locale, "mail.greeting", &[("name", name.to_owned())]))
        .paragraph(&tr(locale, "mail.verify.intro", &[app(), ("email", email.to_owned())]))
        .button(url, &tr(locale, "mail.verify.button", &[]))
        .callout(&expiry)
        .link_fallback(&tr(locale, "mail.verify.fallback", &[]), url)
        .divider()
        .muted(&tr(locale, "mail.verify.ignore", &[]))
        .muted(&tr(locale, "mail.signoff", &[app()]));

    let (html, text) = layout(theme, locale, &subject, &preheader, body);
    Rendered { subject, html, text }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(color: &str) -> Theme {
        Theme::new("Shop", "https://shop.example.com", color)
    }

    #[test]
    fn escapes_markup() {
        assert_eq!(escape(r#"<b>"Tom" & 'Jerry'</b>"#), "&lt;b&gt;&quot;Tom&quot; &amp; &#39;Jerry&#39;&lt;/b&gt;");
    }

    #[test]
    fn text_on_the_accent_stays_readable() {
        assert_eq!(theme("#4f46e5").on_accent, "#ffffff");
        assert_eq!(theme("#facc15").on_accent, "#111827");
        assert_eq!(theme("#ffffff").on_accent, "#111827");
        assert_eq!(theme("#000000").on_accent, "#ffffff");
        // Garbage falls back to the default accent
        assert_eq!(theme("blue").accent, "#4f46e5");
    }

    #[test]
    fn tints_derive_from_the_accent() {
        let t = theme("#4f46e5");
        assert_eq!(t.accent, "#4f46e5");
        assert_ne!(t.accent_soft, t.accent);
        assert!(Rgb::parse(&t.accent_soft).unwrap().luminance() > 0.8);
        assert!(Rgb::parse(&t.accent_deep).unwrap().luminance() < 0.05);
    }

    #[test]
    fn durations_are_localised_and_pluralised() {
        assert_eq!(duration_text(Locale::En, 1440), "24 hours");
        assert_eq!(duration_text(Locale::En, 60), "1 hour");
        assert_eq!(duration_text(Locale::En, 90), "90 minutes");
        assert_eq!(duration_text(Locale::El, 60), "1 ώρα");
        assert_eq!(duration_text(Locale::El, 1440), "24 ώρες");
    }

    #[test]
    fn verification_email_is_complete_and_escaped() {
        let url = "https://shop.example.com/verify-email?token=shop_abc&x=1";
        let email = verify_email(&theme("#4f46e5"), Locale::En, "<script>alert(1)</script>", "a@b.co", url, 1440);
        assert!(email.subject.contains("Shop"));
        assert!(!email.html.contains("<script>alert"));
        assert!(email.html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        // The link, attribute-escaped, in the button and the fallback
        // Button href, fallback href and fallback text
        assert_eq!(email.html.matches("verify-email?token=shop_abc&amp;x=1").count(), 3);
        assert!(email.html.contains(r#"lang="en""#));
        assert!(email.html.contains("prefers-color-scheme: dark"));
        assert!(email.html.contains("24 hours"));
        // The plain-text part carries the raw link and no markup
        assert!(email.text.contains(url));
        assert!(email.text.contains("<script>alert(1)</script>"));
        assert!(!email.text.contains("<table"));
        // No unfilled placeholders anywhere
        for part in [&email.subject, &email.html, &email.text] {
            assert!(!part.contains("{app}") && !part.contains("{name}") && !part.contains("{duration}"));
        }
    }

    #[test]
    fn verification_email_in_greek() {
        let email = verify_email(&theme("#0ea5e9"), Locale::El, "Μαρία", "m@x.gr", "https://x/verify-email?token=t", 1440);
        assert!(email.html.contains(r#"lang="el""#));
        assert!(email.html.contains("Μαρία"));
        assert!(email.html.contains("24 ώρες"));
        assert_ne!(email.subject, verify_email(&theme("#0ea5e9"), Locale::En, "M", "m@x.gr", "u", 1440).subject);
    }
}
