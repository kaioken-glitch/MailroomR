use axum::{
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::RwLock;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkspaceRole {
    Owner,
    Admin,
    Member,
}

#[derive(Clone, Debug)]
pub struct WorkspaceConfig {
    pub slug: String,
    pub domain: String,
    pub hosts: Vec<String>,
    pub owners: Vec<String>,
    pub admins: Vec<String>,
}

impl Default for WorkspaceConfig {
    fn default() -> Self {
        Self {
            slug: "acme".to_string(),
            domain: "acme.co.ke".to_string(),
            hosts: vec!["mailroom.acme.internal".to_string()],
            owners: vec!["owner@acme.co.ke".to_string()],
            admins: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
struct PendingCode {
    code: String,
    expires_at: Instant,
    last_sent_at: Instant,
    attempts: u8,
}

#[derive(Clone, Debug, Serialize)]
pub struct AuthUser {
    pub id: String,
    pub email: String,
    pub role: WorkspaceRole,
    pub workspace: String,
    pub domain: String,
}

#[derive(Clone, Debug)]
struct SessionRecord {
    user: AuthUser,
    created_at: u64,
    expires_at: u64,
}

#[derive(Clone)]
pub struct AuthState {
    pub workspace: WorkspaceConfig,
    pub http: reqwest::Client,
    pub supabase_url: Option<String>,
    pub supabase_anon_key: Option<String>,
    pub postmark_token: Option<String>,
    pub from_email: String,
    pub mail_dry_run: bool,
    pub code_ttl: Duration,
    pub session_ttl_secs: u64,
    codes: Arc<RwLock<HashMap<String, PendingCode>>>,
    sessions: Arc<RwLock<HashMap<String, SessionRecord>>>,
}

impl AuthState {
    pub fn from_env(workspace: WorkspaceConfig) -> Self {
        let supabase_url = std::env::var("SUPABASE_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let supabase_anon_key = std::env::var("SUPABASE_ANON_KEY")
            .or_else(|_| std::env::var("SUPABASE_PUBLISHABLE_KEY"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let postmark_token = std::env::var("POSTMARK_SERVER_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let mail_dry_run = std::env::var("MAIL_DRY_RUN")
            .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
            .unwrap_or(true);
        let from_email = std::env::var("MAIL_FROM")
            .unwrap_or_else(|_| format!("noreply@{}", workspace.domain));

        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_default();

        Self {
            workspace,
            http,
            supabase_url,
            supabase_anon_key,
            postmark_token,
            from_email,
            mail_dry_run,
            code_ttl: Duration::from_secs(600),
            session_ttl_secs: 60 * 60 * 24 * 7,
            codes: Arc::new(RwLock::new(HashMap::new())),
            sessions: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn resolve_role(&self, email: &str) -> WorkspaceRole {
        let e = email.trim().to_ascii_lowercase();
        if self.workspace.owners.iter().any(|o| o.eq_ignore_ascii_case(&e)) {
            WorkspaceRole::Owner
        } else if self.workspace.admins.iter().any(|a| a.eq_ignore_ascii_case(&e)) {
            WorkspaceRole::Admin
        } else {
            WorkspaceRole::Member
        }
    }

    pub fn is_workspace_domain(&self, email: &str) -> bool {
        let Some((_, domain)) = email.trim().rsplit_once('@') else {
            return false;
        };
        domain.eq_ignore_ascii_case(&self.workspace.domain)
    }
}

#[derive(Serialize)]
struct ErrorBody {
    error: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

pub struct AuthError {
    status: StatusCode,
    code: &'static str,
    detail: Option<String>,
}

impl AuthError {
    fn bad_request(code: &'static str, detail: impl Into<String>) -> Self {
        Self { status: StatusCode::BAD_REQUEST, code, detail: Some(detail.into()) }
    }
    fn unauthorized(code: &'static str, detail: impl Into<String>) -> Self {
        Self { status: StatusCode::UNAUTHORIZED, code, detail: Some(detail.into()) }
    }
    fn forbidden(code: &'static str, detail: impl Into<String>) -> Self {
        Self { status: StatusCode::FORBIDDEN, code, detail: Some(detail.into()) }
    }
    fn too_many(code: &'static str, detail: impl Into<String>) -> Self {
        Self { status: StatusCode::TOO_MANY_REQUESTS, code, detail: Some(detail.into()) }
    }
    fn service_unavailable(code: &'static str) -> Self {
        Self { status: StatusCode::SERVICE_UNAVAILABLE, code, detail: None }
    }
    fn upstream(status: StatusCode, detail: impl Into<String>) -> Self {
        Self { status, code: "upstream_error", detail: Some(detail.into()) }
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        (self.status, Json(ErrorBody { error: self.code, detail: self.detail })).into_response()
    }
}

#[derive(Deserialize)]
pub struct CodeRequest {
    pub email: String,
}

#[derive(Deserialize)]
pub struct VerifyCodeRequest {
    pub email: String,
    pub code: String,
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Serialize)]
pub struct SessionResponse {
    pub access_token: String,
    pub token_type: &'static str,
    pub expires_in: u64,
    pub user: AuthUser,
}

pub fn router(state: AuthState) -> Router {
    Router::new()
        .route("/auth/code", post(request_code))
        .route("/auth/verify", post(verify_code))
        .route("/auth/login", post(login))
        .route("/auth/me", get(me))
        .route("/auth/logout", post(logout))
        .with_state(state)
}

pub async fn require_auth_middleware(
    State(state): State<AuthState>,
    mut req: Request,
    next: Next,
) -> Result<Response, AuthError> {
    let token = extract_bearer_token(req.headers())?;
    let user = resolve_user_from_token(&state, token).await?;
    req.extensions_mut().insert(user);
    Ok(next.run(req).await)
}

pub async fn request_code(
    State(state): State<AuthState>,
    Json(req): Json<CodeRequest>,
) -> Result<(StatusCode, &'static str), AuthError> {
    let email = normalize_email(&req.email)?;
    if !state.is_workspace_domain(&email) {
        return Err(AuthError::forbidden(
            "domain_not_allowed",
            format!("Only @{} addresses may sign in to {}", state.workspace.domain, state.workspace.slug),
        ));
    }

    let now = Instant::now();
    let code = generate_six_digit_code(&email, now);

    {
        let mut codes = state.codes.write().await;
        if let Some(existing) = codes.get(&email) {
            if now.duration_since(existing.last_sent_at) < Duration::from_secs(15) {
                return Err(AuthError::too_many("rate_limited", "Wait before requesting another code"));
            }
        }
        codes.insert(
            email.clone(),
            PendingCode {
                code: code.clone(),
                expires_at: now + state.code_ttl,
                last_sent_at: now,
                attempts: 0,
            },
        );
    }

    deliver_code(&state, &email, &code).await?;
    Ok((StatusCode::OK, "sent"))
}

pub async fn verify_code(
    State(state): State<AuthState>,
    Json(req): Json<VerifyCodeRequest>,
) -> Result<Json<SessionResponse>, AuthError> {
    let email = normalize_email(&req.email)?;
    let submitted = req.code.trim();
    if submitted.len() != 6 || !submitted.bytes().all(|b| b.is_ascii_digit()) {
        return Err(AuthError::bad_request("invalid_code", "Code must be 6 digits"));
    }

    let now = Instant::now();
    {
        let mut codes = state.codes.write().await;
        let Some(entry) = codes.get_mut(&email) else {
            return Err(AuthError::unauthorized("code_not_found", "No active code for this email"));
        };
        if now >= entry.expires_at {
            codes.remove(&email);
            return Err(AuthError::unauthorized("code_expired", "Sign-in code has expired"));
        }
        if entry.attempts >= 5 {
            codes.remove(&email);
            return Err(AuthError::too_many("too_many_attempts", "Too many invalid attempts"));
        }
        if !constant_time_eq(entry.code.as_bytes(), submitted.as_bytes()) {
            entry.attempts += 1;
            return Err(AuthError::unauthorized("invalid_code", "Incorrect sign-in code"));
        }
        codes.remove(&email);
    }

    let session = issue_local_session(&state, email).await;
    Ok(Json(session))
}

pub async fn login(
    State(state): State<AuthState>,
    Json(req): Json<LoginRequest>,
) -> Result<Json<serde_json::Value>, AuthError> {
    let email = normalize_email(&req.email)?;
    if req.password.is_empty() {
        return Err(AuthError::bad_request("missing_password", "Password is required"));
    }
    if !state.is_workspace_domain(&email) {
        return Err(AuthError::forbidden(
            "domain_not_allowed",
            format!("Only @{} addresses may sign in", state.workspace.domain),
        ));
    }

    let (Some(url), Some(key)) = (&state.supabase_url, &state.supabase_anon_key) else {
        return Err(AuthError::service_unavailable("supabase_auth_unconfigured"));
    };

    let endpoint = format!("{}/auth/v1/token?grant_type=password", url.trim_end_matches('/'));
    let resp = state
        .http
        .post(endpoint)
        .header("apikey", key)
        .json(&serde_json::json!({ "email": email, "password": req.password }))
        .send()
        .await
        .map_err(|e| AuthError::upstream(StatusCode::BAD_GATEWAY, e.to_string()))?;

    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let body_text = resp
        .text()
        .await
        .map_err(|e| AuthError::upstream(StatusCode::BAD_GATEWAY, e.to_string()))?;

    if !status.is_success() {
        return Err(AuthError::upstream(status, body_text));
    }

    let mut parsed: serde_json::Value = serde_json::from_str(&body_text)
        .map_err(|e| AuthError::upstream(StatusCode::BAD_GATEWAY, e.to_string()))?;

    if let Some(obj) = parsed.as_object_mut() {
        obj.insert(
            "workspace_user".to_string(),
            serde_json::to_value(build_auth_user(&state, &email)).unwrap_or_default(),
        );
    }

    Ok(Json(parsed))
}

pub async fn me(
    State(state): State<AuthState>,
    headers: HeaderMap,
) -> Result<Json<AuthUser>, AuthError> {
    let token = extract_bearer_token(&headers)?;
    let user = resolve_user_from_token(&state, token).await?;
    Ok(Json(user))
}

pub async fn logout(
    State(state): State<AuthState>,
    headers: HeaderMap,
) -> Result<(StatusCode, &'static str), AuthError> {
    let token = extract_bearer_token(&headers)?;
    state.sessions.write().await.remove(token);
    Ok((StatusCode::OK, "logged_out"))
}

async fn deliver_code(state: &AuthState, email: &str, code: &str) -> Result<(), AuthError> {
    if state.mail_dry_run || state.postmark_token.is_none() {
        tracing::info!(
            workspace = %state.workspace.slug,
            email = %email,
            code = %code,
            "MAIL_DRY_RUN active; sign-in code generated"
        );
        return Ok(());
    }

    let token = state.postmark_token.as_deref().unwrap_or_default();
    let resp = state
        .http
        .post("https://api.postmarkapp.com/email")
        .header("X-Postmark-Server-Token", token)
        .json(&serde_json::json!({
            "From": state.from_email,
            "To": email,
            "Subject": format!("Your {} sign-in code", state.workspace.slug),
            "TextBody": format!("Your Mailroom sign-in code is: {code}\nIt expires in 10 minutes."),
            "MessageStream": "outbound"
        }))
        .send()
        .await
        .map_err(|e| AuthError::upstream(StatusCode::BAD_GATEWAY, e.to_string()))?;

    if !resp.status().is_success() {
        let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        let text = resp.text().await.unwrap_or_default();
        return Err(AuthError::upstream(status, text));
    }

    Ok(())
}

async fn issue_local_session(state: &AuthState, email: String) -> SessionResponse {
    let now = unix_now();
    let expires_at = now + state.session_ttl_secs;
    let token = format!("mr_{}_{}", now, generate_six_digit_code(&email, Instant::now()));
    let user = build_auth_user(state, &email);

    state.sessions.write().await.insert(
        token.clone(),
        SessionRecord {
            user: user.clone(),
            created_at: now,
            expires_at,
        },
    );

    SessionResponse {
        access_token: token,
        token_type: "Bearer",
        expires_in: state.session_ttl_secs,
        user,
    }
}

async fn resolve_user_from_token(state: &AuthState, token: &str) -> Result<AuthUser, AuthError> {
    let now = unix_now();
    if let Some(session) = state.sessions.read().await.get(token).cloned() {
        if session.expires_at > now {
            return Ok(session.user);
        }
    }

    let (Some(url), Some(key)) = (&state.supabase_url, &state.supabase_anon_key) else {
        return Err(AuthError::unauthorized("invalid_token", "Session missing or expired"));
    };

    let endpoint = format!("{}/auth/v1/user", url.trim_end_matches('/'));
    let resp = state
        .http
        .get(endpoint)
        .header("apikey", key)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| AuthError::upstream(StatusCode::BAD_GATEWAY, e.to_string()))?;

    if !resp.status().is_success() {
        return Err(AuthError::unauthorized("invalid_token", "Bearer token rejected"));
    }

    let v: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| AuthError::upstream(StatusCode::BAD_GATEWAY, e.to_string()))?;
    let email = v["email"].as_str().unwrap_or_default().to_ascii_lowercase();
    if email.is_empty() || !state.is_workspace_domain(&email) {
        return Err(AuthError::forbidden("domain_not_allowed", "Account outside workspace domain"));
    }

    let mut user = build_auth_user(state, &email);
    if let Some(id) = v["id"].as_str() {
        user.id = id.to_string();
    }
    Ok(user)
}

fn build_auth_user(state: &AuthState, email: &str) -> AuthUser {
    AuthUser {
        id: format!("usr_{:x}", fnv1a_64(email.as_bytes())),
        email: email.to_string(),
        role: state.resolve_role(email),
        workspace: state.workspace.slug.clone(),
        domain: state.workspace.domain.clone(),
    }
}

fn extract_bearer_token(headers: &HeaderMap) -> Result<&str, AuthError> {
    let raw = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| AuthError::unauthorized("missing_authorization", "Sign in required"))?;
    let token = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| AuthError::unauthorized("invalid_authorization", "Expected Bearer token"))?;
    Ok(token)
}

fn normalize_email(raw: &str) -> Result<String, AuthError> {
    let email = raw.trim().to_ascii_lowercase();
    if !email.contains('@') || email.starts_with('@') || email.ends_with('@') || email.contains(char::is_whitespace) {
        return Err(AuthError::bad_request("invalid_email", "Enter a valid email address"));
    }
    Ok(email)
}

fn generate_six_digit_code(email: &str, now: Instant) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seed = fnv1a_64(email.as_bytes()) ^ (nanos as u64) ^ (now.elapsed().as_nanos() as u64);
    format!("{:06}", seed % 1_000_000)
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    for b in bytes {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}