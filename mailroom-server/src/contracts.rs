//! Sealing a PDF sent between members of a company workspace, and its append-only record.
use super::{broken, config::Workspace, personal, session, workspace, Me, Reply, Shared};
use crate::{db::Connection, params};
use axum::{body::Bytes, extract::{Path, State}, http::{header, HeaderMap, StatusCode}, response::IntoResponse};
use lopdf::{content::{Content, Operation}, dictionary, Dictionary, Document, Object, ObjectId, Stream};
use rand::Rng;
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const MAX_PDF: usize = 5 * 1024 * 1024;

/// The first line of the request body; the PDF follows it.
#[derive(Deserialize)]
pub struct Meta { pub to: String, pub subject: String, pub body: String, pub signer_role: String, pub consent: bool }

pub struct Sealed { pub id: String, pub at: String, pub before: String, pub digest: String, pub after: String, pub role: String, pub pdf: Vec<u8> }

fn hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// A value on the page dictionary, or inherited from a parent.
fn inherited(doc: &Document, page: ObjectId, key: &[u8]) -> Option<Object> {
    let mut id = page;
    for _ in 0..16 {
        let dict = doc.get_dictionary(id).ok()?;
        if let Ok(value) = dict.get(key) {
            return doc.dereference(value).ok().map(|(_, v)| v.clone());
        }
        id = dict.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

/// Draws the stamp in the bottom-left corner of the last page.
pub fn stamp(input: &[u8], lines: &[String]) -> Option<Vec<u8>> {
    let mut doc = Document::load_mem(input).ok()?;
    if doc.is_encrypted() {
        return None;
    }
    let page = *doc.get_pages().values().last()?;
    let corner = inherited(&doc, page, b"MediaBox")
        .and_then(|b| b.as_array().ok().cloned())
        .and_then(|a| Some((a.first()?.as_float().ok()?, a.get(1)?.as_float().ok()?)))
        .unwrap_or((0.0, 0.0));
    let (x, y) = (corner.0 + 24.0, corner.1 + 24.0);

    let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
    let mut resources = inherited(&doc, page, b"Resources").and_then(|r| r.as_dict().ok().cloned()).unwrap_or_default();
    let mut fonts = resources.get(b"Font").ok().and_then(|f| doc.dereference(f).ok()).and_then(|(_, f)| f.as_dict().ok().cloned()).unwrap_or_else(Dictionary::new);
    fonts.set("MRStamp", font);
    resources.set("Font", fonts);

    let height = 12.0 * lines.len() as f32 + 12.0;
    let mut ops = vec![
        Operation::new("Q", vec![]),
        Operation::new("q", vec![]),
        Operation::new("rg", vec![1.into(), 1.into(), 1.into()]),
        Operation::new("RG", vec![0.into(), 0.5.into(), 0.45.into()]),
        Operation::new("re", vec![x.into(), y.into(), 290.into(), height.into()]),
        Operation::new("B", vec![]),
        Operation::new("rg", vec![0.into(), 0.into(), 0.into()]),
    ];
    for (i, line) in lines.iter().enumerate() {
        let safe: String = line.chars().map(|c| if c.is_ascii() && !c.is_ascii_control() { c } else { '?' }).take(62).collect();
        ops.extend([
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["MRStamp".into(), 8.into()]),
            Operation::new("Td", vec![(x + 8.0).into(), (y + height - 14.0 - 12.0 * i as f32).into()]),
            Operation::new("Tj", vec![Object::string_literal(safe)]),
            Operation::new("ET", vec![]),
        ]);
    }
    ops.push(Operation::new("Q", vec![]));

    // The page's own drawing is wrapped in q ... Q so that it can't move or recolour the stamp.
    let open = doc.add_object(Stream::new(Dictionary::new(), b"q\n".to_vec()));
    let mark = doc.add_object(Stream::new(Dictionary::new(), Content { operations: ops }.encode().ok()?));
    let dict = doc.get_object_mut(page).ok()?.as_dict_mut().ok()?;
    let own = dict.get(b"Contents").ok().cloned();
    let mut contents = vec![Object::Reference(open)];
    match own {
        Some(Object::Array(parts)) => contents.extend(parts),
        Some(Object::Reference(id)) => match doc.get_object(id) {
            Ok(Object::Array(parts)) => contents.extend(parts.clone()),
            _ => contents.push(Object::Reference(id)),
        },
        _ => {}
    }
    contents.push(Object::Reference(mark));
    let dict = doc.get_object_mut(page).ok()?.as_dict_mut().ok()?;
    dict.set("Contents", contents);
    dict.set("Resources", resources);
    let mut out = Vec::new();
    doc.save_to(&mut out).ok()?;
    Some(out)
}

/// Stamps the PDF. `sha256_sealed` fingerprints the sealing facts; a file can't print its own hash.
pub fn seal(w: &Workspace, me: &Me, role: &str, at: &str, pdf: &[u8]) -> Option<Sealed> {
    let id = format!("MR-{:016x}", rand::thread_rng().gen::<u64>());
    let before = hex(pdf);
    let digest = hex(format!("{id}\n{before}\n{at}\n{}\n{}\n{role}", w.slug, me.mailbox).as_bytes());
    let name = w.name.as_deref().unwrap_or(&w.slug);
    let domain = if w.domain.is_empty() { "invitation-only workspace" } else { &w.domain };
    let lines = [
        format!("{name} ({domain})"),
        format!("Status: SEALED IN MAILROOM  |  {at}"),
        format!("Contract: {id}"),
        format!("sha256_sealed: {}...", &digest[..24]),
        "Workspace record. Not a government or notary seal.".to_string(),
    ];
    let pdf = stamp(pdf, &lines)?;
    Some(Sealed { after: hex(&pdf), id, at: at.into(), before, digest, role: role.into(), pdf })
}

fn audit(db: &Connection, w: &Workspace, id: &str, actor: &str, action: &str, before: &str, after: &str) -> Reply<()> {
    db.execute("INSERT INTO contract_audit(contract_id, workspace, actor, action, sha256_before, sha256_after) VALUES ($1,$2,$3,$4,$5,$6)",
        params![id, w.slug, actor, action, before, after]).map_err(broken)?;
    Ok(())
}

/// Delivers a sealed contract to a joined member and records it.
pub fn record(db: &Connection, w: &Workspace, me: &Me, m: Meta, s: Sealed) -> Reply<String> {
    let out = personal::Outgoing { to: m.to, subject: m.subject, body: if m.body.trim().is_empty() { "Contract attached.".into() } else { m.body } };
    let (out, outside) = personal::prepare(db, w, me, out)?;
    if outside {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, "Contracts can only go to members of this workspace"));
    }
    db.execute("INSERT INTO contracts VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
        params![s.id, w.slug, me.mailbox, out.to, s.role, s.before, s.digest, s.after, s.at, s.pdf]).map_err(broken)?;
    db.execute("UPDATE threads SET contract_id=$1 WHERE id=(SELECT max(id) FROM threads WHERE workspace=$2 AND sender=$3 AND recipient=$4)",
        params![s.id, w.slug, me.mailbox, out.to]).map_err(broken)?;
    db.execute("INSERT INTO sent(workspace, owner, recipient, subject, body, at, contract_id) VALUES ($1,$2,$3,$4,$5,$6,$7)",
        params![w.slug, me.mailbox, out.to, out.subject, out.body, super::now(), s.id]).map_err(broken)?;
    audit(db, w, &s.id, &me.mailbox, "sealed", &s.before, &s.after)?;
    audit(db, w, &s.id, &out.to, "delivered", &s.before, &s.after)?;
    Ok(s.id)
}

