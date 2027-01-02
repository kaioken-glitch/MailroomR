//! Calls to the sign-in server. HTTPS everywhere; plain HTTP only to this machine.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use ureq::serde_json::Value;

pub const LOCAL: &str = "http://127.0.0.1:8787";
/// Release builds set MAILROOM_DEFAULT_SERVER so testers don't have to type an address.
const DEFAULT: &str = match option_env!("MAILROOM_DEFAULT_SERVER") {
    Some(server) => server,
    None => LOCAL,
};

#[derive(Debug, Clone)]
pub struct Me {
    pub email: String,
    pub mailbox: String,
    pub personal: bool,
    pub workspace: String,
    /// The company's display name; empty for the personal inbox or an older server.
    pub name: String,
    pub role: String,
    /// Invited but the policy is not accepted yet.
    pub pending: bool,
    /// False where the server can't send mail for this workspace.
    pub mail: bool,
}
#[derive(Debug, Clone)]
pub struct Invitation {
    pub company: String,
    pub email: String,
    pub role: String,
    pub invited_by: String,
    pub version: i64,
    pub rules: Vec<String>,
    pub clause: String,
}
#[derive(Debug, Clone)]
pub struct Invite {
    pub email: String,
    pub role: String,
    pub external: bool,
    /// "invited" or "active"; empty when the server doesn't say.
    pub status: String,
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
    /// Empty unless a sealed contract is attached.
    pub contract: String,
}

/// The server without any `/w/name` on the end.
pub fn base(server: &str) -> &str {
    server.split("/w/").next().unwrap_or(server)
}

/// The company part of an address; empty for the personal inbox.
pub fn company(server: &str) -> &str {
    server.split_once("/w/").map_or("", |(_, name)| name)
}

/// The address of a company workspace on the same server. An empty name means the personal inbox.
pub fn at(server: &str, name: &str) -> String {
    let name = name.trim().to_lowercase();
    let base = base(server).trim_end_matches('/');
    if name.is_empty() { base.to_string() } else { format!("{base}/w/{name}") }
}

/// Tidies a server address and refuses anything that would send codes in the clear.
pub fn check(address: &str) -> Result<String, String> {
    let address = address.trim().trim_end_matches('/').to_lowercase();
    let (secure, host) = match (address.strip_prefix("https://"), address.strip_prefix("http://")) {
        (Some(h), _) => (true, h),
        (_, Some(h)) => (false, h),
        _ => return Err("Server address must start with https://".into()),
    };
    let (host, name) = match host.split_once("/w/") {
        Some((host, name)) => (host, Some(name)),
        None => (host, None),
    };
    if name.is_some_and(|n| n.is_empty() || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) {
        return Err("A company name here is letters, numbers and dashes".into());
    }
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

pub(crate) fn request(method: &str, server: &str, path: &str, token: Option<&str>) -> ureq::Request {
    // One shared agent keeps connections open, so requests skip a new TLS handshake.
    static AGENT: std::sync::LazyLock<ureq::Agent> =
        std::sync::LazyLock::new(|| ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_secs(10)).build());
    let req = AGENT.request(method, &format!("{server}{path}"));
    match token {
        Some(t) => req.set("authorization", &format!("Bearer {t}")),
        None => req,
    }
}

pub(crate) fn read(r: Result<ureq::Response, ureq::Error>) -> Result<String, String> {
    match r {
        Ok(res) if res.status() == 200 => res.into_string().map_err(|e| e.to_string()),
        Ok(res) => Err(format!("Unexpected reply from the server ({})", res.status())),
        Err(ureq::Error::Status(_, res)) => Err(res.into_string().unwrap_or_default()),
        Err(e) => Err(format!("Can't reach the server: {e}")),
    }
}

pub(crate) fn json(body: String) -> Result<Value, String> {
    ureq::serde_json::from_str(&body).map_err(|_| "Unexpected reply from the server".into())
}

pub(crate) fn text(v: &Value, key: &str) -> String {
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
            status: text(v, "status"),
        })
        .collect())
}

pub async fn code(server: String, email: String) -> Result<(), String> {
    read(request("POST", &server, "/auth/code", None).send_json(ureq::json!({ "email": email }))).map(|_| ())
}

pub async fn verify(server: String, email: String, code: String) -> Result<(String, Me), String> {
    let token = read(request("POST", &server, "/auth/verify", None).send_json(ureq::json!({ "email": email, "code": code })))?;
    signed_in(&server, token)
}

