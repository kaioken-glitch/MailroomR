//! Two-party contracts: what the Contracts screen holds, and its calls to the server.
use crate::api::{self, json, read, request, text};
use crate::{App, Message, Screen};
use iced::widget::image::Handle;
use iced::Task;
use sha2::{Digest, Sha256};
use ureq::serde_json::Value;

const MAX_PDF: usize = 5 * 1024 * 1024;
const MAX_PAGES: usize = 30;

#[derive(Debug, Clone, Default)]
pub struct Party { pub email: String, pub name: String, pub title: String, pub role: String, pub signed_at: i64 }

#[derive(Debug, Clone, Default)]
pub struct Agreement {
    pub id: String, pub name: String, pub status: String, pub reason: String, pub pages: i64,
    pub created: i64, pub completed: i64, pub initiated: bool,
    pub initiator: Party, pub cosigner: Party,
    /// (time, actor, action)
    pub audit: Vec<(i64, String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Group { Mine, Waiting, Completed, Declined }

impl Agreement {
    pub fn group(&self) -> Group {
        match self.status.as_str() {
            "completed" => Group::Completed,
            "declined" => Group::Declined,
            _ if self.initiated => Group::Waiting,
            _ => Group::Mine,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Page { pub handle: Handle, pub width: u32, pub height: u32 }

/// What the signing and new-contract windows collect.
#[derive(Debug, Clone, Default)]
pub struct Form {
    pub full_name: String,
    pub title: String,
    pub consent: bool,
    /// New contract only: recipient, and the chosen file.
    pub to: Option<String>,
    pub file: Option<(String, Vec<u8>)>,
    /// Waiting for Google or the server.
    pub busy: bool,
    /// The signature is on its way, so it can no longer be cancelled.
    pub sending: bool,
    pub note: String,
}

#[derive(Debug, Clone)]
pub enum Modal {
    New(Form),
    Sign(String, Form),
    Decline(String, String, String),
    /// Title, explanation, fingerprint.
    Verified(String, String, String),
}

#[derive(Debug, Default)]
pub struct State {
    pub list: Vec<Agreement>,
    pub members: Vec<String>,
    pub selected: Option<String>,
    pub search: String,
    pub filter: Option<Group>,
    pub oldest: bool,
    pub pages: Vec<Page>,
    /// Which contract and status `pages` belongs to.
    shown: Option<(String, String)>,
    pub preview_note: String,
    pub zoom: u16,
    pub page: usize,
    pub full: bool,
    pub modal: Option<Modal>,
    pub note: String,
    /// Changes whenever a window closes, so a late Google reply signs nothing.
    attempt: u64,
}

impl State {
    pub fn current(&self) -> Option<&Agreement> {
        self.selected.as_ref().and_then(|id| self.list.iter().find(|a| &a.id == id))
    }

    pub fn close(&mut self) {
        self.modal = None;
        self.attempt += 1;
    }

    fn form(&mut self) -> Option<&mut Form> {
        match &mut self.modal {
            Some(Modal::New(f) | Modal::Sign(_, f)) => Some(f),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Loaded(String, Result<Vec<Agreement>, String>),
    Members(String, Result<Vec<String>, String>),
    Pages(String, String, Result<Vec<Page>, String>),
    Select(String),
    Search(String),
    Filter(Group),
    Sort,
    Zoom(i16),
    Full,
    Scrolled(f32),
    New,
    Sign,
    Decline,
    Close,
    PickPdf,
    Picked(Option<(String, Vec<u8>)>),
    To(String),
    FullName(String),
    Title(String),
    Consent(bool),
    Reason(String),
    Submit,
    Proof(String, u64, Result<Proof, String>),
    Done(String, Result<(), String>),
    Verify,
    Checked(Result<Option<(String, String, String)>, String>),
}

fn msg(m: Msg) -> Message {
    Message::Agreements(m)
}

fn task<T: Send + 'static>(work: impl std::future::Future<Output = T> + Send + 'static, done: impl Fn(T) -> Msg + Send + 'static) -> Task<Message> {
    Task::perform(work, move |r| msg(done(r)))
}

impl App {
    pub fn open_contracts(&mut self) -> Task<Message> {
        self.screen = Screen::Contracts;
        self.team_open = true;
        let Some(token) = self.token.clone() else { return Task::none() };
        let key = token.clone();
        let members = task(api::people(self.server.clone(), token), move |r| Msg::Members(key.clone(), r));
        Task::batch([self.load_contracts(), members])
    }

    pub fn load_contracts(&self) -> Task<Message> {
        let Some(token) = self.token.clone() else { return Task::none() };
        let key = token.clone();
        task(list(self.server.clone(), token), move |r| Msg::Loaded(key.clone(), r))
    }

    /// Fetches the selected contract's pages unless they are already on screen.
    fn load_preview(&mut self) -> Task<Message> {
        let Some(wanted) = self.agreements.current().map(|a| (a.id.clone(), a.status.clone())) else {
            self.agreements.pages.clear();
            self.agreements.shown = None;
            return Task::none();
        };
        let Some(token) = self.token.clone() else { return Task::none() };
        if self.agreements.shown.as_ref() == Some(&wanted) {
            return Task::none();
        }
        let s = &mut self.agreements;
        s.shown = Some(wanted.clone());
        s.pages.clear();
        s.page = 0;
        s.preview_note = "Loading the document...".into();
        let (id, key) = (wanted.0.clone(), token.clone());
        task(preview(self.server.clone(), token, wanted.0), move |r| Msg::Pages(key.clone(), id.clone(), r))
    }

    pub fn agreements_update(&mut self, m: Msg) -> Task<Message> {
        let mine = |key: &String| self.token.as_ref() == Some(key);
        match m {
            Msg::Loaded(key, result) if mine(&key) => match result {
                Ok(list) => {
                    let s = &mut self.agreements;
                    s.list = list;
                    s.note.clear();
                    if s.current().is_none() {
                        let first = s.list.iter().find(|a| a.group() == Group::Mine).or_else(|| s.list.first());
                        s.selected = first.map(|a| a.id.clone());
                    }
                    return self.load_preview();
                }
                Err(e) => self.agreements.note = e,
            },
            Msg::Members(key, Ok(list)) if mine(&key) => {
                self.agreements.members = list.into_iter().filter(|m| m != &self.mailbox).collect();
            }
            Msg::Pages(key, id, result) if mine(&key) && self.agreements.selected.as_ref() == Some(&id) => match result {
                Ok(pages) => {
                    self.agreements.pages = pages;
                    self.agreements.preview_note.clear();
                }
                Err(e) => {
                    self.agreements.preview_note = e;
                    // Try again on the next refresh.
                    self.agreements.shown = None;
                }
            },
            Msg::Loaded(..) | Msg::Members(..) | Msg::Pages(..) => {}
            Msg::Select(id) => {
                self.agreements.selected = Some(id);
                self.saved_note.clear();
                return self.load_preview();
            }
            Msg::Search(v) => self.agreements.search = v,
            Msg::Filter(g) => self.agreements.filter = (self.agreements.filter != Some(g)).then_some(g),
            Msg::Sort => self.agreements.oldest = !self.agreements.oldest,
            Msg::Zoom(by) => self.agreements.zoom = (self.agreements.zoom as i16 + 100 + by).clamp(50, 200) as u16 - 100,
            Msg::Full => self.agreements.full = !self.agreements.full,
            Msg::Scrolled(at) => {
                let n = self.agreements.pages.len();
                self.agreements.page = ((at * n as f32) as usize).min(n.saturating_sub(1));
            }
            Msg::New => {
                self.agreements.close();
                self.agreements.modal = Some(Modal::New(Form::default()));
            }
            Msg::Sign => {
                if let Some(id) = self.agreements.selected.clone() {
                    self.agreements.modal = Some(Modal::Sign(id, Form::default()));
                }
            }
            Msg::Decline => {
                if let Some(id) = self.agreements.selected.clone() {
                    self.agreements.modal = Some(Modal::Decline(id, String::new(), String::new()));
                }
            }
            Msg::Close => {
                if !self.agreements.form().is_some_and(|f| f.sending) {
                    self.agreements.close();
                }
            }
            Msg::PickPdf => return task(pick(MAX_PDF), Msg::Picked),
            Msg::Picked(Some((name, bytes))) => {
                if let Some(f) = self.agreements.form() {
                    if bytes.starts_with(b"%PDF-") && bytes.len() <= MAX_PDF {
                        f.file = Some((name, bytes));
                        f.note.clear();
                    } else {
                        f.note = "Choose a PDF of up to 5 MB".into();
                    }
                }
            }
            Msg::Picked(None) => {}
            Msg::To(v) => self.agreements.form().into_iter().for_each(|f| f.to = Some(v.clone())),
            Msg::FullName(v) => self.agreements.form().into_iter().for_each(|f| f.full_name = v.clone()),
            Msg::Title(v) => self.agreements.form().into_iter().for_each(|f| f.title = v.clone()),
            Msg::Consent(v) => self.agreements.form().into_iter().for_each(|f| f.consent = v),
            Msg::Reason(v) => {
                if let Some(Modal::Decline(_, reason, _)) = &mut self.agreements.modal {
                    *reason = v;
                }
            }
            Msg::Submit => return self.submit_contract(),
            Msg::Proof(key, attempt, result) if mine(&key) && attempt == self.agreements.attempt => {
                return self.send_signature(result);
            }
            Msg::Proof(..) => {}
            Msg::Done(key, result) if mine(&key) => match result {
                Ok(()) => {
                    self.agreements.close();
                    return self.load_contracts();
                }
                Err(e) => match &mut self.agreements.modal {
                    Some(Modal::Decline(_, _, note)) => *note = e,
                    _ => {
                        if let Some(f) = self.agreements.form() {
                            (f.busy, f.sending, f.note) = (false, false, e);
                        }
                    }
                },
            },
            Msg::Done(..) => {}
            Msg::Verify => {
                let Some(token) = self.token.clone() else { return Task::none() };
                return task(verify(self.server.clone(), token), Msg::Checked);
            }
            Msg::Checked(Ok(Some((title, detail, sha)))) => self.agreements.modal = Some(Modal::Verified(title, detail, sha)),
            Msg::Checked(Ok(None)) => {}
            Msg::Checked(Err(e)) => self.agreements.modal = Some(Modal::Verified("Couldn't check that file".into(), e, String::new())),
        }
        Task::none()
    }

    /// Checks the window, then sends the person to Google (or declines straight away).
    fn submit_contract(&mut self) -> Task<Message> {
        let Some(token) = self.token.clone() else { return Task::none() };
        let server = self.server.clone();
        if let Some(Modal::Decline(id, reason, note)) = &mut self.agreements.modal {
            if reason.trim().is_empty() {
                *note = "Give a reason".into();
                return Task::none();
            }
            let key = token.clone();
            return task(post(server, token, format!("/agreements/{id}/decline"), ureq::json!({ "reason": reason })), move |r| Msg::Done(key.clone(), r));
        }
        let new = matches!(self.agreements.modal, Some(Modal::New(_)));
        let email = self.email.clone();
        let attempt = self.agreements.attempt;
        let Some(f) = self.agreements.form() else { return Task::none() };
        if f.busy {
            return Task::none();
        }
        let problem = if new && f.file.is_none() {
            "Choose the PDF"
        } else if new && f.to.is_none() {
            "Choose who signs"
        } else if f.full_name.trim().is_empty() || f.title.trim().is_empty() {
            "Type your full name and role"
        } else if !f.consent {
            "Tick the consent box"
        } else {
            ""
        };
        f.note = problem.into();
        if !problem.is_empty() {
            return Task::none();
        }
        f.busy = true;
        task(api::google_proof(server, email), move |r| Msg::Proof(token.clone(), attempt, r))
    }

    fn send_signature(&mut self, proof: Result<Proof, String>) -> Task<Message> {
        let Some(token) = self.token.clone() else { return Task::none() };
        let server = self.server.clone();
        let (target, f) = match &mut self.agreements.modal {
            Some(Modal::New(f)) => (None, f),
            Some(Modal::Sign(id, f)) => (Some(id.clone()), f),
            _ => return Task::none(),
        };
        let proof = match proof {
            Ok(p) => p,
            Err(e) => {
                (f.busy, f.note) = (false, e);
                return Task::none();
            }
        };
        f.sending = true;
        let google = ureq::json!({ "code": proof.code, "verifier": proof.verifier, "redirect_uri": proof.redirect_uri });
        let mut body = ureq::json!({ "full_name": f.full_name, "title": f.title, "consent": f.consent, "google": google });
        let key = token.clone();
        let done = move |r| Msg::Done(key.clone(), r);
        match (target, &f.file, &f.to) {
            (Some(id), ..) => task(post(server, token, format!("/agreements/{id}/sign"), body), done),
            (None, Some((name, pdf)), Some(to)) => {
                body["to"] = to.as_str().into();
                body["name"] = name.as_str().into();
                let mut data = body.to_string().into_bytes();
                data.push(b'\n');
                data.extend(pdf);
                task(upload(server, token, data), done)
            }
            _ => Task::none(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Proof { pub code: String, pub verifier: String, pub redirect_uri: String }

fn party(v: &Value) -> Party {
    Party { email: text(v, "email"), name: text(v, "name"), title: text(v, "title"), role: text(v, "role"), signed_at: v["signed_at"].as_i64().unwrap_or(0) }
}

fn parse(v: &Value) -> Agreement {
    let n = |k: &str| v[k].as_i64().unwrap_or(0);
    Agreement {
        id: text(v, "id"), name: text(v, "name"), status: text(v, "status"), reason: text(v, "reason"),
        pages: n("pages"), created: n("created"), completed: n("completed"), initiated: v["initiated"].as_bool().unwrap_or(false),
        initiator: party(&v["initiator"]), cosigner: party(&v["cosigner"]),
        audit: v["audit"].as_array().into_iter().flatten()
            .map(|e| (e["at"].as_i64().unwrap_or(0), text(e, "actor"), text(e, "action"))).collect(),
    }
}

async fn list(server: String, token: String) -> Result<Vec<Agreement>, String> {
    let all = json(read(request("GET", &server, "/agreements", Some(&token)).call())?)?;
    Ok(all.as_array().ok_or("Unexpected reply from the server")?.iter().map(parse).collect())
}

async fn post(server: String, token: String, path: String, body: Value) -> Result<(), String> {
    read(request("POST", &server, &path, Some(&token)).timeout(std::time::Duration::from_secs(60)).send_json(body)).map(|_| ())
}

async fn upload(server: String, token: String, data: Vec<u8>) -> Result<(), String> {
    read(request("POST", &server, "/agreements", Some(&token)).timeout(std::time::Duration::from_secs(60)).send_bytes(&data)).map(|_| ())
}

async fn preview(server: String, token: String, id: String) -> Result<Vec<Page>, String> {
    use std::io::Read;
    let res = request("GET", &server, &format!("/agreements/{id}/file"), Some(&token))
        .timeout(std::time::Duration::from_secs(60)).call().map_err(|_| "Couldn't load the document")?;
    let mut bytes = Vec::new();
    res.into_reader().take(20 << 20).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    // A damaged file must not take the app down with it.
    std::panic::catch_unwind(move || render(bytes)).map_err(|_| "This PDF can't be shown here. Download it instead.".to_string())?
}

/// Draws up to `MAX_PAGES` pages as bitmaps.
pub fn render(bytes: Vec<u8>) -> Result<Vec<Page>, String> {
    use hayro::{hayro_interpret::InterpreterSettings, hayro_syntax::Pdf, vello_cpu::color::palette::css::WHITE};
    let pdf = Pdf::new(bytes).map_err(|_| "This PDF can't be shown here. Download it instead.")?;
    let (cache, interpreter, settings) = (hayro::RenderCache::new(), InterpreterSettings::default(), hayro::RenderSettings::default());
    Ok(pdf.pages().iter().take(MAX_PAGES).map(|page| {
        let (w, h) = page.render_dimensions();
        let scale = (1100.0 / w.max(1.0)).min(2000.0 / h.max(1.0));
        let pixels = hayro::PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
        let map = hayro::render(page, &cache, &interpreter, &settings, &pixels);
        let (width, height) = (u32::from(map.width()), u32::from(map.height()));
        Page { handle: Handle::from_rgba(width, height, map.data_as_u8_slice().to_vec()), width, height }
    }).collect())
}

/// The system's file dialog. Files past `limit` come back cut just over it, so callers can refuse them.
async fn pick(limit: usize) -> Option<(String, Vec<u8>)> {
    use std::io::Read;
    let file = rfd::AsyncFileDialog::new().add_filter("PDF", &["pdf"]).pick_file().await?;
    let mut bytes = Vec::new();
    std::fs::File::open(file.path()).ok()?.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
    Some((file.file_name(), bytes))
}

/// Fingerprints a file on this PC; only the fingerprint is sent.
async fn verify(server: String, token: String) -> Result<Option<(String, String, String)>, String> {
    let Some((name, bytes)) = pick(20 << 20).await else { return Ok(None) };
    if bytes.len() > 20 << 20 {
        return Err("That file is larger than any Mailroom contract".into());
    }
    let sha: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    let v = json(read(request("GET", &server, &format!("/agreement-check/{sha}"), Some(&token)).call())?)?;
    let (id, doc) = (text(&v, "id"), text(&v, "name"));
    let (title, detail) = match text(&v, "result").as_str() {
        "sealed" => ("Matches the sealed original", format!("{name} is exactly the completed copy of {doc} ({id}).")),
        "original" => ("Matches the unsigned upload", format!("{name} is the upload for {doc} ({id}), without a Certificate of Completion.")),
        _ => ("No match", format!("{name} matches no contract in this workspace. It may have been changed, or it was never sealed here.")),
    };
    Ok(Some((title.into(), detail, sha)))
}

/// "Dec 30, 2026 • 16:12 EAT". East Africa Time has no daylight saving.
pub fn when(t: i64) -> String {
    let t = t + 3 * 3600;
    let z = t.div_euclid(86_400) + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(m - 1) as usize];
    let secs = t.rem_euclid(86_400);
    format!("{month} {d}, {} \u{2022} {:02}:{:02} EAT", yoe + era * 400 + i64::from(m <= 2), secs / 3600, secs / 60 % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_shown_in_east_africa_time() {
        assert_eq!(when(1_798_636_320), "Dec 30, 2026 \u{2022} 16:12 EAT");
    }

    #[test]
    fn a_late_google_reply_after_cancel_signs_nothing() {
        let mut app = App::new();
        app.token = Some("t".into());
        app.agreements.modal = Some(Modal::Sign("MR-1".into(), Form::default()));
        let attempt = app.agreements.attempt;
        let _ = app.agreements_update(Msg::Close);
        app.agreements.modal = Some(Modal::Sign("MR-1".into(), Form::default()));
        let proof = Proof { code: "c".into(), verifier: "v".into(), redirect_uri: "r".into() };
        let _ = app.agreements_update(Msg::Proof("t".into(), attempt, Ok(proof)));
        assert!(matches!(&app.agreements.modal, Some(Modal::Sign(_, f)) if !f.sending));
    }
}
