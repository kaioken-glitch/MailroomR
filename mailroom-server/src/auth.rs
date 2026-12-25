use crate::config::{domain_of, free_mail, normalize, Config, Workspace};
use crate::mail;
use axum::{
    extract::State,
    http::{header::HOST, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use rand::{distributions::Alphanumeric, rngs::OsRng, Rng};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct AuthApp {
    pub config: Config,
    pub db: Mutex<Connection>,
    pub mailer: mail::Mailer,
    pub http: reqwest::Client,
    pub supabase_url: Option<String>,
    pub supabase_anon_key: Option<String>,
}

pub type SharedAuth = State<Arc<AuthApp>>;

const NOT_INVITED: (StatusCode, &'static str) =
    (StatusCode::FORBIDDEN, "This address has no access to this workspace");
const CODES_PER_DAY: i64 = 10;
const FAILS_PER_DAY: i64 = 15;
const WORKSPACE_CODES_PER_DAY: i64 = 200;
const TOO_MANY: (StatusCode, &'static str) =
    (StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Try again tomorrow.");

#[derive(Serialize)]
struct ErrorBody {
    error: &'static str,
    message: &'static str,
}

pub struct AuthFail(pub StatusCode, pub &'static str, pub &'static str);

impl IntoResponse for AuthFail {
    fn into_response(self) -> Response {
        (
            self.0,
            Json(ErrorBody {
                error: self.1,
                message: self.2,
            }),
        )
            .into_response()
    }
}

type Reply<T> = Result<T, AuthFail>;

#[derive(Deserialize)]
pub struct CodeReq {
    pub email: String,
}

#[derive(Deserialize)]
pub struct VerifyReq {
    pub email: String,
    pub code: String,
}

#[derive(Deserialize)]
pub struct LoginReq {
    pub email: String,
    pub password: String,
}

#[derive(Serialize)]
pub struct MeUser {
    pub workspace: String,
    pub email: String,
    pub role: &'static str,
    pub external: bool,
}

#[derive(Serialize)]
pub struct SessionOut {
    pub access_token: String,
    pub token_type: &'static str,
    pub user: MeUser,
}

pub fn router(state: Arc<AuthApp>) -> Router {
    Router::new()
        .route("/auth/code", post(request_code))
        .route("/auth/verify", post(verify_code))
        .route("/auth/login", post(login))
        .route("/auth/me", get(me))
        .route("/auth/logout", post(logout))
        .with_state(state)
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn hash_str(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn broken(_: rusqlite::Error) -> AuthFail {
    AuthFail(StatusCode::INTERNAL_SERVER_ERROR, "db_error", "Server error")
}

fn workspace<'a>(config: &'a Config, h: &HeaderMap) -> Reply<&'a Workspace> {
    h.get(HOST)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| config.by_host(v))
        .ok_or(AuthFail(
            StatusCode::NOT_FOUND,
            "unknown_host",
            "Unknown workspace address",
        ))
}

fn bearer_hash(h: &HeaderMap) -> String {
    let raw = h
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
        .unwrap_or("");
    hash_str(raw.trim())
}

fn bearer_raw(h: &HeaderMap) -> Option<&str> {
    h.get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn resolve_role(db: &Connection, w: &Workspace, email: &str) -> Reply<Option<&'static str>> {
    let company = domain_of(email) == w.domain;
    if w.owners.iter().any(|o| o == email) {
        return Ok(Some("Owner"));
    }
    if free_mail(email) && !w.allow_free_mail {
        return Ok(None);
    }
    let invited: Option<String> = db
        .query_row(
            "SELECT role FROM invites WHERE workspace=?1 AND email=?2",
            [&w.slug, email],
            |r| r.get(0),
        )
        .optional()
        .map_err(broken)?;

    Ok(match invited.as_deref() {
        Some("Admin") if company => Some("Admin"),
        Some(_) => Some("Member"),
        None if company || w.external.iter().any(|e| e == email) => Some("Member"),
        None => None,
    })
}

fn recent_events(db: &Connection, slug: &str, email: Option<&str>, kind: &str) -> Reply<i64> {
    db.query_row(
        "SELECT COUNT(*) FROM events WHERE workspace=?1 AND (?2 IS NULL OR email=?2) AND kind=?3 AND at>?4",
        params![slug, email, kind, now() - 86_400],
        |r| r.get(0),
    )
    .map_err(broken)
}

fn record_event(db: &Connection, slug: &str, email: &str, kind: &str) -> Reply<()> {
    db.execute("DELETE FROM events WHERE at<=?1", [now() - 86_400])
        .map_err(broken)?;
    db.execute(
        "INSERT INTO events VALUES (?1,?2,?3,?4)",
        params![slug, email, kind, now()],
    )
    .map_err(broken)?;
    Ok(())
}

fn issue_code(db: &Connection, w: &Workspace, email: &str) -> Reply<String> {
    resolve_role(db, w, email)?.ok_or(AuthFail(
        NOT_INVITED.0,
        "not_invited",
        NOT_INVITED.1,
    ))?;

    let last: Option<i64> = db
        .query_row(
            "SELECT sent FROM codes WHERE workspace=?1 AND email=?2",
            [w.slug.as_str(), email],
            |r| r.get(0),
        )
        .optional()
        .map_err(broken)?;
    if last.is_some_and(|t| now() - t < 60) {
        return Err(AuthFail(
            StatusCode::TOO_MANY_REQUESTS,
            "cooldown",
            "Wait a minute before asking again",
        ));
    }

    if recent_events(db, &w.slug, Some(email), "code")? >= CODES_PER_DAY
        || recent_events(db, &w.slug, Some(email), "fail")? >= FAILS_PER_DAY
        || recent_events(db, &w.slug, None, "code")? >= WORKSPACE_CODES_PER_DAY
    {
        return Err(AuthFail(TOO_MANY.0, "rate_limited", TOO_MANY.1));
    }

    let code = format!("{:06}", OsRng.gen_range(0..1_000_000));
    db.execute(
        "REPLACE INTO codes VALUES (?1,?2,?3,?4,0,?5)",
        params![w.slug, email, hash_str(&code), now() + 600, now()],
    )
    .map_err(broken)?;
    record_event(db, &w.slug, email, "code")?;
    Ok(code)
}

fn redeem_code(db: &Connection, w: &Workspace, email: &str, code: &str) -> Reply<()> {
    if recent_events(db, &w.slug, Some(email), "fail")? >= FAILS_PER_DAY {
        return Err(AuthFail(TOO_MANY.0, "rate_limited", TOO_MANY.1));
    }
    let live = db
        .execute(
            "UPDATE codes SET tries=tries+1 WHERE workspace=?1 AND email=?2",
            [w.slug.as_str(), email],
        )
        .map_err(broken)?;
    let ok = db
        .execute(
            "DELETE FROM codes WHERE workspace=?1 AND email=?2 AND hash=?3 AND expires>?4 AND tries<=5",
            params![w.slug, email, hash_str(code.trim()), now()],
        )
        .map_err(broken)?;
    if ok == 1 {
        return Ok(());
    }
    if live == 1 {
        record_event(db, &w.slug, email, "fail")?;
    }
    Err(AuthFail(
        StatusCode::UNAUTHORIZED,
        "invalid_code",
        "Wrong or expired code",
    ))
}

async fn request_code(
    State(app): SharedAuth,
    h: HeaderMap,
    Json(req): Json<CodeReq>,
) -> Reply<(StatusCode, &'static str)> {
    let w = workspace(&app.config, &h)?;
    let email = normalize(&req.email).ok_or(AuthFail(
        StatusCode::BAD_REQUEST,
        "invalid_email",
        "Enter a valid email address",
    ))?;
    if free_mail(&email) && !w.allow_free_mail {
        return Err(AuthFail(
            StatusCode::BAD_REQUEST,
            "free_mail_blocked",
            "Use your company email",
        ));
    }

    let code = {
        let db = app.db.lock().unwrap();
        issue_code(&db, w, &email)?
    };

    let (mailer, slug, to) = (app.clone(), w.slug.clone(), email.clone());
    let sent = tokio::task::spawn_blocking(move || mailer.mailer.send_code(&slug, &to, &code)).await;
    if let Err(e) = sent.map_err(|e| e.to_string()).and_then(|r| r) {
        tracing::error!(workspace = %w.slug, email = %email, error = %e, "failed to send sign-in code");
        app.db
            .lock()
            .unwrap()
            .execute(
                "DELETE FROM codes WHERE workspace=?1 AND email=?2",
                [&w.slug, &email],
            )
            .map_err(broken)?;
        return Err(AuthFail(
            StatusCode::BAD_GATEWAY,
            "mail_failed",
            "Couldn't send the email. Try again shortly.",
        ));
    }

    Ok((StatusCode::OK, "sent"))
}

async fn verify_code(
    State(app): SharedAuth,
    h: HeaderMap,
    Json(req): Json<VerifyReq>,
) -> Reply<Json<SessionOut>> {
    let w = workspace(&app.config, &h)?;
    let email = normalize(&req.email).ok_or(AuthFail(
        StatusCode::UNAUTHORIZED,
        "invalid_code",
        "Wrong or expired code",
    ))?;

    let role = {
        let db = app.db.lock().unwrap();
        redeem_code(&db, w, &email, &req.code)?;
        resolve_role(&db, w, &email)?.ok_or(AuthFail(
            NOT_INVITED.0,
            "not_invited",
            NOT_INVITED.1,
        ))?
    };

    let token: String = OsRng
        .sample_iter(&Alphanumeric)
        .take(43)
        .map(char::from)
        .collect();

    {
        let db = app.db.lock().unwrap();
        db.execute(
            "INSERT INTO sessions VALUES (?1,?2,?3,?4)",
            params![hash_str(&token), w.slug, email, now() + 86_400],
        )
        .map_err(broken)?;
    }

    Ok(Json(SessionOut {
        access_token: token,
        token_type: "Bearer",
        user: MeUser {
            workspace: w.slug.clone(),
            email: email.clone(),
            role,
            external: domain_of(&email) != w.domain,
        },
    }))
}

async fn login(
    State(app): SharedAuth,
    h: HeaderMap,
    Json(req): Json<LoginReq>,
) -> Reply<Json<serde_json::Value>> {
    let w = workspace(&app.config, &h)?;
    let email = normalize(&req.email).ok_or(AuthFail(
        StatusCode::BAD_REQUEST,
        "invalid_email",
        "Enter a valid email address",
    ))?;
    if req.password.is_empty() {
        return Err(AuthFail(
            StatusCode::BAD_REQUEST,
            "missing_password",
            "Password is required",
        ));
    }

    let role = {
        let db = app.db.lock().unwrap();
        resolve_role(&db, w, &email)?.ok_or(AuthFail(
            NOT_INVITED.0,
            "not_invited",
            NOT_INVITED.1,
        ))?
    };

    let (Some(url), Some(key)) = (&app.supabase_url, &app.supabase_anon_key) else {
        return Err(AuthFail(
            StatusCode::SERVICE_UNAVAILABLE,
            "supabase_unconfigured",
            "Password login is not configured on this server",
        ));
    };

    let endpoint = format!("{}/auth/v1/token?grant_type=password", url.trim_end_matches('/'));
    let resp = app
        .http
        .post(endpoint)
        .header("apikey", key)
        .json(&serde_json::json!({ "email": email, "password": req.password }))
        .send()
        .await
        .map_err(|_| AuthFail(StatusCode::BAD_GATEWAY, "upstream_error", "Auth provider unreachable"))?;

    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let body = resp
        .text()
        .await
        .map_err(|_| AuthFail(StatusCode::BAD_GATEWAY, "upstream_error", "Invalid auth response"))?;
    if !status.is_success() {
        return Err(AuthFail(
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            "Invalid email or password",
        ));
    }

    let mut val: serde_json::Value = serde_json::from_str(&body)
        .map_err(|_| AuthFail(StatusCode::BAD_GATEWAY, "upstream_error", "Malformed auth JSON"))?;
    if let Some(obj) = val.as_object_mut() {
        obj.insert(
            "workspace_user".to_string(),
            serde_json::json!({
                "workspace": w.slug,
                "email": email,
                "role": role,
                "external": domain_of(&email) != w.domain,
            }),
        );
    }
    Ok(Json(val))
}

async fn me(State(app): SharedAuth, h: HeaderMap) -> Reply<Json<MeUser>> {
    let w = workspace(&app.config, &h)?;
    let out = AuthFail(StatusCode::UNAUTHORIZED, "signed_out", "Signed out");

    let local_email: Option<String> = {
        let db = app.db.lock().unwrap();
        db.query_row(
            "SELECT email FROM sessions WHERE hash=?1 AND workspace=?2 AND expires>?3",
            params![bearer_hash(&h), w.slug, now()],
            |r| r.get(0),
        )
        .optional()
        .map_err(broken)?
    };

    let email = match local_email {
        Some(e) => e,
        None => {
            let token = bearer_raw(&h).ok_or(out)?;
            let (Some(url), Some(key)) = (&app.supabase_url, &app.supabase_anon_key) else {
                return Err(AuthFail(StatusCode::UNAUTHORIZED, "signed_out", "Signed out"));
            };
            let endpoint = format!("{}/auth/v1/user", url.trim_end_matches('/'));
            let resp = app
                .http
                .get(endpoint)
                .header("apikey", key)
                .bearer_auth(token)
                .send()
                .await
                .map_err(|_| AuthFail(StatusCode::BAD_GATEWAY, "upstream_error", "Auth provider unreachable"))?;
            if !resp.status().is_success() {
                return Err(AuthFail(StatusCode::UNAUTHORIZED, "invalid_token", "Signed out"));
            }
            let v: serde_json::Value = resp
                .json()
                .await
                .map_err(|_| AuthFail(StatusCode::BAD_GATEWAY, "upstream_error", "Invalid user JSON"))?;
            v["email"].as_str().unwrap_or_default().to_lowercase()
        }
    };

    let role = {
        let db = app.db.lock().unwrap();
        resolve_role(&db, w, &email)?.ok_or(AuthFail(
            StatusCode::UNAUTHORIZED,
            "signed_out",
            "Signed out",
        ))?
    };

    Ok(Json(MeUser {
        workspace: w.slug.clone(),
        email: email.clone(),
        role,
        external: domain_of(&email) != w.domain,
    }))
}

async fn logout(State(app): SharedAuth, h: HeaderMap) -> Reply<(StatusCode, &'static str)> {
    app.db
        .lock()
        .unwrap()
        .execute("DELETE FROM sessions WHERE hash=?1", [bearer_hash(&h)])
        .map_err(broken)?;
    Ok((StatusCode::OK, "bye"))
}