//! The contract signer strip in Compose, and the attached PDF.
use crate::theme::colors::muted;
use crate::ui::widgets::*;
use crate::{App, Message};
use iced::widget::{button, checkbox, column, container, row, text, text_input};
use iced::{Center, Element};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

const MAX_PDF: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Default)]
pub struct Draft {
    path: String,
    /// Name, bytes and SHA-256 of the attached PDF.
    pub file: Option<(String, Vec<u8>, String)>,
    /// Set once the person overrides the automatic choice.
    chosen: Option<bool>,
    pub role: String,
    pub consent: bool,
    note: String,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Path(String),
    Attach,
    Remove,
    Toggle(bool),
    Role(String),
    Consent(bool),
}

impl Draft {
    /// On for an attached PDF or a subject that reads like a contract, unless overridden.
    pub fn on(&self, subject: &str) -> bool {
        let subject = subject.to_lowercase();
        self.chosen.unwrap_or(self.file.is_some() || subject.contains("contract") || subject.contains("agreement"))
    }

    pub fn attach(&mut self, path: PathBuf) {
        self.note.clear();
        let small = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX_PDF);
        match small.then(|| std::fs::read(&path).ok()).flatten() {
            Some(bytes) if bytes.starts_with(b"%PDF-") => {
                let hash = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
                let name = path.file_name().map_or_else(Default::default, |n| n.to_string_lossy().into_owned());
                self.file = Some((name, bytes, hash));
                self.path.clear();
            }
            _ => self.note = "Choose a PDF of up to 5 MB".into(),
        }
    }

    pub fn update(&mut self, msg: Msg) {
        match msg {
            Msg::Path(v) => self.path = v,
            Msg::Attach => self.attach(PathBuf::from(self.path.trim().trim_matches('"'))),
            Msg::Remove => self.file = None,
            Msg::Toggle(on) => self.chosen = Some(on),
            Msg::Role(v) => self.role = v,
            Msg::Consent(v) => self.consent = v,
        }
    }
}

fn msg(m: Msg) -> Message {
    Message::Contract(m)
}

pub fn strip(app: &App) -> Element<'_, Message> {
    let d = &app.contract;
    let on = d.on(&app.subject);
    let attached: Element<'_, Message> = match &d.file {
        Some((name, ..)) => row![
            text(name.as_str()).size(13),
            button(text("Remove").size(12)).style(soft(false)).on_press(msg(Msg::Remove)),
        ]
        .spacing(8)
        .align_y(Center)
        .into(),
        None => row![
            text_input("Drop a PDF on the window, or paste its path", &d.path).on_input(|v| msg(Msg::Path(v))).on_submit(msg(Msg::Attach)).padding([6, 10]).style(field),
            button(text("Attach").size(13)).style(soft(false)).on_press(msg(Msg::Attach)),
        ]
        .spacing(8)
        .into(),
    };
    let mut all = column![checkbox(on).label("Contract").on_toggle(|v| msg(Msg::Toggle(v))), attached].spacing(8);
    if !d.note.is_empty() {
        all = all.push(text(d.note.as_str()).size(12).color(muted()));
    }
    if on {
        all = all
            .push(text_input("Your signer role, e.g. Director", &d.role).on_input(|v| msg(Msg::Role(v))).padding([6, 10]).style(field))
            .push(checkbox(d.consent).label("I agree to seal and send this document under my name").on_toggle(|v| msg(Msg::Consent(v))));
        if let Some((.., hash)) = &d.file {
            let preview = column![
                bold("Stamp preview").size(12),
                text(format!("{}  |  SEALED IN MAILROOM", app.company_name)).size(11),
                text("Contract ID, UTC time and sha256_sealed are set on send").size(11),
                text("Workspace record. Not a government or notary seal.").size(11).color(muted()),
            ]
            .spacing(2);
            all = all
                .push(text(format!("SHA-256 before sealing: {hash}")).size(11).color(muted()))
                .push(container(preview).padding(8).style(boxed(crate::theme::colors::surface(), 8.0)));
        }
    }
    all.into()
}
