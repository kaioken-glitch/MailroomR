//! Two-party contracts between members of one company workspace. The upload is kept untouched;
//! once both have signed, a Certificate of Completion page is appended and both get that file.
use super::{broken, config::{normalize, Workspace}, now, recent, record, role, session, workspace, Fail, Me, Reply, Shared};
use crate::{db::Connection, params};
use axum::{body::Bytes, extract::{Path, State}, http::{header, HeaderMap, StatusCode}, Json};
use rand::{distributions::Alphanumeric, rngs::OsRng, Rng};
use lopdf::{content::{Content, Operation}, dictionary, Document, Object, Stream};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

const PER_DAY: i64 = 20;
const LINK_SECONDS: i64 = 7 * 86_400;
const MISSING: Fail = (StatusCode::NOT_FOUND, "No such contract");
const BAD: Fail = (StatusCode::BAD_REQUEST, "Bad request");
const UNREADABLE: Fail = (StatusCode::BAD_REQUEST, "That PDF can't be used. It may be damaged or password protected.");

/// A fresh Google authorisation, proving who is at the keyboard's browser.
#[derive(Deserialize)]
pub struct GoogleProof { pub code: String, pub verifier: String, pub redirect_uri: String }

#[derive(Deserialize, Clone)]
pub struct Signature { pub full_name: String, pub title: String, pub consent: bool }

impl Signature {
    fn clean(mut self) -> Reply<Self> {
        let tidy = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect::<String>();
        (self.full_name, self.title) = (tidy(&self.full_name), tidy(&self.title));
        if !self.consent || self.full_name.is_empty() || self.title.is_empty() {
            return Err((StatusCode::BAD_REQUEST, "Give your full name and role, and tick consent"));
        }
        Ok(self)
    }
}

#[derive(Deserialize)]
pub struct New { pub to: String, pub name: String, #[serde(flatten)] pub signature: Signature, pub google: GoogleProof }
#[derive(Deserialize)]
pub struct Sign { #[serde(flatten)] pub signature: Signature, pub google: GoogleProof }
#[derive(Deserialize)]
pub struct Decline { pub reason: String }

#[derive(Serialize, Default)]
pub struct Party { pub email: String, pub name: String, pub title: String, pub role: String, pub signed_at: i64 }
#[derive(Serialize)]
pub struct Event { pub at: i64, pub actor: String, pub action: String }
#[derive(Serialize)]
pub struct Agreement {
    pub id: String, pub name: String, pub status: String, pub reason: String, pub pages: i64,
    pub created: i64, pub completed: i64, pub sha_original: String, pub sha_final: String,
    /// Whether the person asking is the initiator.
    pub initiated: bool,
    pub initiator: Party, pub cosigner: Party, pub audit: Vec<Event>,
}

fn hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// (year, month, day, hour, minute) for a Unix time.
fn civil(t: i64) -> (i64, i64, i64, i64, i64) {
    let (days, secs) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    (yoe + era * 400 + i64::from(m <= 2), m, d, secs / 3600, secs / 60 % 60)
}

/// East Africa Time, which has no daylight saving.
pub fn eat(t: i64) -> String {
    let (y, m, d, h, min) = civil(t + 3 * 3600);
    format!("{y}-{m:02}-{d:02} {h:02}:{min:02} EAT")
}

/// Text for a WinAnsi font. Latin-1 names survive; anything else shows as '?'.
fn ansi(s: &str) -> Object {
    let bytes = s.chars().map(|c| match c {
        // The built-in PDF fonts lack these Kikuyu and Kamba vowels; the plain letter reads better than '?'.
        'ĩ' => b'i', 'Ĩ' => b'I', 'ũ' => b'u', 'Ũ' => b'U',
        '\u{2019}' => b'\'',
        c if matches!(c as u32, 0x20..=0x7e | 0xa0..=0xff) => c as u8,
        _ => b'?',
    }).collect();
    Object::String(bytes, lopdf::StringFormat::Literal)
}

/// One line of the certificate: font, size, text.
type Line = (&'static str, f32, String);

/// Appends the certificate as new A4 page(s). The signed pages are not drawn on.
fn append(input: &[u8], lines: &[Line]) -> Option<Vec<u8>> {
    let mut doc = Document::load_mem(input).ok()?;
    if doc.is_encrypted() {
        return None;
    }
    let pages_id = doc.catalog().ok()?.get(b"Pages").ok()?.as_reference().ok()?;
    let mut font = |base: &str| {
        doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => base, "Encoding" => "WinAnsiEncoding" })
    };
    let (regular, heavy, script, mono) = (font("Helvetica"), font("Helvetica-Bold"), font("Times-Italic"), font("Courier"));
    let resources = dictionary! { "Font" => dictionary! { "R" => regular, "B" => heavy, "S" => script, "M" => mono } };

