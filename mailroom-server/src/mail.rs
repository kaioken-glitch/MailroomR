//! Delivers sign-in codes through Postmark or Resend (HTTPS), or any SMTP server.
use lettre::{message::MultiPart, transport::smtp::authentication::Credentials, Message, SmtpTransport, Transport};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Provider { Postmark, Resend }

impl Provider {
    fn name(self) -> &'static str {
        match self { Provider::Postmark => "Postmark", Provider::Resend => "Resend" }
    }
}

pub enum Mailer {
    /// Prints codes to the console. Development only.
    DryRun,
    Http { provider: Provider, url: String, key: String, from: String },
    Smtp { relay: SmtpTransport, host: String, password: String, from: String },
}

impl Mailer {
    /// MAIL_PROVIDER (postmark, resend or smtp), MAIL_API_KEY, MAIL_DRY_RUN.
    /// SMTP uses SMTP_HOST, SMTP_PORT (587 if unset), SMTP_USER and SMTP_PASS.
    /// POSTMARK_SERVER_TOKEN still works for Postmark.
    pub fn from_env(from: Option<String>) -> Result<Self, String> {
        let var = |name| std::env::var(name).unwrap_or_default().trim().to_string();
        let provider = var("MAIL_PROVIDER");
        let dry = matches!(var("MAIL_DRY_RUN").to_lowercase().as_str(), "true" | "1");
        if provider.eq_ignore_ascii_case("smtp") && !dry {
            return Self::smtp(&var("SMTP_HOST"), &var("SMTP_PORT"), var("SMTP_USER"), var("SMTP_PASS"), from);
        }
        let from = Some(var("FROM_ADDRESS")).filter(|v| !v.is_empty()).or(from);
        let mut key = if provider.eq_ignore_ascii_case("resend") { var("RESEND_API_KEY") } else { String::new() };
        if key.is_empty() {
            key = var("MAIL_API_KEY");
        }
        if key.is_empty() && !provider.eq_ignore_ascii_case("resend") {
            key = var("POSTMARK_SERVER_TOKEN");
        }
        Self::choose(&var("MAIL_DRY_RUN"), &provider, key, from)
    }

    /// Private addresses are on the inbound domain, which only Postmark has verified. With
    /// MAIL_PROVIDER=resend, POSTMARK_SERVER_TOKEN keeps their mail going through Postmark.
    pub fn personal_from_env(from: Option<String>) -> Result<Option<Self>, String> {
        let var = |name| std::env::var(name).unwrap_or_default().trim().to_string();
        let token = var("POSTMARK_SERVER_TOKEN");
        if !var("MAIL_PROVIDER").eq_ignore_ascii_case("resend") || token.is_empty() {
            return Ok(None);
        }
        let from = Some(var("FROM_ADDRESS")).filter(|v| !v.is_empty()).or(from);
        Self::choose(&var("MAIL_DRY_RUN"), "postmark", token, from).map(Some)
    }

    pub fn choose(dry_run: &str, provider: &str, key: String, from: Option<String>) -> Result<Self, String> {
        match dry_run.to_lowercase().as_str() {
            "true" | "1" => return Ok(Mailer::DryRun),
            "" | "false" | "0" => {}
            other => return Err(format!("MAIL_DRY_RUN must be true or false, not '{other}'")),
        }
        let (provider, url) = match provider.to_lowercase().as_str() {
            "" | "postmark" => (Provider::Postmark, "https://api.postmarkapp.com/email"),
            "resend" => (Provider::Resend, "https://api.resend.com/emails"),
            other => return Err(format!("MAIL_PROVIDER must be postmark or resend, not '{other}'")),
        };
        if key.is_empty() {
            return Err("set MAIL_API_KEY, or MAIL_DRY_RUN=true for local testing".into());
        }
        // Postmark's test token answers 200 and delivers nothing.
        if key.eq_ignore_ascii_case("POSTMARK_API_TEST") {
            return Err("POSTMARK_API_TEST never delivers mail; use a live server token".into());
        }
        if provider == Provider::Resend && !key.starts_with("re_") {
            return Err("MAIL_API_KEY is not a Resend key (they start with re_)".into());
        }
        let from = from.ok_or("add mail_from = \"...\" to the server config")?;
        Ok(Mailer::Http { provider, url: url.into(), key, from })
    }

    /// Always encrypted: port 465 starts with TLS, any other port must offer STARTTLS.
    pub fn smtp(host: &str, port: &str, user: String, password: String, from: Option<String>) -> Result<Self, String> {
        if host.is_empty() || user.is_empty() || password.is_empty() {
            return Err("set SMTP_HOST, SMTP_USER and SMTP_PASS".into());
        }
        let port: u16 = if port.is_empty() { 587 } else { port.parse().map_err(|_| "SMTP_PORT must be a number")? };
        let from = from.ok_or("add mail_from = \"...\" to the server config")?;
        let builder = if port == 465 { SmtpTransport::relay(host) } else { SmtpTransport::starttls_relay(host) };
        let relay = builder
            .map_err(|e| format!("SMTP_HOST: {e}"))?
            .port(port)
            .credentials(Credentials::new(user, password.clone()))
            .timeout(Some(Duration::from_secs(8)))
            .build();
        Ok(Mailer::Smtp { relay, host: host.into(), password, from })
    }

