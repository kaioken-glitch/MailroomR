//! Postmark inbound webhook: turns a received email into an inbox row.
use super::{config::{domain_of, normalize, Workspace}, hash, App, Shared};
use axum::{body::to_bytes, extract::{Request, State}, http::StatusCode};
use base64::{engine::general_purpose::STANDARD, Engine};
use crate::{db::Connection, params};
use serde::Deserialize;

/// Postmark sends attachments inside the JSON, so messages can be large.
const MAX_REQUEST: usize = 30 * 1024 * 1024;
const MAX_BODY: usize = 100_000;

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "PascalCase")]
pub struct Mail {
    #[serde(rename = "MessageID")]
    pub message_id: String,
    pub from_full: Address,
    pub to_full: Vec<Address>,
    pub original_recipient: String,
    pub subject: String,
    pub text_body: String,
    pub html_body: String,
    pub headers: Vec<Header>,
    /// Set by our own code from the provider's checks, never read from the request.
    #[serde(skip)]
    pub passed: bool,
}
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "PascalCase")]
pub struct Address { pub email: String, pub name: String }
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "PascalCase")]
pub struct Header { pub name: String, pub value: String }

/// "user:password" for HTTP Basic auth, from the environment.
pub fn credentials() -> Result<Option<String>, String> {
    let var = |name| std::env::var(name).unwrap_or_default().trim().to_string();
    let (user, pass) = (var("INBOUND_WEBHOOK_USER"), var("INBOUND_WEBHOOK_PASS"));
    if user.is_empty() && pass.is_empty() {
        return Ok(None);
    }
    if user.is_empty() || user.contains(':') || pass.len() < 24 {
        return Err("INBOUND_WEBHOOK_USER is required and INBOUND_WEBHOOK_PASS needs 24+ characters".into());
    }
    Ok(Some(format!("{user}:{pass}")))
}

pub async fn receive(State(app): Shared, request: Request) -> (StatusCode, &'static str) {
    let Some(expected) = app.inbound.as_deref() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "Inbound mail is not set up");
    };
    // Check the password before reading a possibly large body.
    let given = request.headers().get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Basic "))
        .and_then(|v| STANDARD.decode(v).ok())
        .and_then(|v| String::from_utf8(v).ok())
        .unwrap_or_default();
    if hash(&given) != hash(expected) {
        return (StatusCode::UNAUTHORIZED, "Unauthorized");
    }
    let Ok(bytes) = to_bytes(request.into_body(), MAX_REQUEST).await else {
        return (StatusCode::PAYLOAD_TOO_LARGE, "Message too large");
    };
    let Ok(mail) = serde_json::from_slice::<Mail>(&bytes) else {
        return (StatusCode::BAD_REQUEST, "Not a Postmark inbound message");
    };
    store_for(&app, &mail)
}

pub fn store_for(app: &App, mail: &Mail) -> (StatusCode, &'static str) {
    let db = app.db.lock().unwrap();
    for w in &app.config.workspaces {
        match store(&db, w, app.config.mail_from.as_deref(), mail) {
            Ok(true) => return (StatusCode::OK, "stored"),
            Ok(false) => {}
            // A 500 makes Postmark try again later.
            Err(e) => {
                eprintln!("[{}] could not store inbound mail: {e}", w.slug);
                return (StatusCode::INTERNAL_SERVER_ERROR, "Server error");
            }
        }
    }
    // 200 so that Postmark doesn't keep retrying mail we will never want.
    (StatusCode::OK, "ignored")
}