    let mut sheets: Vec<Vec<Operation>> = vec![Vec::new()];
    let mut y = 790.0_f32;
    for (face, size, text) in lines {
        let step = size * 1.55;
        if y - step < 50.0 {
            sheets.push(Vec::new());
            y = 790.0;
        }
        y -= step;
        sheets.last_mut()?.extend([
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec![(*face).into(), (*size).into()]),
            Operation::new("Td", vec![50.into(), y.into()]),
            Operation::new("Tj", vec![ansi(text)]),
            Operation::new("ET", vec![]),
        ]);
    }
    let mut added = Vec::new();
    for operations in sheets {
        let content = doc.add_object(Stream::new(dictionary! {}, Content { operations }.encode().ok()?));
        added.push(doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => content, "Resources" => resources.clone(),
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            // Set here so nothing is inherited from the document's own page tree.
            "CropBox" => vec![0.into(), 0.into(), 595.into(), 842.into()], "Rotate" => 0,
        }));
    }
    let count = added.len() as i64;
    let root = doc.get_object_mut(pages_id).ok()?.as_dict_mut().ok()?;
    let total = root.get(b"Count").ok()?.as_i64().ok()? + count;
    let kids = root.get(b"Kids").ok()?.clone();
    let mut kids = match kids {
        Object::Array(a) => a,
        Object::Reference(id) => doc.get_object(id).ok()?.as_array().ok()?.clone(),
        _ => return None,
    };
    kids.extend(added.into_iter().map(Object::Reference));
    let root = doc.get_object_mut(pages_id).ok()?.as_dict_mut().ok()?;
    root.set("Kids", kids);
    root.set("Count", total);
    let mut out = Vec::new();
    doc.save_to(&mut out).ok()?;
    Some(out)
}

fn page_count(pdf: &[u8]) -> Option<i64> {
    let doc = Document::load_mem(pdf).ok()?;
    (!doc.is_encrypted()).then(|| doc.get_pages().len() as i64).filter(|&n| n > 0)
}

fn note(db: &Connection, w: &Workspace, id: &str, actor: &str, action: &str, before: &str, after: &str) -> Reply<()> {
    db.execute("INSERT INTO contract_audit(contract_id, workspace, actor, action, sha256_before, sha256_after) VALUES ($1,$2,$3,$4,$5,$6)",
        params![id, w.slug, actor, action, before, after]).map_err(broken)?;
    Ok(())
}