/// Only the sender and the recipient can have the file, and each download is recorded.
pub fn open(db: &Connection, w: &Workspace, me: &Me, id: &str) -> Reply<Vec<u8>> {
    let found: Option<(Vec<u8>, String, String)> = db
        .find("SELECT pdf, sha256_before, sha256_after FROM contracts WHERE id=$1 AND workspace=$2 AND (sender=$3 OR recipient=$3)",
            params![id, w.slug, me.mailbox], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(broken)?;
    let Some((pdf, before, after)) = found else {
        // A completed two-party contract, attached to the mail both sides got.
        return super::agreements::file(db, w, me, id);
    };
    audit(db, w, id, &me.mailbox, "downloaded", &before, &after)?;
    Ok(pdf)
}

pub async fn create(State(app): Shared, h: HeaderMap, body: Bytes) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    if w.personal || w.name.is_none() {
        return Err((StatusCode::FORBIDDEN, "Contracts are for company workspaces"));
    }
    let split = body.iter().position(|&b| b == b'\n').ok_or((StatusCode::BAD_REQUEST, "Bad request"))?;
    let meta: Meta = serde_json::from_slice(&body[..split]).map_err(|_| (StatusCode::BAD_REQUEST, "Bad request"))?;
    let role: String = meta.signer_role.trim().chars().take(60).collect();
    if !meta.consent || role.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Give the signer role and confirm consent"));
    }
    let pdf = body.slice(split + 1..);
    if !pdf.starts_with(b"%PDF-") || pdf.len() > MAX_PDF {
        return Err((StatusCode::BAD_REQUEST, "Attach a PDF of up to 5 MB"));
    }
    let (me, at) = {
        let db = app.db.lock().unwrap();
        let me = session(&db, w, &h)?;
        let at: Option<String> = db
            .find("SELECT to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS \"UTC\"')", params![], |r| r.get(0))
            .map_err(broken)?;
        (me, at.unwrap_or_default())
    };
    let (shared, slug, signer) = (app.clone(), w.slug.clone(), me.clone());
    let sealed = tokio::task::spawn_blocking(move || {
        let w = shared.config.workspaces.iter().find(|w| w.slug == slug)?;
        seal(w, &signer, &role, &at, &pdf)
    })
        .await
        .ok()
        .flatten()
        .ok_or((StatusCode::BAD_REQUEST, "That PDF couldn't be stamped. It may be damaged or password protected."))?;
    record(&app.db.lock().unwrap(), w, &me, meta, sealed)
}

pub async fn file(State(app): Shared, h: HeaderMap, Path(id): Path<String>) -> Result<impl IntoResponse, (StatusCode, &'static str)> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    Ok(([(header::CONTENT_TYPE, "application/pdf")], open(&db, w, &me, &id)?))
}
