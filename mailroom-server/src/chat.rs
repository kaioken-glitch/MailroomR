//! Group chat. Only members can read a group; in a broadcast group only its admin can post.
use super::{
    broken, config::{normalize, Workspace}, personal, recent, record, role, session, workspace, Me, Reply, Shared,
};
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, Json};
use crate::{db::Connection, params};
use serde::{Deserialize, Serialize};

const MAX_MEMBERS: usize = 50;
const POSTS_SHOWN: i64 = 100;
const POSTS_PER_DAY: i64 = 500;

#[derive(Serialize)]
pub struct Post { pub id: i64, pub sender: String, pub body: String, pub time: String, pub edited: bool, pub deleted: bool, pub reactions: Vec<Reaction> }

#[derive(Serialize)]
pub struct Reaction { pub emoji: String, pub count: i64, pub mine: bool }

#[derive(Deserialize)]
pub struct NewReaction { pub emoji: String }

pub const REACTIONS: [&str; 4] = ["👍", "❤️", "😂", "🎉"];

/// Groups this person belongs to here. $1 is the workspace, $2 the mailbox.
const MINE: &str = "SELECT m.group_id FROM chat_members m JOIN chat_groups g ON g.id=m.group_id WHERE g.workspace=$1 AND m.mailbox=$2";

#[derive(Serialize)]
pub struct Group { pub id: i64, pub name: String, pub broadcast: bool, pub admin: bool, pub members: Vec<String>, pub posts: Vec<Post> }

#[derive(Deserialize)]
pub struct NewGroup { pub name: String, pub members: Vec<String>, pub broadcast: bool }

#[derive(Deserialize)]
pub struct NewPost { pub body: String }

/// Chat is for people with an address here. Outside members of a company workspace have none.
fn insider(w: &Workspace, me: &Me) -> Reply<()> {
    if !w.is_company(&me.mailbox) {
        return Err((StatusCode::FORBIDDEN, "Chat is for addresses on this server"));
    }
    Ok(())
}

pub fn create(db: &Connection, w: &Workspace, me: &Me, new: NewGroup) -> Reply<i64> {
    insider(w, me)?;
    let mut members = vec![me.mailbox.clone()];
    for raw in &new.members {
        let address = normalize(raw).filter(|a| w.is_company(a));
        let Some(address) = address else { return Err((StatusCode::BAD_REQUEST, "Members need addresses on this server")) };
        // Company-domain sign-in has no mailbox table entries, so any company address is accepted there.
        if w.company_addresses() && !super::agreements::member(db, w, &address)? {
            return Err((StatusCode::NOT_FOUND, "Nobody who has joined has that address"));
        }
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
    let id = db.one(
        "INSERT INTO chat_groups(workspace, name, broadcast) VALUES ($1,$2,$3) RETURNING id",
        params![w.slug, name, new.broadcast],
    )
    .map_err(broken)?;
    for member in &members {
        db.execute("INSERT INTO chat_members VALUES ($1,$2,$3)", params![id, member, *member == me.mailbox])
            .map_err(broken)?;
    }
    Ok(id)
}

/// Colleagues who have joined, for picking chat members. A personal workspace keeps its
/// accounts private from each other, so it lists nobody.
pub fn people(db: &Connection, w: &Workspace, me: &Me) -> Reply<Vec<String>> {
    insider(w, me)?;
    if w.personal {
        return Ok(Vec::new());
    }
    let sql = match w.company_addresses() {
        true => "SELECT b.handle || '@' || $2::text AS address FROM memberships m
                 JOIN mailboxes b ON b.workspace=m.company AND b.email=m.email
                 WHERE m.company=$1 AND m.status='active' ORDER BY address",
        false => "SELECT email FROM memberships WHERE company=$1 AND status='active' AND $2::text IS NOT NULL ORDER BY email",
    };
    db.query(sql, params![w.slug, w.domain], |r| r.get(0)).map_err(broken)
}

pub async fn get_people(State(app): Shared, h: HeaderMap) -> Reply<Json<Vec<String>>> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    people(&db, w, &me).map(Json)
}