fn signed_in(server: &str, token: String) -> Result<(String, Me), String> {
    let me = json(read(request("GET", server, "/me", Some(&token)).call())?)?;
    Ok((token, parse_me(&me)))
}

fn parse_me(me: &ureq::serde_json::Value) -> Me {
    Me { email: text(me, "email"), mailbox: text(me, "mailbox"), personal: me["personal"].as_bool().unwrap_or(false), workspace: text(me, "workspace"), name: text(me, "name"), role: text(me, "role"), pending: me["pending"].as_bool().unwrap_or(false), mail: me["mail"].as_bool().unwrap_or(true) }
}

/// A company the signed-in person belongs to, with its own session.
#[derive(Debug, Clone)]
pub struct Opened {
    pub name: String,
    pub token: String,
    pub me: Me,
}

/// Workspaces that have invited this person and are waiting.
pub async fn invitations(server: String, token: String) -> Result<Vec<String>, String> {
    let list = json(read(request("GET", &server, "/invitations", Some(&token)).call())?)?;
    Ok(list.as_array().into_iter().flatten().filter_map(|n| n.as_str().map(str::to_string)).collect())
}

pub async fn workspaces(server: String, token: String) -> Result<Vec<Opened>, String> {
    let list = json(read(request("POST", &server, "/workspaces/open", Some(&token)).call())?)?;
    Ok(list.as_array().into_iter().flatten()
        .map(|w| Opened { name: text(w, "name"), token: text(w, "token"), me: parse_me(&w["me"]) })
        .collect())
}

/// A fresh Google authorisation for signing. The server trades the code and checks the account.
pub async fn google_proof(server: String, email: String) -> Result<crate::agreements::Proof, String> {
    let (done, wait) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = done.send(google_code(&server, "consent%20select_account", &email));
    });
    wait.await.map_err(|_| "Google sign-in stopped".to_string())?
}

/// Opens Google in the browser and waits, off the UI threads, for it to come back.
pub async fn google(server: String) -> Result<(String, Me), String> {
    let (done, wait) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = done.send(google_flow(&server));
    });
    wait.await.map_err(|_| "Google sign-in stopped".to_string())?
}

fn random() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}

fn google_flow(server: &str) -> Result<(String, Me), String> {
    let proof = google_code(server, "select_account", "")?;
    let body = ureq::json!({ "code": proof.code, "verifier": proof.verifier, "redirect_uri": proof.redirect_uri });
    let token = read(request("POST", server, "/auth/google", None).send_json(body))?;
    signed_in(server, token)
}

fn google_code(server: &str, prompt: &str, hint: &str) -> Result<crate::agreements::Proof, String> {
    let client_id = read(request("GET", server, "/auth/google", None).call())?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let redirect = format!("http://127.0.0.1:{}", listener.local_addr().map_err(|e| e.to_string())?.port());
    let (state, verifier) = (random(), random());
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    // Every value here is URL-safe except the redirect address.
    let encoded = redirect.replace(':', "%3A").replace('/', "%2F");
    open_browser(&format!(
        "https://accounts.google.com/o/oauth2/v2/auth?response_type=code&client_id={client_id}&redirect_uri={encoded}\
         &scope=openid%20email&state={state}&code_challenge={challenge}&code_challenge_method=S256&prompt={prompt}{hint}",
        hint = if hint.is_empty() { String::new() } else { format!("&login_hint={}", url::form_urlencoded::byte_serialize(hint.as_bytes()).collect::<String>()) }
    ))?;
    let code = wait_for_code(&listener, &state)?;
    Ok(crate::agreements::Proof { code, verifier, redirect_uri: redirect })
}

pub fn open_browser(url: &str) -> Result<(), String> {
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    };
    Command::new(program).args(args).arg(url).spawn().map(|_| ()).map_err(|e| format!("Couldn't open the browser: {e}"))
}

/// The `code` from a request line like `GET /?state=..&code=.. HTTP/1.1`, if the state is ours.
fn code_from(line: &str, state: &str) -> Option<String> {
    let query = line.split_whitespace().nth(1)?.split_once('?')?.1;
    let get = |key: &str| query.split('&').find_map(|p| p.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v));
    (get("state")? == state).then_some(())?;
    Some(get("code")?.replace("%2F", "/").replace("%2f", "/"))
}

