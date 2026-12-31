//! Resend inbound mail. The webhook only announces a message, so the server checks
//! Resend's signature and then fetches the message itself.
use super::{config::domain_of, inbound, now, App, Shared};
use axum::{body::Bytes, extract::State, http::{HeaderMap, StatusCode}};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub struct Resend { secret: Vec<u8>, key: String }

impl Resend {
    /// On when RESEND_WEBHOOK_SECRET is set. Reading received mail needs a full access API key.
    pub fn from_env() -> Result<Option<Self>, String> {
        let var = |name| std::env::var(name).unwrap_or_default().trim().to_string();
        let secret = var("RESEND_WEBHOOK_SECRET");
        if secret.is_empty() {
            return Ok(None);
        }
        let secret = STANDARD.decode(secret.trim_start_matches("whsec_")).map_err(|_| "RESEND_WEBHOOK_SECRET is not valid")?;
        let key = Some(var("RESEND_API_KEY")).filter(|k| !k.is_empty()).unwrap_or_else(|| var("MAIL_API_KEY"));
        if key.is_empty() {
            return Err("set RESEND_API_KEY so received mail can be fetched".into());
        }
        Ok(Some(Resend { secret, key }))
    }
}

fn hmac(key: &[u8], message: &[u8]) -> Vec<u8> {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |byte: u8| block.map(|b| b ^ byte);
    let inner = Sha256::new().chain_update(pad(0x36)).chain_update(message).finalize();
    Sha256::new().chain_update(pad(0x5c)).chain_update(inner).finalize().to_vec()
}

/// Resend signs "id.timestamp.body". Old timestamps are refused so a request can't be replayed later.
pub fn signed(secret: &[u8], id: &str, time: &str, body: &[u8], signatures: &str, now: i64) -> bool {
    if !time.parse::<i64>().is_ok_and(|t| now.abs_diff(t) <= 300) {
        return false;
    }
    let mut message = format!("{id}.{time}.").into_bytes();
    message.extend_from_slice(body);
    let expected = Sha256::digest(hmac(secret, &message));
    signatures.split_whitespace()
        .filter_map(|s| s.strip_prefix("v1,"))
        .filter_map(|s| STANDARD.decode(s).ok())
        // Comparing digests keeps timing from revealing the signature.
        .any(|given| Sha256::digest(given) == expected)
}

fn text(v: &Value) -> String { v.as_str().unwrap_or_default().to_string() }

/// `Jane Doe <jane@x.com>` to the name; empty when there is only an address.
fn display_name(from: &str) -> String {
    from.split_once('<').map_or(String::new(), |(name, _)| name.trim().trim_matches('"').to_string())
}

fn addresses<'a>(email: &'a Value, field: &str) -> impl Iterator<Item = &'a str> {
    email[field].as_array().into_iter().flatten().filter_map(Value::as_str)
}

/// Resend's own DMARC pass, for the address shown as the sender. These fields come from
/// Resend's API, not from the message. A missing result is not a pass.
fn passed(email: &Value, sender: &str) -> bool {
    let shown = text(&email["headers"]["from"]);
    let shown = shown.rsplit_once('<').map_or(shown.as_str(), |(_, a)| a.trim_end_matches('>'));
    email["authentication"]["dmarc"] == "pass" && shown.trim().eq_ignore_ascii_case(sender)
}

/// One copy per recipient at one of our domains, in the shape the inbox already stores.
pub fn copies(email: &Value, ours: &[String]) -> Vec<inbound::Mail> {
    let from = text(&email["from"]);
    let address = from.rsplit_once('<').map_or(from.as_str(), |(_, a)| a.trim_end_matches('>')).to_string();
    let header = text(&email["headers"]["from"]);
    let name = display_name(if header.is_empty() { &from } else { &header });
    let id = Some(text(&email["message_id"])).filter(|v| !v.is_empty()).unwrap_or_else(|| text(&email["id"]));
    let mut recipients: Vec<String> = ["received_for", "to", "cc", "bcc"].iter()
        .flat_map(|field| addresses(email, field))
        .map(|a| a.rsplit_once('<').map_or(a, |(_, x)| x.trim_end_matches('>')).to_lowercase())
        .filter(|a| ours.iter().any(|d| d == domain_of(a)))
        .collect();
    recipients.sort();
    recipients.dedup();
    recipients.into_iter().map(|to| inbound::Mail {
        message_id: format!("{id}#{to}"),
        from_full: inbound::Address { email: address.clone(), name: name.clone() },
        original_recipient: to,
        subject: text(&email["subject"]),
        text_body: text(&email["text"]),
        html_body: text(&email["html"]),
        passed: passed(email, &address),
        ..Default::default()
    }).collect()
}

fn fetch(key: &str, id: &str) -> Result<Value, String> {
    ureq::get(&format!("https://api.resend.com/emails/receiving/{id}"))
        .set("Authorization", &format!("Bearer {key}"))
        .timeout(std::time::Duration::from_secs(20))
        .call()
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())
}

fn store(app: &App, email: &Value) -> (StatusCode, &'static str) {
    let ours: Vec<String> = app.config.workspaces.iter().filter(|w| !w.domain.is_empty()).map(|w| w.domain.clone()).collect();
    let mut kept = false;
    // Keeps "Resend sent no result" apart from "the check failed" in the server log.
    let result = |check: &str| email["authentication"][check].as_str().unwrap_or("missing").to_string();
    println!("Received mail checks: spf={} dkim={} dmarc={}", result("spf"), result("dkim"), result("dmarc"));
    for mail in copies(email, &ours) {
        let (status, result) = inbound::store_for(app, &mail);
        if status != StatusCode::OK {
            return (status, result);
        }
        kept |= result == "stored";
    }
    (StatusCode::OK, if kept { "stored" } else { "ignored" })
}

pub async fn receive(State(app): Shared, headers: HeaderMap, body: Bytes) -> (StatusCode, &'static str) {
    let Some(resend) = app.resend.as_ref() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "Resend inbound mail is not set up");
    };
    let header = |name| headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default();
    if !signed(&resend.secret, header("svix-id"), header("svix-timestamp"), &body, header("svix-signature"), now()) {
        return (StatusCode::UNAUTHORIZED, "Unauthorized");
    }
    let Ok(event) = serde_json::from_slice::<Value>(&body) else {
        return (StatusCode::BAD_REQUEST, "Not a Resend event");
    };
    if event["type"] != "email.received" {
        return (StatusCode::OK, "ignored");
    }
    let id = text(&event["data"]["email_id"]);
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return (StatusCode::BAD_REQUEST, "Not a Resend event");
    }
    let key = resend.key.clone();
    let app = Arc::clone(&app);
    // A 5xx makes Resend try again later.
    match tokio::task::spawn_blocking(move || fetch(&key, &id).map(|email| store(&app, &email))).await {
        Ok(Ok(done)) => done,
        other => {
            eprintln!("could not fetch received mail: {:?}", other.map(|r| r.err()));
            (StatusCode::BAD_GATEWAY, "Could not fetch the message")
        }
    }
}
