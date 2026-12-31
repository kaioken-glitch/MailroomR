//! Mailbox addresses and sending. In a `personal` workspace every account gets its own private address.
use super::{
    broken, config::{domain_of, normalize, Workspace}, now, recent, record, session, workspace, Fail, Me, Reply, Shared, ThreadSummary,
};
use axum::{extract::State, http::{HeaderMap, StatusCode}, Json};
use crate::{db::Connection, params};
use serde::Deserialize;

const SENDS_PER_DAY: i64 = 30;
const WORKSPACE_SENDS_PER_DAY: i64 = 90;
/// Addresses a new account can never claim.
const RESERVED: &[&str] = &["abuse", "admin", "billing", "contact", "hello", "help", "info", "mail", "no-reply", "noreply",
    "postmaster", "root", "sales", "security", "signin", "support", "webmaster"];

fn local(address: &str) -> &str {
    address.split('@').next().unwrap_or_default()
}

/// The account's address on the workspace domain, created the first time it is needed.
pub fn mailbox(db: &Connection, w: &Workspace, email: &str) -> Reply<String> {
    let found: Option<String> = db
        .find("SELECT handle FROM mailboxes WHERE workspace=$1 AND email=$2", params![w.slug.as_str(), email], |r| r.get(0))
        .map_err(broken)?;
    if let Some(handle) = found {
        return Ok(format!("{handle}@{}", w.domain));
    }
    // Company-domain accounts (owners only, in personal mode) keep the address they have.
    let own = domain_of(email) == w.domain;
    let mut base: String = local(email).split('+').next().unwrap_or_default().chars()
        .filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).take(30).collect();
    if base.is_empty() {
        base = "user".into();
    }
    // Only addresses on this domain hold a name: an owner's Gmail must not block their own.
    let reserved = |h: &str| RESERVED.contains(&h)
        || w.owners.iter().chain(&w.shared).any(|a| local(a) == h && domain_of(a) == w.domain);
    for n in 1..1000 {
        let handle = if n == 1 { base.clone() } else { format!("{base}{n}") };
        if !own && reserved(&handle) {
            continue;
        }
        let added = db
            .execute("INSERT INTO mailboxes VALUES ($1,$2,$3) ON CONFLICT DO NOTHING", params![w.slug.as_str(), email, &handle])
            .map_err(broken)?;
        if added == 1 {
            return Ok(format!("{handle}@{}", w.domain));
        }
    }
    Err((StatusCode::CONFLICT, "No free address for this account"))
}

/// The sign-in email behind an address people use here. They differ only for a company
/// that hands out addresses to Google accounts.
pub fn account(db: &Connection, w: &Workspace, address: &str) -> Reply<Option<String>> {
    if !w.company_addresses() {
        return Ok(Some(address.to_string()));
    }
    if domain_of(address) != w.domain {
        return Ok(None);
    }
    db.find("SELECT email FROM mailboxes WHERE workspace=$1 AND handle=$2", params![w.slug.as_str(), local(address)], |r| r.get(0))
        .map_err(broken)
}

/// Whether someone here reads mail sent to this address.
pub fn exists(db: &Connection, w: &Workspace, address: &str) -> crate::db::Result<bool> {
    if w.owners.iter().chain(&w.shared).any(|a| a == address) {
        return Ok(true);
    }
    db.find("SELECT COUNT(*) FROM mailboxes WHERE workspace=$1 AND handle=$2", params![w.slug.as_str(), local(address)], |r| r.get::<i64>(0)).map(Option::unwrap)
    .map(|n| n > 0)
}

#[derive(Deserialize)]
pub struct Outgoing { pub to: String, pub subject: String, pub body: String }