fn wait_for_code(listener: &TcpListener, state: &str) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let until = Instant::now() + Duration::from_secs(120);
    while Instant::now() < until {
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut line = String::new();
        let _ = BufReader::new(&stream).read_line(&mut line);
        let code = code_from(&line, state);
        let page = if code.is_some() { "Return to Mailroom. You can close this tab." } else { "Sign-in was not completed." };
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
        if let Some(code) = code {
            return Ok(code);
        }
    }
    Err("Google sign-in timed out".into())
}

pub async fn invitation(server: String, token: String) -> Result<Invitation, String> {
    let v = json(read(request("GET", &server, "/invitation", Some(&token)).call())?)?;
    Ok(Invitation {
        company: text(&v, "company"),
        email: text(&v, "email"),
        role: text(&v, "role"),
        invited_by: text(&v, "invited_by"),
        version: v["version"].as_i64().unwrap_or(0),
        rules: v["rules"].as_array().map(|r| r.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        clause: text(&v, "clause"),
    })
}

pub async fn accept(server: String, token: String, version: i64) -> Result<(), String> {
    read(request("POST", &server, "/invitation/accept", Some(&token)).send_json(ureq::json!({ "version": version }))).map(|_| ())
}

/// Asks who each saved session belongs to.
pub async fn restore(saved: crate::session::Saved) -> crate::session::Reply {
    // All at once, off the UI threads, so the wait is one request long and the startup screen keeps moving.
    let (done, wait) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let replies = std::thread::scope(|scope| {
            let asks: Vec<_> = saved.into_iter().map(|(server, token)| scope.spawn(move || {
                let result = signed_in(&server, token.clone()).map(|(_, me)| me);
                (server, token, result)
            })).collect();
            asks.into_iter().filter_map(|a| a.join().ok()).collect()
        });
        let _ = done.send(replies);
    });
    wait.await.unwrap_or_default()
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

#[derive(Debug, Clone)]
pub struct Post {
    /// 0 from a server without message actions.
    pub id: i64,
    pub edited: bool,
    pub deleted: bool,
    /// Emoji, how many, and whether one is mine.
    pub reactions: Vec<(String, i64, bool)>,
    pub sender: String,
    pub body: String,
    pub time: String,
}

#[derive(Debug, Clone)]
pub struct Group {
    pub id: i64,
    pub name: String,
    pub broadcast: bool,
    pub admin: bool,
    pub members: Vec<String>,
    pub posts: Vec<Post>,
}

pub async fn groups(server: String, token: String) -> Result<Vec<Group>, String> {
    let all = json(read(request("GET", &server, "/groups", Some(&token)).call())?)?;
    let items = |v: &ureq::serde_json::Value| v.as_array().cloned().unwrap_or_default();
    Ok(items(&all)
        .iter()
        .map(|g| Group {
            id: g["id"].as_i64().unwrap_or(0),
            name: text(g, "name"),
            broadcast: g["broadcast"].as_bool().unwrap_or(false),
            admin: g["admin"].as_bool().unwrap_or(false),
            members: items(&g["members"]).iter().filter_map(|m| m.as_str().map(str::to_string)).collect(),
            posts: items(&g["posts"]).iter().map(|p| Post {
                id: p["id"].as_i64().unwrap_or(0),
                edited: p["edited"].as_bool().unwrap_or(false),
                deleted: p["deleted"].as_bool().unwrap_or(false),
                reactions: items(&p["reactions"]).iter()
                    .map(|r| (text(r, "emoji"), r["count"].as_i64().unwrap_or(0), r["mine"].as_bool().unwrap_or(false)))
                    .collect(),
                sender: text(p, "sender"), body: text(p, "body"), time: text(p, "time") }).collect(),
        })
        .collect())
}

/// Who can be picked for a new chat.
pub async fn people(server: String, token: String) -> Result<Vec<String>, String> {
    let all = json(read(request("GET", &server, "/people", Some(&token)).call())?)?;
    Ok(all.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default())
}

pub async fn create_group(server: String, token: String, name: String, members: Vec<String>, broadcast: bool) -> Result<i64, String> {
    let body = ureq::json!({ "name": name, "members": members, "broadcast": broadcast });
    let id = read(request("POST", &server, "/groups", Some(&token)).send_json(body))?;
    id.trim().parse().map_err(|_| "Unexpected reply from the server".to_string())
}