/// Every group the person belongs to, newest activity first.
pub fn list(db: &Connection, w: &Workspace, me: &Me) -> Reply<Vec<Group>> {
    insider(w, me)?;
    let mut groups = db
        .query(
            "SELECT g.id, g.name, g.broadcast, m.admin FROM chat_groups g JOIN chat_members m ON m.group_id=g.id
             WHERE g.workspace=$1 AND m.mailbox=$2
             ORDER BY (SELECT COALESCE(MAX(id),0) FROM chat_posts WHERE group_id=g.id) DESC, g.id DESC",
            params![w.slug, me.mailbox],
            |r| Ok(Group { id: r.get(0)?, name: r.get(1)?, broadcast: r.get(2)?, admin: r.get(3)?, members: Vec::new(), posts: Vec::new() }),
        )
        .map_err(broken)?;
    // A fixed number of queries however many chats there are: each one is a database round trip.
    let members: Vec<(i64, String)> = db
        .query(&format!("SELECT group_id, mailbox FROM chat_members WHERE group_id IN ({MINE}) ORDER BY mailbox"),
            params![w.slug, me.mailbox], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(broken)?;
    let posts: Vec<(i64, Post)> = db
        .query(&format!("SELECT group_id, id, sender, body, sent_at, COALESCE(edited,0), COALESCE(deleted,0) FROM
                 (SELECT p.*, row_number() OVER (PARTITION BY group_id ORDER BY id DESC) AS n FROM chat_posts p
                  WHERE COALESCE(deleted,0)=0 AND group_id IN ({MINE})) AS latest WHERE n <= $3 ORDER BY id"),
            params![w.slug, me.mailbox, POSTS_SHOWN],
            |r| Ok((r.get(0)?, Post { id: r.get(1)?, sender: r.get(2)?, body: r.get(3)?, time: r.get(4)?, edited: r.get(5)?, deleted: r.get(6)?, reactions: Vec::new() })))
        .map_err(broken)?;
    let reactions: Vec<(i64, Reaction)> = db
        .query(&format!("SELECT r.post_id, r.emoji, COUNT(*), MAX(CASE WHEN r.mailbox=$2 THEN 1 ELSE 0 END)::bigint
                 FROM chat_reactions r JOIN chat_posts p ON p.id=r.post_id WHERE p.group_id IN ({MINE})
                 GROUP BY r.post_id, r.emoji ORDER BY r.post_id, r.emoji"),
            params![w.slug, me.mailbox],
            |r| Ok((r.get(0)?, Reaction { emoji: r.get(1)?, count: r.get(2)?, mine: r.get(3)? })))
        .map_err(broken)?;
    for g in &mut groups {
        g.members = members.iter().filter(|m| m.0 == g.id).map(|m| m.1.clone()).collect();
    }
    let mut by_post: std::collections::HashMap<i64, Vec<Reaction>> = Default::default();
    for (post, reaction) in reactions {
        by_post.entry(post).or_default().push(reaction);
    }
    for (group, mut post) in posts {
        post.reactions = by_post.remove(&post.id).unwrap_or_default();
        if let Some(g) = groups.iter_mut().find(|g| g.id == group) {
            g.posts.push(post);
        }
    }
    Ok(groups)
}

/// The sender of a message that is still there, if this person can read it.
fn sender_of(db: &Connection, w: &Workspace, me: &Me, group: i64, post: i64) -> Reply<String> {
    insider(w, me)?;
    db.find(&format!("SELECT sender FROM chat_posts WHERE group_id=$3 AND id=$4 AND COALESCE(deleted,0)=0 AND group_id IN ({MINE})"),
        params![w.slug, me.mailbox, group, post], |r| r.get(0))
        .map_err(broken)?
        .ok_or((StatusCode::NOT_FOUND, "No such message"))
}

fn own(db: &Connection, w: &Workspace, me: &Me, group: i64, post: i64) -> Reply<()> {
    if sender_of(db, w, me, group, post)? != me.mailbox {
        return Err((StatusCode::FORBIDDEN, "You can only change your own messages"));
    }
    Ok(())
}

pub fn edit(db: &Connection, w: &Workspace, me: &Me, group: i64, post: i64, body: &str) -> Reply<()> {
    own(db, w, me, group, post)?;
    let body = body.trim();
    if body.is_empty() || body.chars().count() > 4000 {
        return Err((StatusCode::BAD_REQUEST, "Write up to 4,000 characters"));
    }
    db.execute("UPDATE chat_posts SET body=$1, edited=1 WHERE id=$2", params![body, post]).map_err(broken)?;
    Ok(())
}

/// Unsend: the message and its reactions are removed for everyone.
pub fn unsend(db: &Connection, w: &Workspace, me: &Me, group: i64, post: i64) -> Reply<()> {
    own(db, w, me, group, post)?;
    db.execute("DELETE FROM chat_posts WHERE id=$1", params![post]).map_err(broken)?;
    db.execute("DELETE FROM chat_reactions WHERE post_id=$1", params![post]).map_err(broken)?;
    Ok(())
}

/// Adds the reaction, or removes it if this person already gave it.
pub fn react(db: &Connection, w: &Workspace, me: &Me, group: i64, post: i64, emoji: &str) -> Reply<()> {
    sender_of(db, w, me, group, post)?;
    if !REACTIONS.contains(&emoji) {
        return Err((StatusCode::BAD_REQUEST, "Unknown reaction"));
    }
    let had: Option<i64> = db
        .find("DELETE FROM chat_reactions WHERE post_id=$1 AND mailbox=$2 AND emoji=$3 RETURNING post_id", params![post, me.mailbox, emoji], |r| r.get(0))
        .map_err(broken)?;
    if had.is_none() {
        db.execute("INSERT INTO chat_reactions VALUES ($1,$2,$3) ON CONFLICT DO NOTHING", params![post, me.mailbox, emoji]).map_err(broken)?;
    }
    Ok(())
}

pub fn post(db: &Connection, w: &Workspace, me: &Me, group: i64, body: &str) -> Reply<()> {
    insider(w, me)?;
    let found: Option<(bool, bool)> = db
        .find("SELECT g.broadcast, m.admin FROM chat_groups g JOIN chat_members m ON m.group_id=g.id
             WHERE g.id=$1 AND g.workspace=$2 AND m.mailbox=$3", params![group, w.slug, me.mailbox], |r| Ok((r.get(0)?, r.get(1)?)),)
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
        "INSERT INTO chat_posts(group_id, sender, body, sent_at) VALUES ($1,$2,$3,to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI \"UTC\"'))",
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

pub async fn patch_message(State(app): Shared, h: HeaderMap, Path((id, post)): Path<(i64, i64)>, Json(new): Json<NewPost>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    edit(&db, w, &me, id, post, &new.body)?;
    Ok("done".into())
}

pub async fn delete_message(State(app): Shared, h: HeaderMap, Path((id, post)): Path<(i64, i64)>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    unsend(&db, w, &me, id, post)?;
    Ok("done".into())
}

pub async fn post_reaction(State(app): Shared, h: HeaderMap, Path((id, post)): Path<(i64, i64)>, Json(new): Json<NewReaction>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    react(&db, w, &me, id, post, &new.emoji)?;
    Ok("done".into())
}

#[derive(Deserialize)]
pub struct Member { pub address: String }

/// The group's name and whether this person runs it. Outsiders learn nothing.
fn membership(db: &Connection, w: &Workspace, me: &Me, group: i64) -> Reply<(String, bool)> {
    insider(w, me)?;
    db.find("SELECT g.name, m.admin FROM chat_groups g JOIN chat_members m ON m.group_id=g.id
             WHERE g.id=$1 AND g.workspace=$2 AND m.mailbox=$3", params![group, w.slug, me.mailbox], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(broken)?
        .ok_or((StatusCode::NOT_FOUND, "No such chat"))
}

fn roster(db: &Connection, group: i64) -> Reply<Vec<String>> {
    db.query("SELECT mailbox FROM chat_members WHERE group_id=$1 ORDER BY mailbox", params![group], |r| r.get(0)).map_err(broken)
}

/// Workspace owner over workspace admin over the chat's creator over everyone else.
fn rank(role: Option<&str>, creator: bool) -> u8 {
    match role {
        Some("Owner") => 3,
        Some("Admin") => 2,
        _ => u8::from(creator),
    }
}

/// Everyone in the group with their rank.
fn ranks(db: &Connection, w: &Workspace, group: i64) -> Reply<Vec<(String, u8)>> {
    let rows: Vec<(String, bool)> = db
        .query("SELECT mailbox, admin FROM chat_members WHERE group_id=$1 ORDER BY mailbox", params![group], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(broken)?;
    rows.into_iter().map(|(mailbox, creator)| {
        let held = match personal::account(db, w, &mailbox)? {
            Some(email) => role(db, w, &email)?,
            None => None,
        };
        let rank = rank(held, creator);
        Ok((mailbox, rank))
    }).collect()
}

#[derive(Serialize)]
pub struct Access { pub add: bool, pub delete: bool, pub removable: Vec<String>, pub titles: Vec<(String, String)> }

/// What this person may do here. The same answers are enforced by the calls below.
pub fn access(db: &Connection, w: &Workspace, me: &Me, group: i64) -> Reply<Access> {
    let (name, creator) = membership(db, w, me, group)?;
    let mine = rank(Some(me.role), creator);
    let all = ranks(db, w, group)?;
    let top = all.iter().map(|m| m.1).max().unwrap_or(0);
    Ok(Access {
        add: mine > 0 && !name.is_empty(),
        delete: mine > 0 && mine >= top,
        removable: all.iter().filter(|m| m.0 != me.mailbox && mine > m.1).map(|m| m.0.clone()).collect(),
        titles: all.into_iter().filter_map(|(mailbox, r)| {
            let title = match r { 3 => "Owner", 2 => "Admin", 1 => "Creator", _ => return None };
            Some((mailbox, title.to_string()))
        }).collect(),
    })
}

/// A direct chat stays private to its two people.
pub fn add_member(db: &Connection, w: &Workspace, me: &Me, group: i64, raw: &str) -> Reply<()> {
    if !access(db, w, me, group)?.add {
        return Err((StatusCode::FORBIDDEN, "You can't add people to this chat"));
    }
    let Some(address) = normalize(raw).filter(|a| w.is_company(a)) else {
        return Err((StatusCode::BAD_REQUEST, "Members need addresses on this server"));
    };
    if w.personal && !personal::exists(db, w, &address).map_err(broken)? {
        return Err((StatusCode::NOT_FOUND, "They haven't signed in to Mailroom yet"));
    }
    if w.company_addresses() && !super::agreements::member(db, w, &address)? {
        return Err((StatusCode::NOT_FOUND, "Nobody who has joined has that address"));
    }
    let members = roster(db, group)?;
    if !members.contains(&address) {
        if members.len() >= MAX_MEMBERS {
            return Err((StatusCode::BAD_REQUEST, "A group holds up to 50 people"));
        }
        db.execute("INSERT INTO chat_members VALUES ($1,$2,$3)", params![group, address, false]).map_err(broken)?;
    }
    Ok(())
}

/// Leaving, or removing someone of lower rank. A creator who leaves hands the group on.
pub fn remove_member(db: &Connection, w: &Workspace, me: &Me, group: i64, address: &str) -> Reply<()> {
    let (_, creator) = membership(db, w, me, group)?;
    let leaving = address == me.mailbox;
    if !leaving && !access(db, w, me, group)?.removable.iter().any(|m| m == address) {
        return Err((StatusCode::FORBIDDEN, "You can only remove people ranked below you"));
    }
    db.execute("DELETE FROM chat_members WHERE group_id=$1 AND mailbox=$2", params![group, address]).map_err(broken)?;
    db.execute("DELETE FROM presence WHERE group_id=$1 AND mailbox=$2", params![group, address]).map_err(broken)?;
    let left = roster(db, group)?;
    match left.first() {
        None => erase(db, group)?,
        Some(next) if leaving && creator => {
            db.execute("UPDATE chat_members SET admin=1 WHERE group_id=$1 AND mailbox=$2", params![group, next]).map_err(broken)?;
        }
        Some(_) => {}
    }
    Ok(())
}

pub fn disband(db: &Connection, w: &Workspace, me: &Me, group: i64) -> Reply<()> {
    if !access(db, w, me, group)?.delete {
        return Err((StatusCode::FORBIDDEN, "Someone ranked above you is in this chat"));
    }
    erase(db, group)
}

fn erase(db: &Connection, group: i64) -> Reply<()> {
    for sql in [
        "DELETE FROM chat_reactions WHERE post_id IN (SELECT id FROM chat_posts WHERE group_id=$1)",
        "DELETE FROM chat_posts WHERE group_id=$1",
        "DELETE FROM presence WHERE group_id=$1",
        "DELETE FROM folder_items WHERE group_id=$1",
        "DELETE FROM chat_members WHERE group_id=$1",
        "DELETE FROM chat_groups WHERE id=$1",
    ] {
        db.execute(sql, params![group]).map_err(broken)?;
    }
    Ok(())
}

pub async fn post_member(State(app): Shared, h: HeaderMap, Path(id): Path<i64>, Json(m): Json<Member>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    add_member(&db, w, &me, id, &m.address)?;
    Ok("done".into())
}

pub async fn delete_member(State(app): Shared, h: HeaderMap, Path(id): Path<i64>, Json(m): Json<Member>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    remove_member(&db, w, &me, id, &m.address)?;
    Ok("done".into())
}

pub async fn delete_group(State(app): Shared, h: HeaderMap, Path(id): Path<i64>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    disband(&db, w, &me, id)?;
    Ok("done".into())
}

pub async fn get_access(State(app): Shared, h: HeaderMap, Path(id): Path<i64>) -> Reply<Json<Access>> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    access(&db, w, &me, id).map(Json)
}
