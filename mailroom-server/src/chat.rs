//! Group chat. Only members can read a group; in a broadcast group only its admin can post.
use super::{
    broken, config::{domain_of, normalize, Workspace}, personal, recent, record, session, workspace, Me, Reply, Shared,
};
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

const MAX_MEMBERS: usize = 50;
const POSTS_SHOWN: i64 = 100;
const POSTS_PER_DAY: i64 = 500;

#[derive(Serialize)]
pub struct Post { pub id: i64, pub sender: String, pub body: String, pub time: String }

#[derive(Serialize)]
pub struct Group { pub id: i64, pub name: String, pub broadcast: bool, pub admin: bool, pub members: Vec<String>, pub posts: Vec<Post> }

#[derive(Deserialize)]
pub struct NewGroup { pub name: String, pub members: Vec<String>, pub broadcast: bool }

#[derive(Deserialize)]
pub struct NewPost { pub body: String }

/// Chat is for people with an address here. Outside members of a company workspace have none.
fn insider(w: &Workspace, me: &Me) -> Reply<()> {
    if domain_of(&me.mailbox) != w.domain {
        return Err((StatusCode::FORBIDDEN, "Chat is for addresses on this server"));
    }
    Ok(())
}

pub fn create(db: &Connection, w: &Workspace, me: &Me, new: NewGroup) -> Reply<i64> {
    insider(w, me)?;
    let mut members = vec![me.mailbox.clone()];
    for raw in &new.members {
        let address = normalize(raw).filter(|a| domain_of(a) == w.domain);
        let Some(address) = address else { return Err((StatusCode::BAD_REQUEST, "Members need addresses on this server")) };
        // Company workspaces have no mailbox table entries, so any company address is accepted there.
        if w.personal && !personal::exists(db, w, &address).map_err(broken)? {
            return Err((StatusCode::NOT_FOUND, "Someone on that list hasn't signed in to Mailroom yet"));
        }
        if !members.contains(&address) {
            members.push(address);
        }
    }
    if members.len() < 2 || members.len() > MAX_MEMBERS {
        return Err((StatusCode::BAD_REQUEST, "A chat needs 2 to 50 people"));
    }
    let name: String = new.name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
    if name.is_empty() && (members.len() > 2 || new.broadcast) {
        return Err((StatusCode::BAD_REQUEST, "Give the group a name"));
    }
    db.execute(
        "INSERT INTO chat_groups(workspace, name, broadcast) VALUES (?1,?2,?3)",
        params![w.slug, name, new.broadcast],
    )
    .map_err(broken)?;
    let id = db.last_insert_rowid();
    for member in &members {
        db.execute("INSERT INTO chat_members VALUES (?1,?2,?3)", params![id, member, *member == me.mailbox])
            .map_err(broken)?;
    }
    Ok(id)
}

/// Every group the person belongs to, newest activity first.
pub fn list(db: &Connection, w: &Workspace, me: &Me) -> Reply<Vec<Group>> {
    insider(w, me)?;
    let mut q = db
        .prepare(
            "SELECT g.id, g.name, g.broadcast, m.admin FROM chat_groups g JOIN chat_members m ON m.group_id=g.id
             WHERE g.workspace=?1 AND m.mailbox=?2
             ORDER BY (SELECT IFNULL(MAX(id),0) FROM chat_posts WHERE group_id=g.id) DESC, g.id DESC",
        )
        .map_err(broken)?;
    let mut groups = q
        .query_map([&w.slug, &me.mailbox], |r| {
            Ok(Group { id: r.get(0)?, name: r.get(1)?, broadcast: r.get(2)?, admin: r.get(3)?, members: Vec::new(), posts: Vec::new() })
        })
        .map_err(broken)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(broken)?;
    let mut members = db.prepare("SELECT mailbox FROM chat_members WHERE group_id=?1 ORDER BY mailbox").map_err(broken)?;
    let mut posts = db
        .prepare(
            "SELECT id, sender, body, sent_at FROM
             (SELECT * FROM chat_posts WHERE group_id=?1 ORDER BY id DESC LIMIT ?2) ORDER BY id",
        )
        .map_err(broken)?;
    for g in &mut groups {
        g.members = members.query_map([g.id], |r| r.get(0)).map_err(broken)?.collect::<rusqlite::Result<_>>().map_err(broken)?;
        g.posts = posts
            .query_map([g.id, POSTS_SHOWN], |r| Ok(Post { id: r.get(0)?, sender: r.get(1)?, body: r.get(2)?, time: r.get(3)? }))
            .map_err(broken)?
            .collect::<rusqlite::Result<_>>()
            .map_err(broken)?;
    }
    Ok(groups)
}

pub fn post(db: &Connection, w: &Workspace, me: &Me, group: i64, body: &str) -> Reply<()> {
    insider(w, me)?;
    let found: Option<(bool, bool)> = db
        .query_row(
            "SELECT g.broadcast, m.admin FROM chat_groups g JOIN chat_members m ON m.group_id=g.id
             WHERE g.id=?1 AND g.workspace=?2 AND m.mailbox=?3",
            params![group, w.slug, me.mailbox],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(broken)?;
    // Not a member looks the same as no such group.
    let (broadcast, admin) = found.ok_or((StatusCode::NOT_FOUND, "No such chat"))?;
    if broadcast && !admin {
        return Err((StatusCode::FORBIDDEN, "Only the admin can post in a broadcast group"));
    }
    let body = body.trim();
    if body.is_empty() || body.chars().count() > 4000 {
        return Err((StatusCode::BAD_REQUEST, "Write up to 4,000 characters"));
    }
    if recent(db, &w.slug, Some(&me.email), "chat")? >= POSTS_PER_DAY {
        return Err((StatusCode::TOO_MANY_REQUESTS, "Daily message limit reached"));
    }
    record(db, &w.slug, &me.email, "chat")?;
    db.execute(
        "INSERT INTO chat_posts(group_id, sender, body, sent_at) VALUES (?1,?2,?3,strftime('%Y-%m-%d %H:%M UTC','now'))",
        params![group, me.mailbox, body],
    )
    .map_err(broken)?;
    Ok(())
}

pub async fn get_groups(State(app): Shared, h: HeaderMap) -> Reply<Json<Vec<Group>>> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    Ok(Json(list(&db, w, &me)?))
}

pub async fn post_group(State(app): Shared, h: HeaderMap, Json(new): Json<NewGroup>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    Ok(create(&db, w, &me, new)?.to_string())
}

pub async fn post_message(State(app): Shared, h: HeaderMap, Path(id): Path<i64>, Json(new): Json<NewPost>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    post(&db, w, &me, id, &new.body)?;
    Ok("sent".into())
}