pub async fn post_message(server: String, token: String, group: i64, body: String) -> Result<(), String> {
    let path = format!("/groups/{group}/messages");
    read(request("POST", &server, &path, Some(&token)).send_json(ureq::json!({ "body": body }))).map(|_| ())
}

/// Edit ("PATCH"), unsend ("DELETE") or react ("POST" to /reactions).
pub async fn message_action(server: String, token: String, method: &'static str, path: String, body: ureq::serde_json::Value) -> Result<(), String> {
    read(request(method, &server, &path, Some(&token)).send_json(body)).map(|_| ())
}

#[derive(Debug, Clone, Default)]
pub struct Access {
    pub add: bool,
    pub delete: bool,
    pub removable: Vec<String>,
    pub titles: Vec<(String, String)>,
}

pub async fn access(server: String, token: String, group: i64) -> Result<Access, String> {
    let v = json(read(request("GET", &server, &format!("/groups/{group}/access"), Some(&token)).call())?)?;
    let items = |k: &str| v[k].as_array().cloned().unwrap_or_default();
    Ok(Access {
        add: v["add"].as_bool().unwrap_or(false),
        delete: v["delete"].as_bool().unwrap_or(false),
        removable: items("removable").iter().filter_map(|m| m.as_str().map(str::to_string)).collect(),
        titles: items("titles").iter().filter_map(|p| Some((p[0].as_str()?.to_string(), p[1].as_str()?.to_string()))).collect(),
    })
}

#[derive(Debug, Clone)]
pub struct Seen {
    pub mailbox: String,
    pub state: String,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: i64,
    pub parent: i64,
    pub name: String,
    pub link: String,
    pub by: String,
    pub time: String,
}

fn rows(body: String) -> Result<Vec<Value>, String> {
    Ok(json(body)?.as_array().cloned().unwrap_or_default())
}

pub async fn presence(server: String, token: String, group: i64, here: bool, status: &'static str, typing: bool) -> Result<Vec<Seen>, String> {
    let path = format!("/groups/{group}/presence");
    let beat = ureq::json!({ "here": here, "status": status, "typing": typing });
    let all = rows(read(request("POST", &server, &path, Some(&token)).send_json(beat))?)?;
    Ok(all.iter().map(|s| Seen { mailbox: text(s, "mailbox"), state: text(s, "state") }).collect())
}

pub async fn folders(server: String, token: String, group: i64) -> Result<Vec<Item>, String> {
    let path = format!("/groups/{group}/folders");
    let all = rows(read(request("GET", &server, &path, Some(&token)).call())?)?;
    let number = |v: &Value, key: &str| v[key].as_i64().unwrap_or(0);
    Ok(all
        .iter()
        .map(|i| Item { id: number(i, "id"), parent: number(i, "parent"), name: text(i, "name"), link: text(i, "link"), by: text(i, "by"), time: text(i, "time") })
        .collect())
}

pub async fn add_item(server: String, token: String, group: i64, parent: i64, name: String, link: String) -> Result<(), String> {
    let path = format!("/groups/{group}/folders");
    let body = ureq::json!({ "parent": parent, "name": name, "link": link });
    read(request("POST", &server, &path, Some(&token)).send_json(body)).map(|_| ())
}

pub async fn remove_item(server: String, token: String, group: i64, item: i64) -> Result<(), String> {
    let path = format!("/groups/{group}/folders/{item}");
    read(request("DELETE", &server, &path, Some(&token)).call()).map(|_| ())
}

pub async fn send(server: String, token: String, to: String, subject: String, body: String) -> Result<(), String> {
    let message = ureq::json!({ "to": to.trim(), "subject": subject, "body": body });
    match request("POST", &server, "/send", Some(&token)).send_json(message) {
        Err(ureq::Error::Status(code, res)) => Err(send_error(code, res.into_string().unwrap_or_default())),
        other => read(other).map(|_| ()),
    }
}

pub async fn send_contract(server: String, token: String, to: String, subject: String, body: String, role: String, consent: bool, pdf: Vec<u8>) -> Result<(), String> {
    let mut data = ureq::json!({ "to": to.trim(), "subject": subject, "body": body, "signer_role": role, "consent": consent }).to_string().into_bytes();
    data.push(b'\n');
    data.extend(pdf);
    match request("POST", &server, "/contracts", Some(&token)).send_bytes(&data) {
        Err(ureq::Error::Status(code, res)) => Err(send_error(code, res.into_string().unwrap_or_default())),
        other => read(other).map(|_| ()),
    }
}

