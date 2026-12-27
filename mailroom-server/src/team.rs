//! Live presence and project folders for a group. Everything here is for members only.
use super::{broken, config::Workspace, now, session, workspace, Me, Reply, Shared};
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

/// Someone not heard from for this long is offline. The app checks in every 4 seconds.
const PRESENT: i64 = 12;
const MAX_ITEMS: i64 = 500;
const MAX_DEPTH: usize = 6;

/// Returns (broadcast, admin). Not being a member looks the same as no such group.
pub fn member(db: &Connection, w: &Workspace, me: &Me, group: i64) -> Reply<(bool, bool)> {
    db.query_row(
        "SELECT g.broadcast, m.admin FROM chat_groups g JOIN chat_members m ON m.group_id=g.id
         WHERE g.id=?1 AND g.workspace=?2 AND m.mailbox=?3",
        params![group, w.slug, me.mailbox],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(broken)?
    .ok_or((StatusCode::NOT_FOUND, "No such chat"))
}

#[derive(Deserialize)]
pub struct Beat { pub here: bool, pub status: String, pub typing: bool }
#[derive(Serialize)]
pub struct Seen { pub mailbox: String, pub state: String }

pub fn beat(db: &Connection, w: &Workspace, me: &Me, group: i64, b: Beat) -> Reply<Vec<Seen>> {
    member(db, w, me, group)?;
    if b.here {
        let status = if ["busy", "away"].contains(&b.status.as_str()) { b.status.as_str() } else { "online" };
        let typing = if b.typing { now() + 6 } else { 0 };
        db.execute("INSERT OR REPLACE INTO presence VALUES (?1,?2,?3,?4,?5)", params![group, me.mailbox, now(), typing, status])
            .map_err(broken)?;
    } else {
        db.execute("DELETE FROM presence WHERE group_id=?1 AND mailbox=?2", params![group, me.mailbox]).map_err(broken)?;
    }
    let mut q = db
        .prepare(
            "SELECT m.mailbox, CASE WHEN p.seen IS NULL OR p.seen < ?2 THEN 'offline' WHEN p.typing > ?3 THEN 'typing' ELSE p.status END
             FROM chat_members m LEFT JOIN presence p ON p.group_id=m.group_id AND p.mailbox=m.mailbox
             WHERE m.group_id=?1 ORDER BY m.mailbox",
        )
        .map_err(broken)?;
    let rows = q
        .query_map(params![group, now() - PRESENT, now()], |r| Ok(Seen { mailbox: r.get(0)?, state: r.get(1)? }))
        .map_err(broken)?;
    rows.collect::<rusqlite::Result<_>>().map_err(broken)
}

#[derive(Serialize)]
pub struct Item { pub id: i64, pub parent: i64, pub name: String, pub link: String, pub by: String, pub time: String }
/// `parent` 0 is the top level. An empty `link` makes a folder.
#[derive(Deserialize)]
pub struct NewItem { pub parent: i64, pub name: String, pub link: String }

pub fn items(db: &Connection, w: &Workspace, me: &Me, group: i64) -> Reply<Vec<Item>> {
    member(db, w, me, group)?;
    let mut q = db
        .prepare("SELECT id, parent, name, link, added_by, added_at FROM folder_items WHERE group_id=?1 ORDER BY id")
        .map_err(broken)?;
    let rows = q
        .query_map([group], |r| Ok(Item { id: r.get(0)?, parent: r.get(1)?, name: r.get(2)?, link: r.get(3)?, by: r.get(4)?, time: r.get(5)? }))
        .map_err(broken)?;
    rows.collect::<rusqlite::Result<_>>().map_err(broken)
}

pub fn add(db: &Connection, w: &Workspace, me: &Me, group: i64, new: NewItem) -> Reply<i64> {
    let (broadcast, admin) = member(db, w, me, group)?;
    if broadcast && !admin {
        return Err((StatusCode::FORBIDDEN, "Only the admin can add things here"));
    }
    let name: String = new.name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
    let link = new.link.trim();
    if name.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Give it a name"));
    }
    if !link.is_empty() && (!link.starts_with("https://") || link.len() > 2000 || link.contains(|c: char| c.is_whitespace() || "\"'<>".contains(c))) {
        return Err((StatusCode::BAD_REQUEST, "Links must be https:// addresses"));
    }
    let all = items(db, w, me, group)?;
    if all.len() as i64 >= MAX_ITEMS {
        return Err((StatusCode::BAD_REQUEST, "This group has too many items"));
    }
    let (mut parent, mut depth) = (new.parent, 0);
    while parent != 0 {
        let folder = all.iter().find(|i| i.id == parent && i.link.is_empty()).ok_or((StatusCode::NOT_FOUND, "No such folder"))?;
        parent = folder.parent;
        depth += 1;
    }
    if depth >= MAX_DEPTH {
        return Err((StatusCode::BAD_REQUEST, "Folders can't nest any deeper"));
    }
    db.execute(
        "INSERT INTO folder_items(group_id, parent, name, link, added_by, added_at)
         VALUES (?1,?2,?3,?4,?5,strftime('%Y-%m-%d %H:%M','now'))",
        params![group, new.parent, name, link, me.mailbox],
    )
    .map_err(broken)?;
    Ok(db.last_insert_rowid())
}

/// Whoever added it, or the group admin, may remove it. Folders must be empty first.
pub fn remove(db: &Connection, w: &Workspace, me: &Me, group: i64, id: i64) -> Reply<()> {
    let (_, admin) = member(db, w, me, group)?;
    let all = items(db, w, me, group)?;
    let item = all.iter().find(|i| i.id == id).ok_or((StatusCode::NOT_FOUND, "Already removed"))?;
    if !admin && item.by != me.mailbox {
        return Err((StatusCode::FORBIDDEN, "Only the person who added it or the admin can remove it"));
    }
    if all.iter().any(|i| i.parent == id) {
        return Err((StatusCode::CONFLICT, "Empty the folder first"));
    }
    db.execute("DELETE FROM folder_items WHERE id=?1 AND group_id=?2", [id, group]).map_err(broken)?;
    Ok(())
}

pub async fn post_presence(State(app): Shared, h: HeaderMap, Path(group): Path<i64>, Json(b): Json<Beat>) -> Reply<Json<Vec<Seen>>> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    Ok(Json(beat(&db, w, &me, group, b)?))
}

pub async fn get_items(State(app): Shared, h: HeaderMap, Path(group): Path<i64>) -> Reply<Json<Vec<Item>>> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    Ok(Json(items(&db, w, &me, group)?))
}

pub async fn post_item(State(app): Shared, h: HeaderMap, Path(group): Path<i64>, Json(new): Json<NewItem>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    Ok(add(&db, w, &me, group, new)?.to_string())
}

pub async fn delete_item(State(app): Shared, h: HeaderMap, Path((group, id)): Path<(i64, i64)>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    remove(&db, w, &me, group, id)?;
    Ok("removed".into())
}