/// Checks a message and, when the recipient is on this server, delivers it.
/// Returns the clean message and whether it still has to go out through the mail provider.
pub fn prepare(db: &Connection, w: &Workspace, me: &Me, mut m: Outgoing) -> Reply<(Outgoing, bool)> {
    if !w.is_company(&me.mailbox) {
        return Err((StatusCode::FORBIDDEN, "Outside members can't send from this workspace"));
    }
    m.to = normalize(&m.to).ok_or((StatusCode::BAD_REQUEST, "Enter the recipient's email address"))?;
    m.subject = m.subject.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect();
    if m.subject.is_empty() {
        m.subject = "(no subject)".into();
    }
    if m.body.trim().is_empty() || m.body.len() > 100_000 {
        return Err((StatusCode::BAD_REQUEST, "Write a message (up to 100,000 characters)"));
    }
    // A Gmail business has no domain of its own: "here" means someone who has joined it.
    let here = match w.domain.is_empty() {
        true => w.gmail(),
        false => domain_of(&m.to) == w.domain,
    };
    if w.gmail() && w.domain.is_empty() {
        let joined = w.owners.contains(&m.to)
            || db.find("SELECT COUNT(*) FROM memberships WHERE company=$1 AND email=$2 AND status='active'", params![w.slug, m.to], |r| r.get::<i64>(0))
                .map_err(broken)?.is_some_and(|n: i64| n > 0);
        if !joined {
            return Err((StatusCode::UNPROCESSABLE_ENTITY, "External sending isn't enabled for this workspace yet. Send to someone who has joined it."));
        }
    } else if here && !(match w.company_addresses() {
        true => w.shared.contains(&m.to) || super::agreements::member(db, w, &m.to)?,
        false => exists(db, w, &m.to).map_err(broken)?,
    }) {
        return Err((StatusCode::NOT_FOUND, "Nobody here has that address"));
    }
    if recent(db, &w.slug, Some(&me.email), "send")? >= SENDS_PER_DAY
        || recent(db, &w.slug, None, "send")? >= WORKSPACE_SENDS_PER_DAY
    {
        return Err((StatusCode::TOO_MANY_REQUESTS, "Daily sending limit reached"));
    }
    record(db, &w.slug, &me.email, "send")?;
    if here {
        db.execute(
            "INSERT INTO threads(workspace, sender, company, subject, body, sent_at, verified, recipient)
             VALUES ($1,$2,$3,$4,$5,to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI \"UTC\"'),1,$6)",
            params![w.slug, me.mailbox, me.mailbox, m.subject, m.body, m.to],
        )
        .map_err(broken)?;
    }
    Ok((m, !here))
}

fn keep(db: &Connection, w: &Workspace, me: &Me, m: &Outgoing) -> Reply<()> {
    db.execute(
        "INSERT INTO sent(workspace, owner, recipient, subject, body, at) VALUES ($1,$2,$3,$4,$5,$6)",
        params![w.slug, me.mailbox, m.to, m.subject, m.body, now()],
    )
    .map_err(broken)?;
    Ok(())
}

pub async fn send(State(app): Shared, h: HeaderMap, Json(out): Json<Outgoing>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let (me, m, outside) = {
        let db = app.db.lock().unwrap();
        let me = session(&db, w, &h)?;
        let (m, outside) = prepare(&db, w, &me, out)?;
        (me, m, outside)
    };
    if outside {
        let failed: Fail = (StatusCode::BAD_GATEWAY, "The mail provider didn't accept the message");
        let (mailer, from, to, subject, body) = (app.clone(), me.mailbox.clone(), m.to.clone(), m.subject.clone(), m.body.clone());
        let company = w.company_addresses();
        tokio::task::spawn_blocking(move || mailer.personal_mailer.as_ref().filter(|_| !company).unwrap_or(&mailer.mailer).send(Some(&from), &to, &subject, &body))
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r)
            .map_err(|e| {
                eprintln!("[{}] could not send from {}: {e}", w.slug, me.mailbox);
                failed
            })?;
    }
    keep(&app.db.lock().unwrap(), w, &me, &m)?;
    Ok("sent".into())
}

pub async fn sent(State(app): Shared, h: HeaderMap) -> Reply<Json<Vec<ThreadSummary>>> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    let rows = db
        .query(
            "SELECT id, recipient, subject, body, to_char(to_timestamp(at) AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI \"UTC\"'), contract_id
             FROM sent WHERE workspace=$1 AND owner=$2 ORDER BY id DESC LIMIT 200",
            params![w.slug, me.mailbox],
            |r| {
                let to: String = r.get(1)?;
                Ok(ThreadSummary { contract: r.get(5)?, id: r.get(0)?, from: to.clone(), company: to, subject: r.get(2)?, body: r.get(3)?, time: r.get(4)?, unread: false, verified: true })
            },
        )
        .map_err(broken)?;
    Ok(Json(rows))
}
