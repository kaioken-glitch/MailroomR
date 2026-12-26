//! Google sign-in: trades the desktop app's one-time code for a verified email address.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone)]
pub struct Google { pub client_id: String, secret: String }

impl Google {
    /// None unless both GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET are set.
    pub fn from_env() -> Option<Self> {
        let var = |name| std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        Some(Google { client_id: var("GOOGLE_CLIENT_ID")?, secret: var("GOOGLE_CLIENT_SECRET")? })
    }

    /// Blocking. The ID token comes straight from Google over TLS, so its claims can be trusted.
    pub fn email(&self, code: &str, verifier: &str, redirect: &str, now: i64) -> Result<String, String> {
        let agent = ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_secs(8)).build();
        let reply: Value = agent
            .post("https://oauth2.googleapis.com/token")
            .send_form(&[
                ("grant_type", "authorization_code"), ("code", code), ("code_verifier", verifier),
                ("redirect_uri", redirect), ("client_id", &self.client_id), ("client_secret", &self.secret),
            ])
            .map_err(|e| match e {
                ureq::Error::Status(s, r) => format!("Google replied {s}: {}", r.into_string().unwrap_or_default()),
                e => format!("cannot reach Google: {e}"),
            })?
            .into_json()
            .map_err(|_| "unreadable reply from Google".to_string())?;
        let claims = reply["id_token"].as_str()
            .and_then(|t| t.split('.').nth(1))
            .and_then(|p| URL_SAFE_NO_PAD.decode(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or("Google sent no readable ID token")?;
        verified_email(&claims, &self.client_id, now)
    }
}

pub fn verified_email(c: &Value, client_id: &str, now: i64) -> Result<String, String> {
    let issuer = matches!(c["iss"].as_str(), Some("accounts.google.com" | "https://accounts.google.com"));
    if !issuer || c["aud"].as_str() != Some(client_id) || c["exp"].as_i64().unwrap_or(0) <= now {
        return Err("ID token is not for this app or has expired".into());
    }
    let email = c["email"].as_str().unwrap_or_default().to_lowercase();
    // Google only speaks for Gmail and for domains it hosts (the "hd" claim).
    let owns = email.ends_with("@gmail.com")
        || c["hd"].as_str().is_some_and(|hd| email.ends_with(&format!("@{}", hd.to_lowercase())));
    if c["email_verified"].as_bool() != Some(true) || !owns {
        return Err("Google does not vouch for this address".into());
    }
    Ok(email)
}