/// Puts a message in someone's inbox, with the contract attached when `id` is given.
fn tell(db: &Connection, w: &Workspace, from: &str, to: &str, subject: &str, body: &str, id: &str) -> Reply<()> {
    db.execute(
        "INSERT INTO threads(workspace, sender, company, subject, body, sent_at, verified, recipient, contract_id)
         VALUES ($1,$2,$2,$3,$4,to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI \"UTC\"'),1,$5,$6)",
        params![w.slug, from, subject, body, to, id],
    ).map_err(broken)?;
    Ok(())
}

/// Whether an address belongs to someone who has joined this workspace.
pub fn member(db: &Connection, w: &Workspace, address: &str) -> Reply<bool> {
    let Some(email) = super::personal::account(db, w, address)? else { return Ok(false) };
    joined(db, w, &email)
}

/// The same question, asked of a sign-in email.
fn joined(db: &Connection, w: &Workspace, email: &str) -> Reply<bool> {
    let n = db.one("SELECT COUNT(*) FROM memberships WHERE company=$1 AND email=$2 AND status='active'", params![w.slug, email])
        .map_err(broken)?;
    Ok(n > 0 && role(db, w, email)?.is_some() && w.is_company(email))
}

fn company_only(w: &Workspace, me: &Me) -> Reply<()> {
    if w.personal || w.name.is_none() || me.external {
        return Err((StatusCode::FORBIDDEN, "Contracts are for members of a company workspace"));
    }
    Ok(())
}

/// Stores the upload with the sender's signature and asks the other member to sign.
pub fn create(db: &Connection, w: &Workspace, me: &Me, to: &str, name: &str, sig: Signature, pdf: &[u8]) -> Reply<String> {
    company_only(w, me)?;
    let sig = sig.clean()?;
    let to = to.trim().to_lowercase();
    if to == me.mailbox || !member(db, w, &to)? {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, "Choose another member who has joined this workspace"));
    }
    let (id, name) = store(db, w, me, &to, name, &sig, pdf)?;
    let body = format!("{} has signed {name} and asks for your signature. Open Contracts to review it. Contract {id}.", sig.full_name);
    tell(db, w, &me.mailbox, &to, &format!("Signature requested: {name}"), &body, "")?;
    Ok(id)
}

/// The email with the signing link, to be sent once the database is released.
#[derive(Debug)]
pub struct LinkMail { pub id: String, pub to: String, pub subject: String, pub body: String }

/// Like `create`, for someone outside the workspace, who gets a link by email instead.
pub fn create_outside(db: &Connection, w: &Workspace, me: &Me, to: &str, name: &str, sig: Signature, pdf: &[u8], server: &str) -> Reply<LinkMail> {
    company_only(w, me)?;
    let sig = sig.clean()?;
    let to = normalize(to).ok_or((StatusCode::BAD_REQUEST, "Enter a valid email address"))?;
    // A colleague's sign-in email counts too: they sign as a member, not by link.
    if to == me.mailbox || member(db, w, &to)? || (w.company_addresses() && joined(db, w, &to)?) {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, "That person is in this workspace. Send it to them as a member."));
    }
    let (id, _) = store(db, w, me, &to, name, &sig, pdf)?;
    db.execute("UPDATE agreements SET c_method='email_code' WHERE workspace=$1 AND id=$2", params![w.slug, id]).map_err(broken)?;
    link(db, w, me, &id, server)
}

/// Issues a new link for a waiting outside signature. Any earlier link stops working.
pub fn link(db: &Connection, w: &Workspace, me: &Me, id: &str, server: &str) -> Reply<LinkMail> {
    company_only(w, me)?;
    let a = stored(db, w, me, id)?;
    if a.initiator != me.mailbox || a.c_method != "email_code" || a.status != "pending" {
        return Err((StatusCode::CONFLICT, "There is no outside signature waiting on this contract"));
    }
    if recent(db, &w.slug, Some(&me.email), "signing_link")? >= PER_DAY {
        return Err((StatusCode::TOO_MANY_REQUESTS, "Daily signing link limit reached"));
    }
    let token: String = OsRng.sample_iter(&Alphanumeric).take(43).map(char::from).collect();
    db.execute(
        "INSERT INTO signing_links(token_hash, workspace, agreement_id, email, expires) VALUES ($1,$2,$3,$4,$5)
         ON CONFLICT(workspace, agreement_id) DO UPDATE SET token_hash=excluded.token_hash, expires=excluded.expires, used_at=0",
        params![hex(token.as_bytes()), w.slug, id, a.cosigner, now() + LINK_SECONDS],
    ).map_err(broken)?;
    record(db, &w.slug, &me.email, "signing_link")?;
    note(db, w, id, &me.mailbox, "link issued", &a.sha, &a.sha)?;
    let subject = format!("{} asks you to sign {}", a.i_name, a.name);
    let body = format!("{} ({}) asks you to sign {}.\n\nOpen this link: {server}/s/{token}\n\nThe link expires in 7 days. If you weren't expecting this, ignore this email.",
        a.i_name, a.initiator, a.name);
    Ok(LinkMail { id: id.into(), to: a.cosigner, subject, body })
}

