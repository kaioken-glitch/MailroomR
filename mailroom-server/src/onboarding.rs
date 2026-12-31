//! Company workspaces: the owner's access, invitations, and accepting the policy to join.
//! Only workspaces with a `name` in the config take part; all others behave as before.
use super::{broken, config::Workspace, identify, workspace, Me, Reply, Shared};
use crate::{config::Config, db::Connection, params};
use axum::{extract::State, http::{HeaderMap, StatusCode}, Json};
use serde::{Deserialize, Serialize};

const CLAUSE: &str = "Mail and files in this workspace belong to the company. Keep them inside Mailroom and don't share them outside without permission.";

/// Creates each named company, its first policy, and its owners as active members.
pub fn setup(db: &Connection, config: &Config) -> Result<(), postgres::Error> {
    for w in config.workspaces.iter().filter(|w| !w.personal) {
        let Some(name) = &w.name else { continue };
        db.execute("INSERT INTO companies VALUES ($1,$2) ON CONFLICT(slug) DO UPDATE SET name=excluded.name", params![w.slug, name])?;
        let sign_in = if w.gmail() { "gmail" } else { "company_email" };
        db.execute("INSERT INTO policies VALUES ($1,1,'allowed',$2,'admins','both',$3) ON CONFLICT DO NOTHING", params![w.slug, sign_in, CLAUSE])?;
        for owner in &w.owners {
            db.execute("INSERT INTO memberships(company,email,role,status,policy_version,accepted_at)
                        VALUES ($1,$2,'owner','active',1,now()) ON CONFLICT DO NOTHING", params![w.slug, owner])?;
        }
    }
    Ok(())
}

pub fn company(db: &Connection, w: &Workspace) -> Reply<Option<String>> {
    if w.personal || w.name.is_none() {
        return Ok(None);
    }
    db.find("SELECT name FROM companies WHERE slug=$1", params![w.slug], |r| r.get(0)).map_err(broken)
}

/// True while someone has been invited and has not yet accepted.
pub fn pending(db: &Connection, w: &Workspace, email: &str) -> Reply<bool> {
    if company(db, w)?.is_none() {
        return Ok(false);
    }
    let n = db.one("SELECT COUNT(*) FROM memberships WHERE company=$1 AND email=$2 AND status='invited'", params![w.slug, email])
        .map_err(broken)?;
    Ok(n > 0)
}

/// A Google sign-in workspace knows people by their Google address, so a Mailroom
/// address typed into an invitation is turned into the account that owns it.
pub fn sign_in_address(db: &Connection, config: &crate::config::Config, w: &Workspace, address: String) -> Reply<String> {
    let Some((handle, domain)) = address.split_once('@') else { return Ok(address) };
    // The same goes for an address this company handed out.
    let Some(home) = config.workspaces.iter().find(|p| w.gmail() && p.assigns_addresses() && (p.personal || p.slug == w.slug) && p.domain == domain)
    else { return Ok(address) };
    db.find("SELECT email FROM mailboxes WHERE workspace=$1 AND handle=$2", params![home.slug, handle], |r| r.get(0))
        .map_err(broken)?
        .ok_or((StatusCode::NOT_FOUND, "No one has that Mailroom address. Use their Gmail address."))
}

/// Names of the workspaces waiting for this person to join.
pub fn waiting(db: &Connection, config: &crate::config::Config, email: &str) -> Reply<Vec<String>> {
    let mut names = Vec::new();
    for w in config.workspaces.iter().filter(|w| !w.personal) {
        if pending(db, w, email)? {
            names.extend(company(db, w)?);
        }
    }
    Ok(names)
}

/// Asked often by the app, so it opens no sessions.
pub async fn get_waiting(State(app): Shared, h: HeaderMap) -> Reply<Json<Vec<String>>> {
    let w = workspace(&app.config, &h)?;
    if !w.personal {
        return Ok(Json(Vec::new()));
    }
    let db = app.db.lock().unwrap();
    let me = crate::session(&db, w, &h)?;
    waiting(&db, &app.config, &me.email).map(Json)
}

/// Records the invitation. Returns false if they already joined, so no email is due.
pub fn add(db: &Connection, w: &Workspace, actor: &str, email: &str, role: &str) -> Reply<bool> {
    let role = role.to_lowercase();
    db.execute("INSERT INTO memberships(company,email,role) VALUES ($1,$2,$3)
                ON CONFLICT(company,email) DO UPDATE SET role=excluded.role,
                status=CASE WHEN memberships.status='active' THEN 'active' ELSE 'invited' END
                WHERE memberships.role <> 'owner'", params![w.slug, email, role]).map_err(broken)?;
    db.execute("INSERT INTO audit(company,actor,action,subject) VALUES ($1,$2,'invited',$3)", params![w.slug, actor, email]).map_err(broken)?;
    pending(db, w, email)
}

/// Withdraws an open invitation, or ends the membership of someone who had joined.
pub fn remove(db: &Connection, w: &Workspace, email: &str) -> Reply<()> {
    db.execute("DELETE FROM memberships WHERE company=$1 AND email=$2 AND status='invited'", params![w.slug, email]).map_err(broken)?;
    db.execute("UPDATE memberships SET status='ended', ended_at=now() WHERE company=$1 AND email=$2 AND status='active' AND role<>'owner'",
               params![w.slug, email]).map_err(broken)?;
    Ok(())
}

#[derive(Serialize)]
pub struct Invitation {
    pub company: String,
    pub email: String,
    pub role: String,
    pub invited_by: String,
    pub version: i64,
    pub rules: Vec<String>,
    pub clause: String,
}

pub fn details(db: &Connection, w: &Workspace, email: &str) -> Reply<Invitation> {
    let none = (StatusCode::NOT_FOUND, "No open invitation");
    let name = company(db, w)?.ok_or(none)?;
    let role: String = db.find("SELECT role FROM memberships WHERE company=$1 AND email=$2 AND status='invited'", params![w.slug, email], |r| r.get(0))
        .map_err(broken)?.ok_or(none)?;
    let invited_by = db.find("SELECT actor FROM audit WHERE company=$1 AND subject=$2 AND action='invited' ORDER BY at DESC LIMIT 1",
                             params![w.slug, email], |r| r.get::<String>(0)).map_err(broken)?.unwrap_or_default();
    let (version, rosters, sign_in, managers, dismissers, clause) = db
        .find("SELECT version::bigint, rosters, sign_in, project_managers, dismissers, clause FROM policies WHERE company=$1 ORDER BY version DESC LIMIT 1",
              params![w.slug], |r| Ok((r.get::<i64>(0)?, r.get::<String>(1)?, r.get::<String>(2)?, r.get::<String>(3)?, r.get::<String>(4)?, r.get::<String>(5)?)))
        .map_err(broken)?.ok_or(none)?;
    let rules = vec![
        match sign_in.as_str() {
            "company_email" => "Sign in with a work address. Gmail addresses can't join.",
            _ => "Sign in with your Google account.",
        },
        match rosters.as_str() {
            "exclusive" => "You can't belong to another company while you are on this one.",
            "approval" => "Belonging to another company as well needs approval.",
            _ => "You may also belong to other companies.",
        },
        match managers.as_str() {
            "heads" => "Department heads run projects.",
            _ => "Admins run projects.",
        },
        match dismissers.as_str() {
            "owner" => "The owner can end your access.",
            "hr" => "HR can end your access.",
            _ => "The owner or HR can end your access.",
        },
    ].into_iter().map(str::to_string).collect();
    let role = if role == "admin" { "Admin" } else { "Member" }.to_string();
    Ok(Invitation { company: name, email: email.into(), role, invited_by, version, rules, clause })
}

pub fn accept(db: &Connection, w: &Workspace, email: &str, version: i64) -> Reply<()> {
    db.execute("SELECT accept_invite($1,$2,$3::bigint::int)", params![w.slug, email, version]).map(|_| ()).map_err(|e| {
        let why = e.as_db_error().map_or("", |d| d.message());
        match why {
            "not_invited" => (StatusCode::CONFLICT, "This invitation is no longer open"),
            "policy_changed" => (StatusCode::CONFLICT, "The policy changed. Read it again before accepting."),
            "company_email_required" => (StatusCode::CONFLICT, "This company needs a work address"),
            "roster_blocked" => (StatusCode::CONFLICT, "You belong to another company, and only one is allowed"),
            "roster_needs_approval" => (StatusCode::CONFLICT, "Joining needs approval because you belong to another company"),
            _ => broken(e),
        }
    })
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

const DOWNLOAD: &str = "https://github.com/kaioken-glitch/MailroomR/releases";

/// Subject, plain text and HTML of the invitation email.
pub fn email(company: &str, by: &str, to: &str, role: &str, server: &str) -> (String, String, String) {
    let subject = format!("{by} invited you to {company} on Mailroom");
    // Joining happens inside the app, so the only link is the download.
    let _ = server;
    let text = format!("{by} invited you to join {company} on Mailroom as {role}.\n\n\
        1. Install Mailroom: {DOWNLOAD}\n2. Choose Continue with Google and use {to}.\n\
        3. Press Join on the invitation at the top of the app, then accept the policy.\n\n\
        If you weren't expecting this, ignore this email.");
    let [company, by, to, role] = [company, by, to, role].map(escape);
    let step = |n: u8, words: String| format!(
        r#"<tr><td width="34" style="padding:7px 0;vertical-align:top"><div style="width:22px;height:22px;line-height:22px;border-radius:11px;background:#17302e;color:#2dd4bf;text-align:center;font-size:12px;font-weight:600">{n}</div></td><td style="padding:9px 0;color:#eaefee;font-size:14px">{words}</td></tr>"#);
    let steps = [step(1, "Install Mailroom".into()), step(2, format!("Choose Continue with Google and use <b>{to}</b>")), step(3, "Press <b>Join</b> at the top of the app and accept the policy".into())].concat();
    let html = format!(r##"<!doctype html><html><head><meta charset="utf-8"><meta name="color-scheme" content="dark"></head>
<body style="margin:0;background:#0e0e0e;font-family:Inter,Segoe UI,Arial,sans-serif">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" bgcolor="#0e0e0e"><tr><td align="center" style="padding:32px 16px">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" style="max-width:520px;background:#171717;border:1px solid #292929;border-radius:16px">
<tr><td style="padding:28px 32px 0;color:#98a3a1;font-size:13px">{company} on Mailroom</td></tr>
<tr><td style="padding:10px 32px 0;color:#eaefee;font-size:22px;line-height:30px;font-weight:600">{by} invited you to join {company}</td></tr>
<tr><td style="padding:14px 32px 0"><span style="display:inline-block;padding:5px 14px;border-radius:999px;background:#0d9488;color:#ffffff;font-size:13px;font-weight:600">{role}</span></td></tr>
<tr><td style="padding:20px 32px 8px"><table role="presentation" cellpadding="0" cellspacing="0">{steps}</table></td></tr>
<tr><td style="padding:8px 32px 28px"><a href="{DOWNLOAD}" style="display:inline-block;padding:11px 22px;border-radius:999px;background:#0d9488;color:#ffffff;font-size:14px;font-weight:600;text-decoration:none">Get Mailroom</a></td></tr>
<tr><td style="padding:16px 32px 24px;border-top:1px solid #292929;color:#98a3a1;font-size:12px">If you weren't expecting this, ignore this email.</td></tr>
</table></td></tr></table></body></html>"##);
    (subject, text, html)
}

pub async fn get_invitation(State(app): Shared, h: HeaderMap) -> Reply<Json<Invitation>> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me: Me = identify(&db, w, &h)?;
    Ok(Json(details(&db, w, &me.email)?))
}

#[derive(Deserialize)]
pub struct Accept { version: i64 }

pub async fn post_accept(State(app): Shared, h: HeaderMap, Json(a): Json<Accept>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = identify(&db, w, &h)?;
    accept(&db, w, &me.email, a.version)?;
    Ok("joined".into())
}