/// Returns false when the mail is not for this workspace or must not be kept.
pub fn store(db: &Connection, w: &Workspace, mail_from: Option<&str>, mail: &Mail) -> crate::db::Result<bool> {
    let delivered_to = match mail.original_recipient.is_empty() {
        false => Some(mail.original_recipient.as_str()),
        true => mail.to_full.iter().map(|a| a.email.as_str()).find(|e| domain_of(e).eq_ignore_ascii_case(&w.domain)),
    };
    let Some(recipient) = delivered_to.and_then(normalize).filter(|r| domain_of(r) == w.domain) else {
        return Ok(false);
    };
    // user+tag@domain is user@domain.
    let user = recipient.split(['+', '@']).next().unwrap_or_default();
    let recipient = format!("{user}@{}", w.domain);
    // Don't hold mail for an address nobody has yet: whoever claimed it later would see it.
    if w.assigns_addresses() && !super::personal::exists(db, w, &recipient)? {
        return Ok(false);
    }
    let Some(sender) = normalize(&mail.from_full.email) else { return Ok(false) };
    // Never put our own sign-in codes in an inbox.
    if mail.message_id.is_empty() || mail_from.is_some_and(|f| f.eq_ignore_ascii_case(&sender)) {
        return Ok(false);
    }
    let name = one_line(&mail.from_full.name, 100);
    let name = if name.is_empty() { sender.clone() } else { name };
    let subject = one_line(&mail.subject, 300);
    let subject = if subject.is_empty() { "(no subject)".to_string() } else { subject };
    let body = if mail.text_body.trim().is_empty() { html_to_text(&mail.html_body) } else { mail.text_body.clone() };
    let body: String = body.trim().chars().take(MAX_BODY).collect();
    let body = keep_links(body, &mail.html_body);
    db.execute(
        "INSERT INTO threads(workspace, sender, company, subject, body, sent_at, verified, recipient, message_id)
         VALUES ($1,$2,$3,$4,$5,to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI \"UTC\"'),$6,$7,$8) ON CONFLICT DO NOTHING",
        params![w.slug, name, sender, subject, body, mail.passed || verified(&mail.headers, &sender), recipient, mail.message_id],
    )?;
    Ok(true)
}

fn one_line(s: &str, max: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

/// Only trusts headers Postmark added, which sit above the message's own "Received" trail.
fn trusted<'a>(headers: &'a [Header], wanted: &str) -> Option<&'a str> {
    for h in headers {
        let own_hop = h.value.trim_start().strip_prefix("by ")
            .and_then(|v| v.split_whitespace().next())
            .is_some_and(|host| host.ends_with(".postmarkapp.com"));
        if h.name.eq_ignore_ascii_case("received") && !own_hop {
            return None;
        }
        if h.name.eq_ignore_ascii_case(wanted) {
            return Some(&h.value);
        }
    }
    None
}

/// A valid DKIM signature from the author's domain, or an SPF pass for that same domain.
pub fn verified(headers: &[Header], sender: &str) -> bool {
    let dkim = trusted(headers, "x-spam-tests")
        .is_some_and(|t| t.split([' ', ',', '\t', '\r', '\n']).any(|t| t == "DKIM_VALID_AU"));
    let spf = trusted(headers, "received-spf").map(|s| s.trim().to_lowercase()).is_some_and(|s| {
        let from = domain_of(sender);
        s.starts_with("pass") && s.split_once("envelope-from=").is_some_and(|(_, rest)| {
            let address = rest.trim_start_matches(['"', '<']).split([' ', ';', '>', '"']).next().unwrap_or_default();
            let d = domain_of(address);
            d == from || d.ends_with(&format!(".{from}"))
        })
    });
    dkim || spf
}

/// Adds "Label <url>" lines for HTML links the text doesn't already contain.
/// The URL is stored whole and is never requested by the server.
fn keep_links(mut body: String, html: &str) -> String {
    let anchors = scraper::Selector::parse("a[href]").expect("valid selector");
    let doc = scraper::Html::parse_document(html);
    for a in doc.select(&anchors).take(30) {
        let href = a.value().attr("href").unwrap_or_default().trim();
        let web = href.starts_with("https://") || href.starts_with("http://");
        if !web || href.contains(['<', '>', ' ', '\n']) || body.contains(href) {
            continue;
        }
        let label = a.text().collect::<String>().replace(['<', '>'], "");
        body.push_str(&format!("\n{} <{href}>", one_line(&label, 100)));
    }
    body
}

/// Rough plain text for HTML-only mail. The app shows text only, so nothing here can execute.
fn html_to_text(html: &str) -> String {
    let (mut out, mut skip) = (String::new(), false);
    for (i, piece) in html.split('<').enumerate() {
        if i == 0 {
            out.push_str(piece);
            continue;
        }
        let Some((tag, text)) = piece.split_once('>') else { continue };
        let tag = tag.to_ascii_lowercase();
        let name = tag.trim_start_matches('/').split([' ', '/', '\n', '\r', '\t']).next().unwrap_or_default();
        if name == "style" || name == "script" {
            skip = !tag.starts_with('/');
        }
        if ["br", "p", "div", "tr", "li"].contains(&name) {
            out.push('\n');
        }
        if !skip {
            out.push_str(text);
        }
    }
    let out = out.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&");
    out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}