/// Whether a token opens a contract that still waits for its signature.
pub fn link_is_open(db: &Connection, token: &str) -> Reply<bool> {
    let n = db.one(
        "SELECT COUNT(*) FROM signing_links l JOIN agreements a ON a.workspace=l.workspace AND a.id=l.agreement_id
         WHERE l.token_hash=$1 AND l.expires>$2 AND l.used_at=0 AND a.status='pending'",
        params![hex(token.as_bytes()), now()],
    ).map_err(broken)?;
    Ok(n > 0)
}

/// An outside signature can't be given from inside the app, or the certificate would name the wrong check.
pub fn member_may_sign(db: &Connection, w: &Workspace, me: &Me, id: &str) -> Reply<()> {
    if waiting(db, w, me, id)?.c_method == "email_code" {
        return Err((StatusCode::CONFLICT, "This contract must be signed from its emailed link"));
    }
    Ok(())
}

fn store(db: &Connection, w: &Workspace, me: &Me, to: &str, name: &str, sig: &Signature, pdf: &[u8]) -> Reply<(String, String)> {
    if !pdf.starts_with(b"%PDF-") || pdf.len() > super::contracts::MAX_PDF {
        return Err((StatusCode::BAD_REQUEST, "Attach a PDF of up to 5 MB"));
    }
    // Try the certificate now, so a file that can't take one is refused before anyone signs it.
    let pages = page_count(pdf).filter(|_| append(pdf, &[("R", 10.0, "check".into())]).is_some()).ok_or(UNREADABLE)?;
    let name: String = name.chars().filter(|c| !c.is_control() && !"/\\:*?\"<>|".contains(*c)).take(120).collect();
    let name = if name.trim().is_empty() { "Contract.pdf" } else { name.trim() };
    if recent(db, &w.slug, Some(&me.email), "agreement")? >= PER_DAY {
        return Err((StatusCode::TOO_MANY_REQUESTS, "Daily contract limit reached"));
    }
    let at = now();
    let seq = db.one("SELECT COALESCE(MAX(seq),0)+1 FROM agreements WHERE workspace=$1", params![w.slug]).map_err(broken)?;
    let id = format!("MR-{}-{seq:04}", civil(at + 3 * 3600).0);
    let sha = hex(pdf);
    let bytes = pdf.to_vec();
    db.execute(
        "INSERT INTO agreements(workspace, id, seq, name, initiator, cosigner, created, i_name, i_title, i_at, sha_original, original, pages)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$7,$10,$11,$12)",
        params![w.slug, id, seq, name, me.mailbox, to, at, sig.full_name, sig.title, sha, bytes, pages],
    ).map_err(broken)?;
    record(db, &w.slug, &me.email, "agreement")?;
    for action in ["created", "signed", "sent"] {
        note(db, w, &id, &me.mailbox, action, &sha, &sha)?;
    }
    Ok((id, name.to_string()))
}

struct Stored { name: String, initiator: String, cosigner: String, status: String, i_name: String, i_title: String, i_at: i64, sha: String, original: Vec<u8>, c_method: String }

/// The contract, only if the person is one of its two parties.
fn stored(db: &Connection, w: &Workspace, me: &Me, id: &str) -> Reply<Stored> {
    db.find(
        "SELECT name, initiator, cosigner, status, i_name, i_title, i_at, sha_original, original, c_method
         FROM agreements WHERE workspace=$1 AND id=$2 AND (initiator=$3 OR cosigner=$3)",
        params![w.slug, id, me.mailbox],
        |r| Ok(Stored { name: r.get(0)?, initiator: r.get(1)?, cosigner: r.get(2)?, status: r.get(3)?, i_name: r.get(4)?,
            i_title: r.get(5)?, i_at: r.get(6)?, sha: r.get(7)?, original: r.get(8)?, c_method: r.get(9)? }),
    ).map_err(broken)?.ok_or(MISSING)
}

