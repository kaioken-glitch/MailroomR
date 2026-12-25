//! Delivers sign-in codes through Postmark's send API.
use std::time::Duration;

const POSTMARK: &str = "https://api.postmarkapp.com/email";

pub enum Mailer {
    /// Prints codes to the console. Development only.
    DryRun,
    Postmark { url: String, token: String, from: String },
}

impl Mailer {
    /// MAIL_DRY_RUN=true prints codes. Otherwise a token and a sender are required.
    pub fn from_env(from: Option<String>) -> Result<Self, String> {
        let var = |name| std::env::var(name).unwrap_or_default().trim().to_string();
        Self::choose(&var("MAIL_DRY_RUN"), var("POSTMARK_SERVER_TOKEN"), from)
    }

    pub fn choose(dry_run: &str, token: String, from: Option<String>) -> Result<Self, String> {
        match dry_run.to_lowercase().as_str() {
            "true" | "1" => Ok(Mailer::DryRun),
            "" | "false" | "0" => {
                if token.is_empty() {
                    return Err("set POSTMARK_SERVER_TOKEN, or MAIL_DRY_RUN=true for local testing".into());
                }
                let from = from.ok_or("add mail_from = \"...\" to the server config")?;
                Ok(Mailer::Postmark { url: POSTMARK.into(), token, from })
            }
            other => Err(format!("MAIL_DRY_RUN must be true or false, not '{other}'")),
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Mailer::DryRun => "DRY RUN, printed in this window".into(),
            Mailer::Postmark { from, .. } => format!("emailed from {from} through Postmark"),
        }
    }

    /// Blocking. The error text never contains the token or the code.
    pub fn send_code(&self, slug: &str, to: &str, code: &str) -> Result<(), String> {
        let Mailer::Postmark { url, token, from } = self else {
            println!("DEV ONLY  [{slug}] sign-in code for {to}: {code}");
            return Ok(());
        };
        let agent = ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_secs(8)).build();
        let reply = agent.post(url)
            .set("Accept", "application/json")
            .set("X-Postmark-Server-Token", token)
            .send_json(ureq::json!({
                "From": from,
                "To": to,
                "Subject": "Your Mailroom sign-in code",
                "TextBody": format!("Your Mailroom sign-in code is {code}\n\nIt expires in 10 minutes. If you didn't ask for it, ignore this email."),
                "MessageStream": "outbound",
                "TrackOpens": false,
                "TrackLinks": "None"
            }));
        match reply {
            Ok(r) if r.status() == 200 => Ok(()),
            Ok(r) => Err(format!("Postmark replied {}", r.status())),
            Err(ureq::Error::Status(status, r)) => Err(format!("Postmark replied {status}: {}", r.into_string().unwrap_or_default())),
            Err(e) => Err(format!("cannot reach Postmark: {e}")),
        }
    }
}
