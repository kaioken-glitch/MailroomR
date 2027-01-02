//! Sign-in server. Speaks plain HTTP and is meant to sit on loopback behind a TLS proxy.
//! Sign-in codes are emailed through Postmark or Resend. MAIL_DRY_RUN=true prints them here instead.
mod agreements;
mod billing;
mod reports;
mod chat;
mod config;
mod contracts;
mod db;
mod google;
mod inbound;
mod mail;
mod onboarding;
mod resend;
mod personal;
mod subscribe;
mod team;
#[cfg(test)]
mod tests;

use axum::{
    extract::State,
    http::{header::HOST, HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use config::{free_mail, normalize, Config, Workspace};
use rand::{distributions::Alphanumeric, rngs::OsRng, Rng};
use crate::db::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

struct App {
    config: Config,
    db: Mutex<Connection>,
    mailer: mail::Mailer,
    /// Sends from private addresses while the main provider is Resend.
    personal_mailer: Option<mail::Mailer>,
    google: Option<google::Google>,
    /// "user:password" the mail webhook must present.
    inbound: Option<String>,
    resend: Option<resend::Resend>,
    paystack: Option<billing::Paystack>,
}
type Shared = State<Arc<App>>;
type Fail = (StatusCode, &'static str);
type Reply<T> = Result<T, Fail>;

#[derive(Deserialize)]
struct Ask { email: String }
#[derive(Deserialize)]
struct Check { email: String, code: String }
#[derive(Deserialize)]
struct GoogleCode { code: String, verifier: String, redirect_uri: String }
#[derive(Deserialize)]
struct NewInvite { email: String, role: String }
#[derive(Serialize)]
struct Health { ok: bool, service: &'static str }
#[derive(Clone, Serialize)]
struct Me { workspace: String, email: String, role: &'static str, external: bool, mailbox: String, personal: bool, pending: bool, mail: bool, name: String }
#[derive(Serialize)]
struct Invite { email: String, role: String, external: bool, status: String }
#[derive(Serialize)]
struct ThreadSummary {
    contract: Option<String>,
    id: i64,
    from: String,
    company: String,
    subject: String,
    body: String,
    time: String,
    unread: bool,
    verified: bool,
}

const NOT_INVITED: Fail = (StatusCode::FORBIDDEN, "This address has no access to this workspace");

/// Limits over any 24 hours. Guessing is capped at FAILS_PER_DAY tries per address.
const CODES_PER_DAY: i64 = 10;
const FAILS_PER_DAY: i64 = 15;
/// Stops made-up company addresses from running up the mail bill.
const WORKSPACE_CODES_PER_DAY: i64 = 90;
const INVITES_PER_DAY: i64 = 50;
const TOO_MANY: Fail = (StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Try again tomorrow.");

/// Events of one kind in the last 24 hours, for one address or (email = None) a whole workspace.
fn recent(db: &Connection, slug: &str, email: Option<&str>, kind: &str) -> Reply<i64> {
    db.find("SELECT COUNT(*) FROM events WHERE workspace=$1 AND ($2::text IS NULL OR email=$2) AND kind=$3 AND at>$4", params![slug, email, kind, now() - 86_400], |r| r.get(0),).map(Option::unwrap)
    .map_err(broken)
}

fn record(db: &Connection, slug: &str, email: &str, kind: &str) -> Reply<()> {
    db.execute("DELETE FROM events WHERE at<=$1", params![now() - 86_400]).map_err(broken)?;
    db.execute("INSERT INTO events VALUES ($1,$2,$3,$4)", params![slug, email, kind, now()]).map_err(broken)?;
    Ok(())
}

/// Checks the limits and stores a new code. Returns the code to deliver.
fn issue(db: &Connection, w: &Workspace, email: &str) -> Reply<String> {
    role(db, w, email)?.ok_or(NOT_INVITED)?;
    let last: Option<i64> = db
        .find("SELECT sent FROM codes WHERE workspace=$1 AND email=$2", params![w.slug.as_str(), email], |r| r.get(0))
        .map_err(broken)?;
    if last.is_some_and(|t| now() - t < 60) {
        return Err((StatusCode::TOO_MANY_REQUESTS, "Wait a minute before asking again"));
    }
    if recent(db, &w.slug, Some(email), "code")? >= CODES_PER_DAY
        || recent(db, &w.slug, Some(email), "fail")? >= FAILS_PER_DAY
        || recent(db, &w.slug, None, "code")? >= WORKSPACE_CODES_PER_DAY
    {
        return Err(TOO_MANY);
    }
    let code = format!("{:06}", OsRng.gen_range(0..1_000_000));
    db.execute(
        "INSERT INTO codes VALUES ($1,$2,$3,$4,0,$5) ON CONFLICT(workspace,email) DO UPDATE SET hash=excluded.hash, expires=excluded.expires, tries=0, sent=excluded.sent",
        params![w.slug, email, hash(&code), now() + 600, now()],
    )
    .map_err(broken)?;
    record(db, &w.slug, email, "code")?;
    Ok(code)
}

/// Undoes `issue` when the email could not be sent: the code dies and the daily
/// allowance is given back. The row stays so the one-minute wait still applies.
fn cancel(db: &Connection, slug: &str, email: &str) -> Reply<()> {
    db.execute("UPDATE codes SET hash='', expires=0 WHERE workspace=$1 AND email=$2", params![slug, email])
        .map_err(broken)?;
    db.execute("DELETE FROM events WHERE ctid=(SELECT ctid FROM events WHERE workspace=$1 AND email=$2 AND kind='code' ORDER BY at DESC, ctid DESC LIMIT 1)", params![slug, email])
    .map_err(broken)?;
    Ok(())
}

/// Uses up a code. Wrong guesses against a live code count towards the daily limit.
fn redeem(db: &Connection, w: &Workspace, email: &str, code: &str) -> Reply<()> {
    if recent(db, &w.slug, Some(email), "fail")? >= FAILS_PER_DAY {
        return Err(TOO_MANY);
    }
    let live = db
        .execute("UPDATE codes SET tries=tries+1 WHERE workspace=$1 AND email=$2 AND hash<>''", params![w.slug.as_str(), email])
        .map_err(broken)?;
    let ok = db
        .execute(
            "DELETE FROM codes WHERE workspace=$1 AND email=$2 AND hash=$3 AND expires>$4 AND tries<=5",
            params![w.slug, email, hash(code), now()],
        )
        .map_err(broken)?;
    if ok == 1 {
        return Ok(());
    }
    if live == 1 {
        record(db, &w.slug, email, "fail")?;
    }
    Err((StatusCode::UNAUTHORIZED, "Wrong or expired code"))
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
fn hash(s: &str) -> String {
    Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}
fn broken(e: postgres::Error) -> Fail {
    eprintln!("database error: {e:?}");
    (StatusCode::INTERNAL_SERVER_ERROR, "Server error")
}

/// Set only by `route_company`, from the address. Anything a client sends under this name is dropped.
const COMPANY: &str = "x-mailroom-company";

/// Turns `/w/name/path` into `/path` for the company workspace called `name`.
async fn route_company(mut request: axum::extract::Request) -> axum::extract::Request {
    request.headers_mut().remove(COMPANY);
    let Some(rest) = request.uri().path().strip_prefix("/w/") else { return request };
    let Some((name, path)) = rest.split_once('/') else { return request };
    let target = match request.uri().query() {
        Some(query) => format!("/{path}?{query}"),
        None => format!("/{path}"),
    };
    let (Ok(name), Ok(uri)) = (name.parse::<axum::http::HeaderValue>(), target.parse()) else { return request };
    request.headers_mut().insert(COMPANY, name);
    *request.uri_mut() = uri;
    request
}

fn workspace<'a>(config: &'a Config, h: &HeaderMap) -> Reply<&'a Workspace> {
    if let Some(slug) = h.get(COMPANY) {
        return config.workspaces.iter()
            .find(|w| !w.personal && w.name.is_some() && slug.as_bytes() == w.slug.as_bytes())
            .ok_or((StatusCode::NOT_FOUND, "No company workspace by that name"));
    }
    h.get(HOST)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| config.by_host(v))
        .ok_or((StatusCode::NOT_FOUND, "Unknown workspace address"))
}

/// The one access rule, used at sign-in and again on every signed-in request.
fn role(db: &Connection, w: &Workspace, email: &str) -> Reply<Option<&'static str>> {
    let company = w.is_company(email);
    if w.owners.iter().any(|o| o == email) {
        return Ok(Some("Owner"));
    }
    if w.personal {
        // Company-domain addresses are handed out here, so only owners may sign in with one.
        if company {
            return Ok(None);
        }
        let known = w.open_signup || w.external.iter().any(|e| e == email)
            || db.one("SELECT COUNT(*) FROM invites WHERE workspace=$1 AND email=$2", params![&w.slug, email])
                .map_err(broken)? > 0;
        return Ok(known.then_some("Member"));
    }
    if free_mail(email) && !w.allow_free_mail {
        return Ok(None);
    }
    // A company workspace admits only its owners and the people they invite.
    let invite_only = onboarding::company(db, w)?.is_some();
    let invited: Option<String> = db
        .find("SELECT role FROM invites WHERE workspace=$1 AND email=$2", params![&w.slug, email], |r| r.get(0))
        .map_err(broken)?;
    Ok(match invited.as_deref() {
        Some("Admin") if company => Some("Admin"),
        Some(_) => Some("Member"),
        None if invite_only => None,
        None if company || w.external.iter().any(|e| e == email) => Some("Member"),
        None => None,
    })
}

fn open(url: &str) -> Result<Connection, Box<dyn std::error::Error>> {
    Connection::open(url, "mailroom")
}

/// Personal mail is private. Shared addresses are open to everyone on the company domain.
fn visible(w: &Workspace, me: &Me, recipient: &str) -> bool {
    recipient == me.mailbox || (!me.external && w.shared.iter().any(|s| s == recipient))
}

async fn landing() -> axum::response::Html<&'static str> {
    axum::response::Html(include_str!("landing.html"))
}

async fn health() -> Json<Health> {
    Json(Health { ok: true, service: "mailroom-server" })
}

async fn code(State(app): Shared, h: HeaderMap, Json(ask): Json<Ask>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let email = normalize(&ask.email).ok_or((StatusCode::BAD_REQUEST, "Enter a valid email address"))?;
    if free_mail(&email) && !w.allow_free_mail && !w.personal {
        return Err((StatusCode::BAD_REQUEST, "Use your company email"));
    }
    let code = issue(&app.db.lock().unwrap(), w, &email)?;
    let (mailer, slug, to) = (app.clone(), w.slug.clone(), email.clone());
    let sent = tokio::task::spawn_blocking(move || mailer.mailer.send_code(&slug, &to, &code)).await;
    match sent.map_err(|e| e.to_string()).and_then(|r| r) {
        Ok(id) => {
            println!("[{}] sign-in email accepted for {email}, message id {id}", w.slug);
            Ok("sent".into())
        }
        Err(e) => {
            eprintln!("[{}] could not email {email}: {e}", w.slug);
            cancel(&app.db.lock().unwrap(), &w.slug, &email)?;
            Err((StatusCode::BAD_GATEWAY, "Couldn't send the email. Try again shortly."))
        }
    }
}

async fn verify(State(app): Shared, h: HeaderMap, Json(check): Json<Check>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let bad = (StatusCode::UNAUTHORIZED, "Wrong or expired code");
    let email = normalize(&check.email).ok_or(bad)?;
    let db = app.db.lock().unwrap();
    redeem(&db, w, &email, &check.code)?;
    role(&db, w, &email)?.ok_or(NOT_INVITED)?;
    start_session(&db, w, &email)
}

/// How long a sign-in lasts. Signing out or losing access ends it sooner.
const SESSION_SECONDS: i64 = 30 * 86_400;

fn start_session(db: &Connection, w: &Workspace, email: &str) -> Reply<String> {
    db.execute("DELETE FROM sessions WHERE expires<=$1", params![now()]).map_err(broken)?;
    session_until(db, w, email, now() + SESSION_SECONDS)
}

fn session_until(db: &Connection, w: &Workspace, email: &str, expires: i64) -> Reply<String> {
    // The address exists from the first sign-in, so others can write to it straight away.
    if w.personal {
        personal::mailbox(db, w, email)?;
    }
    let token = random_token();
    db.execute(
        "INSERT INTO sessions VALUES ($1,$2,$3,$4)",
        params![hash(&token), w.slug, email, expires],
    )
    .map_err(broken)?;
    Ok(token)
}

fn random_token() -> String {
    OsRng.sample_iter(&Alphanumeric).take(43).map(char::from).collect()
}

const NO_GOOGLE: Fail = (StatusCode::SERVICE_UNAVAILABLE, "Google sign-in is not set up on this server");

/// The public client ID the app needs to open Google's sign-in page.
async fn google_id(State(app): Shared) -> Reply<String> {
    app.google.as_ref().map(|g| g.client_id.clone()).ok_or(NO_GOOGLE)
}

async fn google_sign_in(State(app): Shared, h: HeaderMap, Json(g): Json<GoogleCode>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let google = app.google.clone().ok_or(NO_GOOGLE)?;
    let failed = (StatusCode::UNAUTHORIZED, "Google sign-in failed");
    if !g.redirect_uri.starts_with("http://127.0.0.1:") {
        return Err(failed);
    }
    let email = tokio::task::spawn_blocking(move || google.email(&g.code, &g.verifier, &g.redirect_uri, now()))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r)
        .map_err(|e| {
            eprintln!("[{}] Google sign-in failed: {e}", w.slug);
            failed
        })?;
    let email = normalize(&email).ok_or(failed)?;
    let db = app.db.lock().unwrap();
    role(&db, w, &email)?.ok_or(NOT_INVITED)?;
    start_session(&db, w, &email)
}

fn bearer(h: &HeaderMap) -> String {
    hash(
        h.get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .unwrap_or(""),
    )
}

/// A signed-in person who has finished joining. Everything that shows company data uses this.
fn session(db: &Connection, w: &Workspace, h: &HeaderMap) -> Reply<Me> {
    let me = identify(db, w, h)?;
    if me.pending {
        return Err((StatusCode::FORBIDDEN, "Accept your invitation first"));
    }
    Ok(me)
}

/// Who is signed in, whether or not they have accepted yet.
fn identify(db: &Connection, w: &Workspace, h: &HeaderMap) -> Reply<Me> {
    let out = (StatusCode::UNAUTHORIZED, "Signed out");
    let email: String = db
        .find("SELECT email FROM sessions WHERE hash=$1 AND workspace=$2 AND expires>$3", params![bearer(h), w.slug, now()], |r| r.get(0),)
        .map_err(broken)?
        .ok_or(out)?;
    describe(db, w, email)?.ok_or(out)
}

/// What an address is in one workspace, or None if it has no access there.
fn describe(db: &Connection, w: &Workspace, email: String) -> Reply<Option<Me>> {
    let Some(role) = role(db, w, &email)? else { return Ok(None) };
    let external = !w.is_company(&email);
    let mailbox = if w.personal { personal::mailbox(db, w, &email)? } else { email.clone() };
    let pending = onboarding::pending(db, w, &email)?;
    Ok(Some(Me { workspace: w.slug.clone(), email, role, external, mailbox, personal: w.personal, pending, mail: true, name: w.name.clone().filter(|_| !w.personal).unwrap_or_default() }))
}

#[derive(Serialize)]
struct Opened { name: String, token: String, me: Me }

/// A session for every company this address belongs to or is invited to, chosen from
/// `memberships`. Each one ends when the personal session it came from does.
fn open_companies(db: &Connection, config: &Config, email: &str, expires: i64) -> Reply<Vec<Opened>> {
    let mine: Vec<String> = db
        .query("SELECT company FROM memberships WHERE email=$1 AND status<>'ended' ORDER BY company", params![email], |r| r.get(0))
        .map_err(broken)?;
    let mut opened = Vec::new();
    for slug in mine {
        let Some(w) = config.workspaces.iter().find(|w| !w.personal && w.slug == slug) else { continue };
        let Some(name) = onboarding::company(db, w)? else { continue };
        let Some(me) = describe(db, w, email.to_string())? else { continue };
        let token = session_until(db, w, email, expires)?;
        opened.push(Opened { name, token, me });
    }
    Ok(opened)
}

/// Only a personal sign-in can open companies, so one company's session never leads to another.
async fn workspaces(State(app): Shared, h: HeaderMap) -> Reply<Json<Vec<Opened>>> {
    let w = workspace(&app.config, &h)?;
    if !w.personal {
        return Err((StatusCode::FORBIDDEN, "Sign in to your personal inbox first"));
    }
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    let expires: i64 = db.one("SELECT expires FROM sessions WHERE hash=$1", params![bearer(&h)]).map_err(broken)?;
    open_companies(&db, &app.config, &me.email, expires).map(Json)
}

async fn me(State(app): Shared, h: HeaderMap) -> Reply<Json<Me>> {
    let w = workspace(&app.config, &h)?;
    identify(&app.db.lock().unwrap(), w, &h).map(Json)
}

async fn logout(State(app): Shared, h: HeaderMap) -> Reply<String> {
    app.db.lock().unwrap().execute("DELETE FROM sessions WHERE hash=$1", params![bearer(&h)]).map_err(broken)?;
    Ok("bye".into())
}

async fn threads(State(app): Shared, h: HeaderMap) -> Reply<Json<Vec<ThreadSummary>>> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    let rows = db
        .query(
            "SELECT id, sender, company, subject, body, sent_at, unread, verified, recipient, contract_id
             FROM threads WHERE workspace=$1 ORDER BY id DESC",
            params![w.slug],
            |r| {
                let thread = ThreadSummary {
                    contract: r.get(9)?,
                    id: r.get(0)?, from: r.get(1)?, company: r.get(2)?, subject: r.get(3)?,
                    body: r.get(4)?, time: r.get(5)?, unread: r.get(6)?, verified: r.get(7)?,
                };
                Ok((r.get::<String>(8)?, thread))
            },
        )
        .map_err(broken)?;
    Ok(Json(rows.into_iter().filter(|(to, _)| visible(w, &me, to)).map(|(_, t)| t).collect()))
}