/// The co-signer, while the contract still waits for them.
fn waiting(db: &Connection, w: &Workspace, me: &Me, id: &str) -> Reply<Stored> {
    company_only(w, me)?;
    let a = stored(db, w, me, id)?;
    if a.cosigner != me.mailbox {
        return Err((StatusCode::FORBIDDEN, "Only the person asked to sign can do that"));
    }
    if a.status != "pending" {
        return Err((StatusCode::CONFLICT, "This contract is no longer waiting for a signature"));
    }
    Ok(a)
}

fn events(db: &Connection, w: &Workspace, id: &str) -> Reply<Vec<Event>> {
    db.query(
        "SELECT extract(epoch FROM at)::bigint, actor, action FROM contract_audit
         WHERE workspace=$1 AND contract_id=$2 ORDER BY at, ctid",
        params![w.slug, id],
        |r| Ok(Event { at: r.get(0)?, actor: r.get(1)?, action: r.get(2)? }),
    ).map_err(broken)
}

fn certificate(w: &Workspace, id: &str, a: &Stored, sig: &Signature, at: i64, audit: &[Event]) -> Vec<Line> {
    let mut l: Vec<Line> = vec![
        ("B", 20.0, "Certificate of Completion".into()),
        ("R", 10.0, w.name.clone().unwrap_or_else(|| w.slug.clone())),
        ("R", 8.0, "A record of signing kept by Mailroom. It is not a legal certification, and not an advanced".into()),
        ("R", 8.0, "electronic signature issued by a licensed certification authority under Kenyan law.".into()),
        ("R", 8.0, " ".into()),
        ("R", 10.0, format!("Contract ID: {id}")),
        ("R", 10.0, format!("Document: {}", a.name.chars().take(80).collect::<String>())),
        ("R", 10.0, "Status: Completed".into()),
        ("R", 10.0, format!("Completed: {}", eat(at))),
        ("R", 10.0, "Original document SHA-256:".into()),
        ("M", 9.0, a.sha.clone()),
    ];
    let parties = [
        ("Initiator", &a.initiator, a.i_name.as_str(), a.i_title.as_str(), a.i_at),
        ("Co-signer", &a.cosigner, sig.full_name.as_str(), sig.title.as_str(), at),
    ];
    for (role, email, name, title, when) in parties {
        // Only say what was actually checked. The initiator always signs from the app.
        let proof = if role == "Co-signer" && a.c_method == "email_code" {
            "Email code: access to this address confirmed at signing"
        } else {
            "Google OAuth: account confirmed at signing"
        };
        l.extend([
            ("R", 10.0, " ".into()),
            ("B", 12.0, role.into()),
            ("S", 18.0, name.to_string()),
            ("R", 10.0, format!("Name: {name}    Role: {title}")),
            ("R", 10.0, format!("Email: {email}")),
            ("R", 10.0, format!("Signed: {}", eat(when))),
            ("R", 10.0, proof.into()),
        ]);
    }
    l.extend([("R", 10.0, " ".into()), ("B", 12.0, "Audit trail".into())]);
    for e in audit {
        l.push(("R", 9.0, format!("{}   {}   {}", eat(e.at), e.action.chars().take(60).collect::<String>(), e.actor)));
    }
    l.push(("R", 9.0, format!("{}   sealed   Mailroom", eat(at))));
    l
}

