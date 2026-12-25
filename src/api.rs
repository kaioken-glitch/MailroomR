//! Calls to the sign-in server. HTTPS everywhere; plain HTTP only to this machine.
use std::path::PathBuf;
use ureq::serde_json::Value;

pub const LOCAL: &str = "http://127.0.0.1:8787";
/// Release builds set MAILROOM_DEFAULT_SERVER so testers don't have to type an address.
const DEFAULT: &str = match option_env!("MAILROOM_DEFAULT_SERVER") {
    Some(server) => server,
    None => LOCAL,
};

#[derive(Debug, Clone)]
pub struct Me {
    pub workspace: String,
    pub role: String,
}
#[derive(Debug, Clone)]
pub struct Invite {
    pub email: String,
    pub role: String,
    pub external: bool,
}
#[derive(Debug, Clone)]
pub struct Thread {
    pub id: i64,
    pub from: String,
    pub company: String,
    pub subject: String,
    pub body: String,
    pub time: String,
    pub unread: bool,
    pub verified: bool,
}

/// Tidies a server address and refuses anything that would send codes in the clear.
pub fn check(address: &str) -> Result<String, String> {
    let address = address.trim().trim_end_matches('/').to_lowercase();
    let (secure, host) = match (address.strip_prefix("https://"), address.strip_prefix("http://")) {
        (Some(h), _) => (true, h),
        (_, Some(h)) => (false, h),
        _ => return Err("Server address must start with https://".into()),
    };
    if host.is_empty() || host.contains(['/', '@', '?', '#', ' ']) {
        return Err("Enter just the server, like https://acme.example.com".into());
    }
    let local = ["127.0.0.1", "localhost", "[::1]"]
        .iter()
        .any(|l| host.strip_prefix(l).is_some_and(|rest| rest.is_empty() || rest.starts_with(':')));
    if !secure && !local {
        return Err("Use https://. Plain http is only for this computer.".into());
    }
    Ok(address)
}

fn file() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("Mailroom").join("server.txt"))
}

/// MAILROOM_SERVER wins, then the saved setting, then the built-in default.
pub fn load() -> String {
    std::env::var("MAILROOM_SERVER")
        .ok()
        .or_else(|| file().and_then(|f| std::fs::read_to_string(f).ok()))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT.into())
}

pub fn save(server: &str) {
    if let Some(f) = file() {
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(f, server);
    }
}

fn request(method: &str, server: &str, path: &str, token: Option<&str>) -> ureq::Request {
    let agent = ureq::AgentBuilder::new().redirects(0).timeout(std::time::Duration::from_secs(10)).build();
    let req = agent.request(method, &format!("{server}{path}"));
    match token {
        Some(t) => req.set("authorization", &format!("Bearer {t}")),
        None => req,
    }
}

fn read(r: Result<ureq::Response, ureq::Error>) -> Result<String, String> {
    match r {
        Ok(res) if res.status() == 200 => res.into_string().map_err(|e| e.to_string()),
        Ok(res) => Err(format!("Unexpected reply from the server ({})", res.status())),
        Err(ureq::Error::Status(_, res)) => Err(res.into_string().unwrap_or_default()),
        Err(e) => Err(format!("Can't reach the server: {e}")),
    }
}

fn json(body: String) -> Result<Value, String> {
    ureq::serde_json::from_str(&body).map_err(|_| "Unexpected reply from the server".into())
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

fn invite_list(body: String) -> Result<Vec<Invite>, String> {
    Ok(json(body)?
        .as_array()
        .ok_or("Unexpected reply from the server")?
        .iter()
        .map(|v| Invite {
            email: text(v, "email"),
            role: text(v, "role"),
            external: v["external"].as_bool().unwrap_or(true),
        })
        .collect())
}

pub async fn code(server: String, email: String) -> Result<(), String> {
    read(request("POST", &server, "/auth/code", None).send_json(ureq::json!({ "email": email }))).map(|_| ())
}

pub async fn verify(server: String, email: String, code: String) -> Result<(String, Me), String> {
    let token = read(request("POST", &server, "/auth/verify", None).send_json(ureq::json!({ "email": email, "code": code })))?;
    let me = json(read(request("GET", &server, "/me", Some(&token)).call())?)?;
    Ok((token, Me { workspace: text(&me, "workspace"), role: text(&me, "role") }))
}

pub async fn logout(server: String, token: String) {
    let _ = request("POST", &server, "/auth/logout", Some(&token)).call();
}

pub async fn invites(server: String, token: String) -> Result<Vec<Invite>, String> {
    invite_list(read(request("GET", &server, "/invites", Some(&token)).call())?)
}

pub async fn invite(server: String, token: String, email: String, role: &'static str) -> Result<Vec<Invite>, String> {
    invite_list(
        read(request("POST", &server, "/invites", Some(&token)).send_json(ureq::json!({ "email": email, "role": role })))?,
    )
}

pub async fn revoke(server: String, token: String, email: String) -> Result<Vec<Invite>, String> {
    invite_list(read(request("POST", &server, "/invites/revoke", Some(&token)).send_json(ureq::json!({ "email": email })))?)
}

pub async fn threads(server: String, token: String) -> Result<Vec<Thread>, String> {
    let body = read(request("GET", &server, "/threads", Some(&token)).call())?;
    let arr = json(body)?.as_array().ok_or("Unexpected reply from the server")?.clone();
    Ok(arr
        .into_iter()
        .map(|v| Thread {
            id: v["id"].as_i64().unwrap_or_default(),
            from: text(&v, "from"),
            company: text(&v, "company"),
            subject: text(&v, "subject"),
            body: text(&v, "body"),
            time: text(&v, "time"),
            unread: v["unread"].as_bool().unwrap_or(false),
            verified: v["verified"].as_bool().unwrap_or(false),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_https_leaves_this_machine() {
        for ok in ["https://acme.example.com/", "http://127.0.0.1:8787", "http://localhost", "https://10.0.0.5:8443"] {
            assert!(super::check(ok).is_ok(), "{ok}");
        }
        for bad in ["http://10.0.0.5:8787", "http://localhost.evil.com", "http://127.0.0.1@evil.com", "acme.example.com", "https://a.com/x"] {
            assert!(super::check(bad).is_err(), "{bad}");
        }
    }
}