/// Saves the sealed PDF to the Downloads folder and returns where it went.
pub async fn download(server: String, token: String, id: String) -> Result<String, String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("That contract number isn't valid".into());
    }
    let res = request("GET", &server, &format!("/contracts/{id}/file"), Some(&token)).call().map_err(|_| "Couldn't download the contract")?;
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).ok_or("No home folder found")?;
    let path = std::path::Path::new(&home).join("Downloads").join(format!("{id}.pdf"));
    let mut file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    std::io::copy(&mut res.into_reader(), &mut file).map_err(|e| e.to_string())?;
    Ok(format!("Saved to {}", path.display()))
}

/// Never empty, so a refused send is always visible.
fn send_error(code: u16, body: String) -> String {
    let body = body.trim();
    match code {
        401 => "Your session ended. Sign in again, then resend.".into(),
        _ if body.is_empty() || body.starts_with('<') => format!("The server couldn't send the message (error {code})"),
        _ => body.chars().take(200).collect(),
    }
}

pub async fn threads(server: String, token: String) -> Result<Vec<Thread>, String> {
    list_threads(&server, &token, "/threads")
}

pub async fn sent(server: String, token: String) -> Result<Vec<Thread>, String> {
    list_threads(&server, &token, "/sent")
}

fn list_threads(server: &str, token: &str, path: &str) -> Result<Vec<Thread>, String> {
    let body = read(request("GET", server, path, Some(token)).call())?;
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
            contract: text(&v, "contract"),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn google_callback_must_match_state() {
        assert_eq!(super::code_from("GET /?state=abc&code=4%2F0x HTTP/1.1", "abc").as_deref(), Some("4/0x"));
        assert!(super::code_from("GET /?state=zzz&code=1 HTTP/1.1", "abc").is_none());
        assert!(super::code_from("GET /favicon.ico HTTP/1.1", "abc").is_none());
    }

    #[test]
    fn only_https_leaves_this_machine() {
        for ok in ["https://acme.example.com/", "http://127.0.0.1:8787", "http://localhost", "https://10.0.0.5:8443", "https://a.com/w/team-1"] {
            assert!(super::check(ok).is_ok(), "{ok}");
        }
        for bad in ["http://10.0.0.5:8787", "http://localhost.evil.com", "http://127.0.0.1@evil.com", "acme.example.com", "https://a.com/x", "https://a.com/w/", "https://a.com/w/a/b"] {
            assert!(super::check(bad).is_err(), "{bad}");
        }
    }
}
#[derive(Debug, Clone, Default)]
pub struct Report { pub period: String, pub template: String, pub metrics: Vec<String>, pub recipient: String }

pub async fn report(server: String, token: String) -> Result<Report, String> {
    let v = json(read(request("GET", &server, "/reports/quarter", Some(&token)).call())?)?;
    let text = |x: &Value| x.as_str().unwrap_or_default().to_string();
    let c = &v["choice"];
    Ok(Report { period: text(&v["period"]), template: text(&c["template"]), recipient: text(&c["recipient"]),
        metrics: c["metrics"].as_array().map(|a| a.iter().map(text).collect()).unwrap_or_default() })
}

pub async fn save_report(server: String, token: String, template: String, metrics: Vec<String>, recipient: String) -> Result<(), String> {
    let body = ureq::json!({ "template": template, "metrics": metrics, "recipient": recipient });
    read(request("PUT", &server, "/reports/quarter", Some(&token)).send_json(body)).map(|_| ())
}

#[derive(Debug, Clone)]
pub struct Plan { pub price_kes: i64, pub members: i64, pub paid_until: i64 }

pub async fn plan(server: String, token: String) -> Result<Plan, String> {
    let v = json(read(request("GET", &server, "/billing", Some(&token)).call())?)?;
    let number = |name: &str| v[name].as_i64().ok_or_else(|| "Unexpected reply from the server".to_string());
    Ok(Plan { price_kes: number("price_kes")?, members: number("members")?, paid_until: number("paid_until")? })
}

pub async fn checkout(server: String, token: String, months: i64) -> Result<String, String> {
    let url = read(request("POST", &server, "/billing/checkout", Some(&token)).send_json(ureq::json!({ "months": months })))?;
    Ok(url.trim().to_string())
}