/// The co-signer's signature completes the contract: the certificate is added and both are sent the file.
pub fn sign(db: &Connection, w: &Workspace, me: &Me, id: &str, sig: Signature) -> Reply<()> {
    let sig = sig.clean()?;
    let a = waiting(db, w, me, id)?;
    let at = now();
    let mut audit = events(db, w, id)?;
    audit.push(Event { at, actor: me.mailbox.clone(), action: "signed".into() });
    let sealed = append(&a.original, &certificate(w, id, &a, &sig, at, &audit)).ok_or(UNREADABLE)?;
    let sha = hex(&sealed);
    let pages = page_count(&sealed).ok_or(UNREADABLE)?;
    let changed = db.execute(
        "UPDATE agreements SET status='completed', c_name=$3, c_title=$4, c_at=$5, completed=$5, sha_final=$6, final=$7, pages=$8
         WHERE workspace=$1 AND id=$2 AND status='pending'",
        params![w.slug, id, sig.full_name, sig.title, at, sha, sealed, pages],
    ).map_err(broken)?;
    if changed != 1 {
        return Err((StatusCode::CONFLICT, "This contract is no longer waiting for a signature"));
    }
    note(db, w, id, &me.mailbox, "signed", &a.sha, &sha)?;
    note(db, w, id, "Mailroom", "sealed", &a.sha, &sha)?;
    let body = format!("Both parties have signed {}. The final copy, with its Certificate of Completion, is attached. Contract {id}.", a.name);
    let subject = format!("Completed: {}", a.name);
    tell(db, w, &a.cosigner, &a.initiator, &subject, &body, id)?;
    tell(db, w, &a.initiator, &a.cosigner, &subject, &body, id)
}

pub fn decline(db: &Connection, w: &Workspace, me: &Me, id: &str, reason: &str) -> Reply<()> {
    let reason: String = reason.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect();
    if reason.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Give a reason for declining"));
    }
    let a = waiting(db, w, me, id)?;
    db.execute("UPDATE agreements SET status='declined', reason=$3 WHERE workspace=$1 AND id=$2 AND status='pending'",
        params![w.slug, id, reason]).map_err(broken)?;
    note(db, w, id, &me.mailbox, &format!("declined: {reason}"), &a.sha, &a.sha)?;
    let body = format!("{} was declined.\n\nReason: {reason}\n\nContract {id}.", a.name);
    tell(db, w, &me.mailbox, &a.initiator, &format!("Declined: {}", a.name), &body, "")
}

/// The final file once completed, otherwise the upload. The co-signer's first look is recorded.
pub fn file(db: &Connection, w: &Workspace, me: &Me, id: &str) -> Reply<Vec<u8>> {
    let a = stored(db, w, me, id)?;
    let last: Option<Option<Vec<u8>>> = db
        .find("SELECT final FROM agreements WHERE workspace=$1 AND id=$2", params![w.slug, id], |r| r.get(0))
        .map_err(broken)?;
    if a.cosigner == me.mailbox && a.status == "pending" && !events(db, w, id)?.iter().any(|e| e.action == "viewed") {
        note(db, w, id, &me.mailbox, "viewed", &a.sha, &a.sha)?;
    }
    Ok(last.flatten().unwrap_or(a.original))
}

pub fn list(db: &Connection, w: &Workspace, me: &Me) -> Reply<Vec<Agreement>> {
    company_only(w, me)?;
    let mut all: Vec<Agreement> = db.query(
        "SELECT id, name, status, reason, pages, created, completed, sha_original, sha_final,
                initiator, i_name, i_title, i_at, cosigner, c_name, c_title, c_at, c_method
         FROM agreements WHERE workspace=$1 AND (initiator=$2 OR cosigner=$2) ORDER BY seq DESC LIMIT 200",
        params![w.slug, me.mailbox],
        |r| {
            let party = |at: usize| -> crate::db::Result<Party> {
                Ok(Party { email: r.get(at)?, name: r.get(at + 1)?, title: r.get(at + 2)?, role: String::new(), signed_at: r.get(at + 3)? })
            };
            let initiator = party(9)?;
            let mut cosigner = party(13)?;
            if r.get::<String>(17)? == "email_code" {
                cosigner.role = "Outside signer".into();
            }
            Ok(Agreement { id: r.get(0)?, name: r.get(1)?, status: r.get(2)?, reason: r.get(3)?, pages: r.get(4)?,
                created: r.get(5)?, completed: r.get(6)?, sha_original: r.get(7)?, sha_final: r.get(8)?,
                initiated: initiator.email == me.mailbox, initiator, cosigner, audit: Vec::new() })
        },
    ).map_err(broken)?;
    // A fixed number of round trips however long the list is.
    let mut trail: HashMap<String, Vec<Event>> = HashMap::new();
    for (id, event) in db.query(
        "SELECT c.contract_id, extract(epoch FROM c.at)::bigint, c.actor, c.action FROM contract_audit c
         JOIN agreements a ON a.workspace=c.workspace AND a.id=c.contract_id
         WHERE a.workspace=$1 AND (a.initiator=$2 OR a.cosigner=$2) ORDER BY c.at, c.ctid",
        params![w.slug, me.mailbox],
        |r| Ok((r.get::<String>(0)?, Event { at: r.get(1)?, actor: r.get(2)?, action: r.get(3)? })),
    ).map_err(broken)? {
        trail.entry(id).or_default().push(event);
    }
    let mut roles: HashMap<String, &'static str> = HashMap::new();
    for a in &mut all {
        a.audit = trail.remove(&a.id).unwrap_or_default();
        for p in [&mut a.initiator, &mut a.cosigner] {
            if !p.role.is_empty() {
                continue;
            }
            let found = match roles.get(&p.email) {
                Some(r) => *r,
                None => {
                    let held = match super::personal::account(db, w, &p.email)? {
                        Some(email) => role(db, w, &email)?,
                        None => None,
                    };
                    let r = held.unwrap_or("Former member");
                    roles.insert(p.email.clone(), r);
                    r
                }
            };
            p.role = found.into();
        }
    }
    Ok(all)
}

