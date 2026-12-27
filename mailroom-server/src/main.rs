//! Sign-in server. Speaks plain HTTP and is meant to sit on loopback behind a TLS proxy.
//! Sign-in codes are emailed through Postmark or Resend. MAIL_DRY_RUN=true prints them here instead.
mod chat;
mod config;
mod google;
mod inbound;
mod mail;
mod personal;
mod team;
#[cfg(test)]
mod tests;

use axum::{
    extract::State,
    http::{header::HOST, HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use config::{domain_of, free_mail, normalize, Config, Workspace};
use rand::{distributions::Alphanumeric, rngs::OsRng, Rng};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

struct App {
    config: Config,
    db: Mutex<Connection>,
    mailer: mail::Mailer,
    google: Option<google::Google>,
    /// "user:password" the mail webhook must present.
    inbound: Option<String>,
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
#[derive(Serialize)]
struct Me { workspace: String, email: String, role: &'static str, external: bool, mailbox: String, personal: bool }
#[derive(Serialize)]
struct Invite { email: String, role: String, external: bool }
#[derive(Serialize)]
struct ThreadSummary {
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
const TOO_MANY: Fail = (StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Try again tomorrow.");

/// Events of one kind in the last 24 hours, for one address or (email = None) a whole workspace.
fn recent(db: &Connection, slug: &str, email: Option<&str>, kind: &str) -> Reply<i64> {
    db.query_row(
        "SELECT COUNT(*) FROM events WHERE workspace=?1 AND (?2 IS NULL OR email=?2) AND kind=?3 AND at>?4",
        params![slug, email, kind, now() - 86_400],
        |r| r.get(0),
    )
    .map_err(broken)
}

fn record(db: &Connection, slug: &str, email: &str, kind: &str) -> Reply<()> {
    db.execute("DELETE FROM events WHERE at<=?1", [now() - 86_400]).map_err(broken)?;
    db.execute("INSERT INTO events VALUES (?1,?2,?3,?4)", params![slug, email, kind, now()]).map_err(broken)?;
    Ok(())
}

/// Checks the limits and stores a new code. Returns the code to deliver.
fn issue(db: &Connection, w: &Workspace, email: &str) -> Reply<String> {
    role(db, w, email)?.ok_or(NOT_INVITED)?;
    let last: Option<i64> = db
        .query_row("SELECT sent FROM codes WHERE workspace=?1 AND email=?2", [w.slug.as_str(), email], |r| r.get(0))
        .optional()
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
        "REPLACE INTO codes VALUES (?1,?2,?3,?4,0,?5)",
        params![w.slug, email, hash(&code), now() + 600, now()],
    )
    .map_err(broken)?;
    record(db, &w.slug, email, "code")?;
    Ok(code)
}

/// Undoes `issue` when the email could not be sent: the code dies and the daily
/// allowance is given back. The row stays so the one-minute wait still applies.
fn cancel(db: &Connection, slug: &str, email: &str) -> Reply<()> {
    db.execute("UPDATE codes SET hash='', expires=0 WHERE workspace=?1 AND email=?2", [slug, email])
        .map_err(broken)?;
    db.execute(
        "DELETE FROM events WHERE rowid=(SELECT MAX(rowid) FROM events WHERE workspace=?1 AND email=?2 AND kind='code')",
        [slug, email],
    )
    .map_err(broken)?;
    Ok(())
}

/// Uses up a code. Wrong guesses against a live code count towards the daily limit.
fn redeem(db: &Connection, w: &Workspace, email: &str, code: &str) -> Reply<()> {
    if recent(db, &w.slug, Some(email), "fail")? >= FAILS_PER_DAY {
        return Err(TOO_MANY);
    }
    let live = db
        .execute("UPDATE codes SET tries=tries+1 WHERE workspace=?1 AND email=?2 AND hash<>''", [w.slug.as_str(), email])
        .map_err(broken)?;
    let ok = db
        .execute(
            "DELETE FROM codes WHERE workspace=?1 AND email=?2 AND hash=?3 AND expires>?4 AND tries<=5",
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
fn broken(_: rusqlite::Error) -> Fail {
    (StatusCode::INTERNAL_SERVER_ERROR, "Server error")
}

fn workspace<'a>(config: &'a Config, h: &HeaderMap) -> Reply<&'a Workspace> {
    h.get(HOST)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| config.by_host(v))
        .ok_or((StatusCode::NOT_FOUND, "Unknown workspace address"))
}

/// The one access rule, used at sign-in and again on every signed-in request.
fn role(db: &Connection, w: &Workspace, email: &str) -> Reply<Option<&'static str>> {
    let company = domain_of(email) == w.domain;
    if w.owners.iter().any(|o| o == email) {
        return Ok(Some("Owner"));
    }
    if w.personal {
        // Company-domain addresses are handed out here, so only owners may sign in with one.
        if company {
            return Ok(None);
        }
        let known = w.open_signup || w.external.iter().any(|e| e == email)
            || db.query_row("SELECT COUNT(*) FROM invites WHERE workspace=?1 AND email=?2", [&w.slug, email], |r| r.get::<_, i64>(0))
                .map_err(broken)? > 0;
        return Ok(known.then_some("Member"));
    }
    if free_mail(email) && !w.allow_free_mail {
        return Ok(None);
    }
    let invited: Option<String> = db
        .query_row("SELECT role FROM invites WHERE workspace=?1 AND email=?2", [&w.slug, email], |r| r.get(0))
        .optional()
        .map_err(broken)?;
    Ok(match invited.as_deref() {
        Some("Admin") if company => Some("Admin"),
        Some(_) => Some("Member"),
        None if company || w.external.iter().any(|e| e == email) => Some("Member"),
        None => None,
    })
}

fn open(path: &str) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    if db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? < 1 {
        db.execute_batch("DROP TABLE IF EXISTS codes; DROP TABLE IF EXISTS sessions; PRAGMA user_version=1;")?;
    }
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS codes(workspace TEXT, email TEXT, hash TEXT, expires INT, tries INT, sent INT, PRIMARY KEY(workspace,email));
         CREATE TABLE IF NOT EXISTS sessions(hash TEXT PRIMARY KEY, workspace TEXT, email TEXT, expires INT);
         CREATE TABLE IF NOT EXISTS events(workspace TEXT, email TEXT, kind TEXT, at INT);
         CREATE TABLE IF NOT EXISTS invites(workspace TEXT, email TEXT, role TEXT, PRIMARY KEY(workspace,email));
         CREATE TABLE IF NOT EXISTS threads(
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             workspace TEXT NOT NULL,
             sender TEXT NOT NULL,
             company TEXT NOT NULL,
             subject TEXT NOT NULL,
             body TEXT NOT NULL,
             sent_at TEXT NOT NULL,
             unread INTEGER NOT NULL DEFAULT 1,
             verified INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE IF NOT EXISTS mailboxes(workspace TEXT, email TEXT, handle TEXT, PRIMARY KEY(workspace,email), UNIQUE(workspace,handle));
         CREATE TABLE IF NOT EXISTS sent(id INTEGER PRIMARY KEY AUTOINCREMENT, workspace TEXT, owner TEXT, recipient TEXT, subject TEXT, body TEXT, at INT);
         CREATE TABLE IF NOT EXISTS chat_groups(id INTEGER PRIMARY KEY AUTOINCREMENT, workspace TEXT, name TEXT, broadcast INT);
         CREATE TABLE IF NOT EXISTS chat_members(group_id INT, mailbox TEXT, admin INT, PRIMARY KEY(group_id, mailbox));
         CREATE TABLE IF NOT EXISTS chat_posts(id INTEGER PRIMARY KEY AUTOINCREMENT, group_id INT, sender TEXT, body TEXT, sent_at TEXT);
         CREATE TABLE IF NOT EXISTS presence(group_id INT, mailbox TEXT, seen INT, typing INT, status TEXT, PRIMARY KEY(group_id, mailbox));
         CREATE TABLE IF NOT EXISTS folder_items(id INTEGER PRIMARY KEY AUTOINCREMENT, group_id INT, parent INT, name TEXT, link TEXT, added_by TEXT, added_at TEXT);",
    )?;
    // Columns added for inbound mail.
    let has: i64 = db.query_row("SELECT COUNT(*) FROM pragma_table_info('threads') WHERE name='recipient'", [], |r| r.get(0))?;
    if has == 0 {
        db.execute_batch(
            "ALTER TABLE threads ADD COLUMN recipient TEXT NOT NULL DEFAULT '';
             ALTER TABLE threads ADD COLUMN message_id TEXT;",
        )?;
    }
    db.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS threads_message ON threads(workspace, message_id);")?;
    Ok(db)
}

/// Personal mail is private. Shared addresses are open to everyone on the company domain.
fn visible(w: &Workspace, me: &Me, recipient: &str) -> bool {
    recipient == me.mailbox || (!me.external && w.shared.iter().any(|s| s == recipient))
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

fn start_session(db: &Connection, w: &Workspace, email: &str) -> Reply<String> {
    // The address exists from the first sign-in, so others can write to it straight away.
    if w.personal {
        personal::mailbox(db, w, email)?;
    }
    let token: String = OsRng.sample_iter(&Alphanumeric).take(43).map(char::from).collect();
    db.execute(
        "INSERT INTO sessions VALUES (?1,?2,?3,?4)",
        params![hash(&token), w.slug, email, now() + 86_400],
    )
    .map_err(broken)?;
    Ok(token)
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

fn session(db: &Connection, w: &Workspace, h: &HeaderMap) -> Reply<Me> {
    let out = (StatusCode::UNAUTHORIZED, "Signed out");
    let email: String = db
        .query_row(
            "SELECT email FROM sessions WHERE hash=?1 AND workspace=?2 AND expires>?3",
            params![bearer(h), w.slug, now()],
            |r| r.get(0),
        )
        .optional()
        .map_err(broken)?
        .ok_or(out)?;
    let role = role(db, w, &email)?.ok_or(out)?;
    let external = domain_of(&email) != w.domain;
    let mailbox = if w.personal { personal::mailbox(db, w, &email)? } else { email.clone() };
    Ok(Me { workspace: w.slug.clone(), email, role, external, mailbox, personal: w.personal })
}

async fn me(State(app): Shared, h: HeaderMap) -> Reply<Json<Me>> {
    let w = workspace(&app.config, &h)?;
    session(&app.db.lock().unwrap(), w, &h).map(Json)
}

async fn logout(State(app): Shared, h: HeaderMap) -> Reply<String> {
    app.db.lock().unwrap().execute("DELETE FROM sessions WHERE hash=?1", [bearer(&h)]).map_err(broken)?;
    Ok("bye".into())
}

async fn threads(State(app): Shared, h: HeaderMap) -> Reply<Json<Vec<ThreadSummary>>> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    let mut stmt = db
        .prepare(
            "SELECT id, sender, company, subject, body, sent_at, unread, verified, recipient
             FROM threads WHERE workspace=?1 ORDER BY id DESC",
        )
        .map_err(broken)?;
    let rows = stmt
        .query_map([&w.slug], |r| {
            let thread = ThreadSummary {
                id: r.get(0)?,
                from: r.get(1)?,
                company: r.get(2)?,
                subject: r.get(3)?,
                body: r.get(4)?,
                time: r.get(5)?,
                unread: r.get::<_, i64>(6)? != 0,
                verified: r.get::<_, i64>(7)? != 0,
            };
            Ok((r.get::<_, String>(8)?, thread))
        })
        .map_err(broken)?;
    let rows: Vec<_> = rows.collect::<rusqlite::Result<_>>().map_err(broken)?;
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
    let mut q = db.prepare("SELECT email, role FROM invites WHERE workspace=?1 ORDER BY email").map_err(broken)?;
    let rows = q
        .query_map([&w.slug], |r| {
            let email: String = r.get(0)?;
            let external = domain_of(&email) != w.domain;
            Ok(Invite { email, role: r.get(1)?, external })
        })
        .map_err(broken)?;
    Ok(Json(rows.collect::<rusqlite::Result<_>>().map_err(broken)?))
}

fn invited_role(db: &Connection, w: &Workspace, email: &str) -> Reply<Option<String>> {
    db.query_row("SELECT role FROM invites WHERE workspace=?1 AND email=?2", [&w.slug, email], |r| r.get(0))
        .optional()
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
    let db = app.db.lock().unwrap();
    let me = manager(&db, w, &h)?;
    let email = normalize(&new.email).ok_or((StatusCode::BAD_REQUEST, "Enter a valid email address"))?;
    if free_mail(&email) && !w.allow_free_mail {
        return Err((StatusCode::BAD_REQUEST, "Free mail addresses are blocked for this workspace"));
    }
    if !["Admin", "Member"].contains(&new.role.as_str()) {
        return Err((StatusCode::BAD_REQUEST, "Role must be Admin or Member"));
    }
    if new.role == "Admin" && domain_of(&email) != w.domain {
        return Err((StatusCode::BAD_REQUEST, "Outside addresses can only be Members"));
    }
    if me.role != "Owner" && (new.role == "Admin" || invited_role(&db, w, &email)?.as_deref() == Some("Admin")) {
        return Err((StatusCode::FORBIDDEN, "Only an owner can manage admins"));
    }
    db.execute("REPLACE INTO invites VALUES (?1,?2,?3)", [&w.slug, &email, &new.role]).map_err(broken)?;
    list(&db, w)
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
        "DELETE FROM invites WHERE workspace=?1 AND email=?2",
        "DELETE FROM codes WHERE workspace=?1 AND email=?2",
        "DELETE FROM sessions WHERE workspace=?1 AND email=?2",
    ] {
        db.execute(sql, [&w.slug, &email]).map_err(broken)?;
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
    println!("Google sign-in: {}", if google.is_some() { "on" } else { "off" });
    let inbound = inbound::credentials()?;
    println!("Inbound mail: {}", if inbound.is_some() { "on" } else { "off" });
    let db = Mutex::new(open(&config.database)?);
    let app = Router::new()
        .route("/health", get(health))
        .route("/threads", get(threads))
        .route("/send", post(personal::send))
        .route("/sent", get(personal::sent))
        .route("/groups", get(chat::get_groups).post(chat::post_group))
        .route("/groups/:id/messages", post(chat::post_message))
        .route("/groups/:id/presence", post(team::post_presence))
        .route("/groups/:id/folders", get(team::get_items).post(team::post_item))
        .route("/groups/:id/folders/:item", axum::routing::delete(team::delete_item))
        .route("/webhooks/postmark/inbound", post(inbound::receive))
        .route("/auth/code", post(code))
        .route("/auth/verify", post(verify))
        .route("/auth/google", get(google_id).post(google_sign_in))
        .route("/me", get(me))
        .route("/auth/logout", post(logout))
        .route("/invites", get(invites).post(invite))
        .route("/invites/revoke", post(revoke))
        .with_state(Arc::new(App { config, db, mailer, google, inbound }));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("Listening on http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}