fn manager(db: &Connection, w: &Workspace, h: &HeaderMap) -> Reply<Me> {
    let me = session(db, w, h)?;
    if me.role == "Member" {
        return Err((StatusCode::FORBIDDEN, "Only owners and admins manage invites"));
    }
    Ok(me)
}

fn list(db: &Connection, w: &Workspace) -> Reply<Json<Vec<Invite>>> {
    let rows = db
        .query("SELECT i.email, i.role, COALESCE(m.status, '') FROM invites i
                LEFT JOIN memberships m ON m.company=i.workspace AND m.email=i.email
                WHERE i.workspace=$1 ORDER BY i.email", params![w.slug], |r| {
            let email: String = r.get(0)?;
            let external = !w.is_company(&email);
            Ok(Invite { email, role: r.get(1)?, external, status: r.get(2)? })
        })
        .map_err(broken)?;
    Ok(Json(rows))
}

fn invited_role(db: &Connection, w: &Workspace, email: &str) -> Reply<Option<String>> {
    db.find("SELECT role FROM invites WHERE workspace=$1 AND email=$2", params![&w.slug, email], |r| r.get(0))
        .map_err(broken)
}

async fn invites(State(app): Shared, h: HeaderMap) -> Reply<Json<Vec<Invite>>> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    manager(&db, w, &h)?;
    list(&db, w)
}

