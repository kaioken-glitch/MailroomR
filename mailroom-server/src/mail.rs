//! Delivers sign-in codes over HTTPS through Postmark or Resend.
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
}

impl Mailer {
    /// MAIL_PROVIDER (postmark or resend), MAIL_API_KEY, MAIL_DRY_RUN.
    /// POSTMARK_SERVER_TOKEN still works for Postmark.
    pub fn from_env(from: Option<String>) -> Result<Self, String> {
        let var = |name| std::env::var(name).unwrap_or_default().trim().to_string();
        let provider = var("MAIL_PROVIDER");
        let mut key = var("MAIL_API_KEY");
        if key.is_empty() && !provider.eq_ignore_ascii_case("resend") {
            key = var("POSTMARK_SERVER_TOKEN");
        }
        Self::choose(&var("MAIL_DRY_RUN"), &provider, key, from)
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

    pub fn describe(&self) -> String {
        match self {
            Mailer::DryRun => "DRY RUN, printed in this window".into(),
            Mailer::Http { provider, from, .. } => format!("emailed from {from} through {}", provider.name()),
        }
    }

    /// Blocking. Returns the provider's message ID. The error text never contains the key or the code.
    pub fn send_code(&self, slug: &str, to: &str, code: &str) -> Result<String, String> {
        let Mailer::Http { provider, url, key, from } = self else {
            println!("DEV ONLY  [{slug}] sign-in code for {to}: {code}");
            return Ok("dry-run".into());
        };
        let name = provider.name();
        let agent = ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_secs(8)).build();
        let request = agent.post(url).set("Accept", "application/json").set("User-Agent", "mailroom-server");
        let subject = "Your Mailroom sign-in code";
        let body = format!("Your Mailroom sign-in code is {code}\n\nIt expires in 10 minutes. If you didn't ask for it, ignore this email.");
        let reply = match provider {
            Provider::Postmark => request.set("X-Postmark-Server-Token", key).send_json(ureq::json!({
                "From": from, "To": to, "Subject": subject, "TextBody": body,
                "MessageStream": "outbound", "TrackOpens": false, "TrackLinks": "None"
            })),
            Provider::Resend => request.set("Authorization", &format!("Bearer {key}")).send_json(ureq::json!({
                "from": from, "to": [to], "subject": subject, "text": body
            })),
        };
        let scrub = |text: String| text.replace(key.as_str(), "[key]").replace(code, "[code]");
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