#[derive(Serialize)]
pub struct Check { pub result: &'static str, pub id: String, pub name: String, pub completed: i64 }

/// Looks a fingerprint up among this workspace's contracts.
pub fn check(db: &Connection, w: &Workspace, me: &Me, sha: &str) -> Reply<Check> {
    company_only(w, me)?;
    let found = db.find(
        "SELECT id, name, completed, sha_final FROM agreements WHERE workspace=$1 AND (sha_final=$2 OR sha_original=$2)
         ORDER BY (sha_final=$2) DESC LIMIT 1",
        params![w.slug, sha],
        |r| {
            let sealed: String = r.get(3)?;
            Ok(Check { result: if sealed == sha { "sealed" } else { "original" }, id: r.get(0)?, name: r.get(1)?, completed: r.get(2)? })
        },
    ).map_err(broken)?;
    Ok(found.unwrap_or(Check { result: "none", id: String::new(), name: String::new(), completed: 0 }))
}

/// The signed-in person, without holding the database while Google is asked.
fn who<'a>(app: &'a super::App, h: &HeaderMap) -> Reply<(&'a Workspace, Me)> {
    let w = workspace(&app.config, h)?;
    let me = session(&app.db.lock().unwrap(), w, h)?;
    company_only(w, &me)?;
    Ok((w, me))
}

/// Trades the code with Google and refuses any account but the signed-in one.
async fn confirm(app: &std::sync::Arc<super::App>, me: &Me, p: GoogleProof) -> Reply<()> {
    let google = app.google.clone().ok_or(super::NO_GOOGLE)?;
    let failed = (StatusCode::FORBIDDEN, "Google couldn't confirm it's you. Nothing was signed.");
    if !p.redirect_uri.starts_with("http://127.0.0.1:") {
        return Err(failed);
    }
    let email = tokio::task::spawn_blocking(move || google.email(&p.code, &p.verifier, &p.redirect_uri, now()))
        .await.map_err(|e| e.to_string()).and_then(|r| r)
        .map_err(|e| { eprintln!("signature confirmation failed: {e}"); failed })?;
    if !email.eq_ignore_ascii_case(&me.email) {
        return Err((StatusCode::FORBIDDEN, "That is a different Google account. Nothing was signed."));
    }
    Ok(())
}

pub async fn post(State(app): Shared, h: HeaderMap, body: Bytes) -> Reply<String> {
    let (w, me) = who(&app, &h)?;
    let split = body.iter().position(|&b| b == b'\n').ok_or(BAD)?;
    let new: New = serde_json::from_slice(&body[..split]).map_err(|_| BAD)?;
    let signature = new.signature.clean()?;
    confirm(&app, &me, new.google).await?;
    let db = app.db.lock().unwrap();
    // Checked again: access may have ended while Google was answering.
    let me = session(&db, w, &h)?;
    create(&db, w, &me, &new.to, &new.name, signature, &body[split + 1..])
}