async fn invite(State(app): Shared, h: HeaderMap, Json(new): Json<NewInvite>) -> Reply<Json<Vec<Invite>>> {
    let w = workspace(&app.config, &h)?;
    // The database lock is released before the email goes out.
    let mut email = normalize(&new.email).ok_or((StatusCode::BAD_REQUEST, "Enter a valid email address"))?;
    let (rows, mail) = {
    let db = app.db.lock().unwrap();
    let me = manager(&db, w, &h)?;
    email = onboarding::sign_in_address(&db, &app.config, w, email)?;
    if free_mail(&email) && !w.allow_free_mail {
        return Err((StatusCode::BAD_REQUEST, "Free mail addresses are blocked for this workspace"));
    }
    if !["Admin", "Member"].contains(&new.role.as_str()) {
        return Err((StatusCode::BAD_REQUEST, "Role must be Admin or Member"));
    }
    if new.role == "Admin" && !w.is_company(&email) {
        return Err((StatusCode::BAD_REQUEST, "Outside addresses can only be Members"));
    }
    if me.role != "Owner" && (new.role == "Admin" || invited_role(&db, w, &email)?.as_deref() == Some("Admin")) {
        return Err((StatusCode::FORBIDDEN, "Only an owner can manage admins"));
    }
    db.execute("INSERT INTO invites VALUES ($1,$2,$3) ON CONFLICT(workspace,email) DO UPDATE SET role=excluded.role", params![&w.slug, &email, &new.role]).map_err(broken)?;
    let mut mail = None;
    if let Some(company) = onboarding::company(&db, w)? {
        if onboarding::add(&db, w, &me.email, &email, &new.role)? {
            if recent(&db, &w.slug, None, "invite")? >= INVITES_PER_DAY {
                return Err((StatusCode::TOO_MANY_REQUESTS, "Invited, but today's email limit is used up"));
            }
            record(&db, &w.slug, &email, "invite")?;
            let server = app.config.address(w);
            mail = Some(onboarding::email(&company, &me.email, &email, &new.role, &server));
        }
    }
    (list(&db, w)?, mail)
    };
    if let Some((subject, text, html)) = mail {
        let (mailer, to) = (app.clone(), email.clone());
        tokio::task::spawn_blocking(move || mailer.mailer.send_invite(&to, &subject, &text, &html))
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r)
            .map_err(|e| {
                eprintln!("[{}] could not email the invitation to {email}: {e}", w.slug);
                (StatusCode::BAD_GATEWAY, "Invited, but the email didn't send. Add the invite again to retry.")
            })?;
    }
    Ok(rows)
}