    pub fn describe(&self) -> String {
        match self {
            Mailer::DryRun => "DRY RUN, printed in this window".into(),
            Mailer::Smtp { host, from, .. } => format!("emailed from {from} through SMTP server {host}"),
            Mailer::Http { provider, from, .. } => format!("emailed from {from} through {}", provider.name()),
        }
    }

    /// Blocking. Returns the provider's message ID. The error text never contains the key or the code.
    pub fn send_code(&self, slug: &str, to: &str, code: &str) -> Result<String, String> {
        if matches!(self, Mailer::DryRun) {
            println!("DEV ONLY  [{slug}] sign-in code for {to}: {code}");
            return Ok("dry-run".into());
        }
        let body = format!("Your Mailroom sign-in code is {code}\n\nIt expires in 10 minutes. If you didn't ask for it, ignore this email.");
        self.send(None, to, "Your Mailroom sign-in code", &body).map_err(|e| e.replace(code, "[code]"))
    }

    /// Blocking. `sender` replaces the configured From address. Errors never contain the key.
    pub fn send(&self, sender: Option<&str>, to: &str, subject: &str, body: &str) -> Result<String, String> {
        self.deliver(sender, to, subject, body, None)
    }

    /// The invitation email. A dry run saves it to invite-preview.html so it can be opened in a browser.
    pub fn send_invite(&self, to: &str, subject: &str, text: &str, html: &str) -> Result<String, String> {
        if matches!(self, Mailer::DryRun) {
            std::fs::write("invite-preview.html", html).map_err(|e| e.to_string())?;
            println!("DEV ONLY  invitation to {to}: {subject}\n{text}\nOpen invite-preview.html to see the email.");
            return Ok("dry-run".into());
        }
        self.deliver(None, to, subject, text, Some(html))
    }

    fn deliver(&self, sender: Option<&str>, to: &str, subject: &str, body: &str, html: Option<&str>) -> Result<String, String> {
        let (provider, url, key, from) = match self {
            Mailer::DryRun => {
                println!("DEV ONLY  mail to {to}: {subject}");
                return Ok("dry-run".into());
            }
            Mailer::Smtp { relay, password, from, .. } => {
                let message = Message::builder()
                    .from(sender.unwrap_or(from).parse().map_err(|_| "sender is not a valid address")?)
                    .to(to.parse().map_err(|_| "recipient is not a valid address")?)
                    .subject(subject);
                let message = match html {
                    Some(html) => message.multipart(MultiPart::alternative_plain_html(body.to_string(), html.to_string())),
                    None => message.body(body.to_string()),
                }
                .map_err(|e| e.to_string())?;
                // SMTP gives no message ID, so log the server's reply line instead.
                return relay
                    .send(&message)
                    .map(|r| r.message().collect::<Vec<_>>().join(" "))
                    .map_err(|e| e.to_string().replace(password.as_str(), "[password]"));
            }
            Mailer::Http { provider, url, key, from } => (provider, url, key, from),
        };
        let from = sender.unwrap_or(from);
        let name = provider.name();
        let agent = ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_secs(8)).build();
        let request = agent.post(url).set("Accept", "application/json").set("User-Agent", "mailroom-server");
        let mut payload = match provider {
            Provider::Postmark => ureq::json!({
                "From": from, "To": to, "Subject": subject, "TextBody": body,
                "MessageStream": "outbound", "TrackOpens": false, "TrackLinks": "None"
            }),
            Provider::Resend => ureq::json!({
                "from": from, "to": [to], "subject": subject, "text": body
            }),
        };
        if let Some(html) = html {
            payload[if *provider == Provider::Postmark { "HtmlBody" } else { "html" }] = html.into();
        }
        let request = match provider {
            Provider::Postmark => request.set("X-Postmark-Server-Token", key),
            Provider::Resend => request.set("Authorization", &format!("Bearer {key}")),
        };
        let reply = request.send_json(payload);
        let scrub = |text: String| text.replace(key.as_str(), "[key]");
        match reply {
            Ok(r) if r.status() == 200 => {
                let v: serde_json::Value = r.into_json().map_err(|_| format!("{name} sent an unreadable reply"))?;
                // A 200 counts only if the provider names the message it accepted.
                let id = match provider {
                    Provider::Postmark if v["ErrorCode"].as_i64() == Some(0) => v["MessageID"].as_str(),
                    Provider::Postmark => None,
                    Provider::Resend => v["id"].as_str(),
                };
                id.filter(|id| !id.is_empty())
                    .map(str::to_string)
                    .ok_or_else(|| scrub(format!("{name} did not accept the message: {v}")))
            }
            Ok(r) => Err(format!("{name} replied {}", r.status())),
            Err(ureq::Error::Status(status, r)) => Err(scrub(format!("{name} replied {status}: {}", r.into_string().unwrap_or_default()))),
            Err(e) => Err(scrub(format!("cannot reach {name}: {e}"))),
        }
    }
}