pub async fn post_sign(State(app): Shared, h: HeaderMap, Path(id): Path<String>, Json(s): Json<Sign>) -> Reply<String> {
    let (w, me) = who(&app, &h)?;
    member_may_sign(&app.db.lock().unwrap(), w, &me, &id)?;
    confirm(&app, &me, s.google).await?;
    let db = app.db.lock().unwrap();
    let me = session(&db, w, &h)?;
    sign(&db, w, &me, &id, s.signature)?;
    Ok("signed".into())
}

/// Emails a signing link. The contract is already saved, so a failed send can be retried.
async fn deliver(app: std::sync::Arc<super::App>, mail: LinkMail) -> Reply<String> {
    let LinkMail { id, to, subject, body } = mail;
    let failed = (StatusCode::BAD_GATEWAY, "Saved, but the email didn't send. Send the link again.");
    let sent = tokio::task::spawn_blocking(move || app.mailer.send(None, &to, &subject, &body)).await;
    sent.map_err(|e| e.to_string()).and_then(|r| r)
        .map_err(|e| { eprintln!("could not email the signing link for {id}: {e}"); failed })?;
    Ok(id)
}

/// Same body as `post`, for a signer outside the workspace.
pub async fn post_outside(State(app): Shared, h: HeaderMap, body: Bytes) -> Reply<String> {
    let (w, me) = who(&app, &h)?;
    let split = body.iter().position(|&b| b == b'\n').ok_or(BAD)?;
    let new: New = serde_json::from_slice(&body[..split]).map_err(|_| BAD)?;
    let signature = new.signature.clean()?;
    confirm(&app, &me, new.google).await?;
    let mail = {
        let db = app.db.lock().unwrap();
        let me = session(&db, w, &h)?;
        create_outside(&db, w, &me, &new.to, &new.name, signature, &body[split + 1..], &app.config.address(w))?
    };
    deliver(app.clone(), mail).await
}

pub async fn post_link(State(app): Shared, h: HeaderMap, Path(id): Path<String>) -> Reply<String> {
    let (w, me) = who(&app, &h)?;
    let mail = link(&app.db.lock().unwrap(), w, &me, &id, &app.config.address(w))?;
    deliver(app.clone(), mail).await
}

/// What the emailed link shows until phone signing is built. It reveals nothing about the contract.
pub async fn get_link(State(app): Shared, Path(token): Path<String>) -> Reply<String> {
    Ok(if link_is_open(&app.db.lock().unwrap(), &token)? {
        "This signing link is valid. Signing from your phone isn't available yet."
    } else {
        "This signing link has expired or isn't valid. Ask the sender for a new one."
    }.into())
}

pub async fn post_decline(State(app): Shared, h: HeaderMap, Path(id): Path<String>, Json(d): Json<Decline>) -> Reply<String> {
    let (w, me) = who(&app, &h)?;
    decline(&app.db.lock().unwrap(), w, &me, &id, &d.reason)?;
    Ok("declined".into())
}

pub async fn get_list(State(app): Shared, h: HeaderMap) -> Reply<Json<Vec<Agreement>>> {
    let (w, me) = who(&app, &h)?;
    list(&app.db.lock().unwrap(), w, &me).map(Json)
}

pub async fn get_file(State(app): Shared, h: HeaderMap, Path(id): Path<String>) -> Reply<([(header::HeaderName, &'static str); 1], Vec<u8>)> {
    let (w, me) = who(&app, &h)?;
    let pdf = file(&app.db.lock().unwrap(), w, &me, &id)?;
    Ok(([(header::CONTENT_TYPE, "application/pdf")], pdf))
}

pub async fn get_check(State(app): Shared, h: HeaderMap, Path(sha): Path<String>) -> Reply<Json<Check>> {
    let (w, me) = who(&app, &h)?;
    check(&app.db.lock().unwrap(), w, &me, &sha.to_lowercase()).map(Json)
}