async fn revoke(State(app): Shared, h: HeaderMap, Json(ask): Json<Ask>) -> Reply<Json<Vec<Invite>>> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = manager(&db, w, &h)?;
    let email = ask.email.trim().to_lowercase();
    if me.role != "Owner" && invited_role(&db, w, &email)?.as_deref() == Some("Admin") {
        return Err((StatusCode::FORBIDDEN, "Only an owner can manage admins"));
    }
    for sql in [
        "DELETE FROM invites WHERE workspace=$1 AND email=$2",
        "DELETE FROM codes WHERE workspace=$1 AND email=$2",
        "DELETE FROM sessions WHERE workspace=$1 AND email=$2",
    ] {
        db.execute(sql, params![&w.slug, &email]).map_err(broken)?;
    }
    if onboarding::company(&db, w)?.is_some() {
        onboarding::remove(&db, w, &email)?;
    }
    list(&db, w)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::var("MAILROOM_CONFIG").unwrap_or_else(|_| "mailroom-server.toml".into());
    let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let config = Config::parse(&text)?;
    let addr: std::net::SocketAddr = config.bind.parse().map_err(|_| "bind must look like 127.0.0.1:8787")?;
    if !addr.ip().is_loopback() && !config.allow_plain_http {
        return Err("refusing to serve plain HTTP off this machine: bind to 127.0.0.1 behind a TLS proxy".into());
    }
    let mailer = mail::Mailer::from_env(config.mail_from.clone())?;
    // Printed codes in a hosted log would let anyone with log access sign in.
    if matches!(mailer, mail::Mailer::DryRun) && !addr.ip().is_loopback() {
        return Err("MAIL_DRY_RUN=true is only allowed when bound to 127.0.0.1".into());
    }
    println!("Sign-in codes: {}", mailer.describe());
    let google = google::Google::from_env();
    let personal_mailer = mail::Mailer::personal_from_env(config.mail_from.clone())?;
    println!("Google sign-in: {}", if google.is_some() { "on" } else { "off" });
    let inbound = inbound::credentials()?;
    let resend = resend::Resend::from_env()?;
    println!("Inbound mail (Postmark): {}", if inbound.is_some() { "on" } else { "off" });
    println!("Inbound mail (Resend): {}", if resend.is_some() { "on" } else { "off" });
    let paystack = billing::Paystack::from_env()?;
    println!("Billing (Paystack): {}", if paystack.is_some() { "on" } else { "off" });
    let url = std::env::var("DATABASE_URL").map_err(|_| "set DATABASE_URL to the Postgres connection string")?;
    let db = open(&url)?;
    onboarding::setup(&db, &config)?;
    let db = Mutex::new(db);
    let state = Arc::new(App { config, db, mailer, personal_mailer, google, inbound, resend, paystack });
    let app = Router::new()
        .route("/health", get(health))
        .route("/", get(landing))
        .route("/download", get(landing))
        .route("/subscribe", post(subscribe::post).layer(axum::extract::DefaultBodyLimit::max(1_000)))
        .route("/threads", get(threads))
        .route("/send", post(personal::send))
        .route("/sent", get(personal::sent))
        .route("/contracts", post(contracts::create).layer(axum::extract::DefaultBodyLimit::max(contracts::MAX_PDF + 200_000)))
        .route("/contracts/:id/file", get(contracts::file))
        .route("/agreements", get(agreements::get_list).post(agreements::post).layer(axum::extract::DefaultBodyLimit::max(contracts::MAX_PDF + 200_000)))
        .route("/agreements/outside", post(agreements::post_outside).layer(axum::extract::DefaultBodyLimit::max(contracts::MAX_PDF + 200_000)))
        .route("/agreements/:id/link", post(agreements::post_link))
        .route("/s/:token", get(agreements::get_link))
        .route("/agreements/:id/file", get(agreements::get_file))
        .route("/agreements/:id/sign", post(agreements::post_sign))
        .route("/agreements/:id/decline", post(agreements::post_decline))
        .route("/agreement-check/:sha", get(agreements::get_check))
        .route("/people", get(chat::get_people))
        .route("/groups", get(chat::get_groups).post(chat::post_group))
        .route("/groups/:id", axum::routing::delete(chat::delete_group))
        .route("/groups/:id/access", get(chat::get_access))
        .route("/groups/:id/members", post(chat::post_member).delete(chat::delete_member))
        .route("/groups/:id/messages", post(chat::post_message))
        .route("/groups/:id/messages/:post", axum::routing::patch(chat::patch_message).delete(chat::delete_message))
        .route("/groups/:id/messages/:post/reactions", post(chat::post_reaction))
        .route("/groups/:id/presence", post(team::post_presence))
        .route("/groups/:id/folders", get(team::get_items).post(team::post_item))
        .route("/groups/:id/folders/:item", axum::routing::delete(team::delete_item))
        .route("/webhooks/postmark/inbound", post(inbound::receive))
        .route("/webhooks/resend/inbound", post(resend::receive))
        .route("/auth/code", post(code))
        .route("/auth/verify", post(verify))
        .route("/auth/google", get(google_id).post(google_sign_in))
        .route("/me", get(me))
        .route("/workspaces/open", post(workspaces))
        .route("/invitations", get(onboarding::get_waiting))
        .route("/invitation", get(onboarding::get_invitation))
        .route("/invitation/accept", post(onboarding::post_accept))
        .route("/auth/logout", post(logout))
        .route("/billing", get(billing::get_status))
        .route("/billing/checkout", post(billing::post_checkout))
        .route("/r/:token", get(reports::view))
        .route("/reports/quarter", get(reports::get_current).put(reports::put_current))
        .route("/webhooks/paystack", post(billing::webhook))
        .route("/invites", get(invites).post(invite))
        .route("/invites/revoke", post(revoke))
        .with_state(state.clone());
    // Checked at start and hourly, so a server that slept catches up.
    std::thread::spawn(move || loop {
        reports::run(&state);
        std::thread::sleep(std::time::Duration::from_secs(3600));
    });
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("Listening on http://{addr}");
    let app = Router::new().fallback_service(app).layer(axum::middleware::map_request(route_company));
    axum::serve(listener, app).await?;
    Ok(())
}