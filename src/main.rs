#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod domain;
mod theme;
mod ui;

use iced::widget::{row, text_editor};
use iced::Element;
use theme::spacing::Spacing;
use ui::screens::{compose, inbox, members, settings, signin, support};

fn main() -> iced::Result {
    iced::application(App::new, App::handle, App::view)
        .scale_factor(|app: &App| match app.size {
            "Small" => 0.9,
            "Large" => 1.15,
            _ => 1.0,
        })
        .title("Mailroom")
        .theme(App::theme)
        .settings(iced::Settings {
            default_text_size: 14.into(),
            ..Default::default()
        })
        .font(include_bytes!("../assets/Inter_400Regular.ttf").as_slice())
        .font(include_bytes!("../assets/Inter_600SemiBold.ttf").as_slice())
        .default_font(iced::Font::with_name("Inter"))
        .window_size((1280.0, 800.0))
        .run()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Screen {
    SignIn,
    MagicLink,
    Verify,
    Inbox,
    Support,
    Compose,
    Members,
    Settings,
}

#[derive(Debug, Clone)]
pub enum Message {
    Go(Screen),
    Email(String),
    Code(String),
    Open(usize),
    Search(String),
    UnreadOnly(bool),
    Reply(usize),
    To(String),
    Subject(String),
    Body(text_editor::Action),
    SaveDraft,
    InviteEmail(String),
    Invite,
    Revoke(usize),
    Notify(usize, usize, bool),
    ToggleDark,
    ReplyText(String),
    NoteMode(bool),
    Send,
    Sort,
    Status(usize),
    Menu,
    SavedReply,
    SettingsSearch(String),
    Workspace(String),
    Compact(bool),
    Counts(bool),
    Size(&'static str),
    RequestCode,
    CodeSent(Result<(), String>),
    VerifyCode,
    Google,
    Verified(Result<(String, api::Me), String>),
    Threads(Result<Vec<api::Thread>, String>),
    Server(String),
    Invites(Result<Vec<api::Invite>, String>),
    SignOut,
    SignedOut,
    Tab(usize),
    Snooze,
    Assign,
    ToggleSidebar,
    Quiet(bool),
    Digest(&'static str),
    ResetNotify,
    Discard,
    Folder(&'static str),
    Password(String),
    Reveal,
    InviteRole(&'static str),
    MemberSearch(String),
    Resolve,
}

pub struct App {
    pub settings_search: String,
    pub workspace: String,
    pub compact: bool,
    pub counts: bool,
    pub size: &'static str,
    pub token: Option<String>,
    pub note_auth: String,
    pub tab: usize,
    pub snoozed: Vec<usize>,
    pub mine: Vec<usize>,
    pub collapsed: bool,
    pub quiet: bool,
    pub digest: &'static str,
    pub folder: &'static str,
    pub password: String,
    pub reveal: bool,
    pub invite_role: &'static str,
    pub member_search: String,
    pub load_error: String,
    pub oldest: bool,
    pub status: usize,
    pub menu: bool,
    pub reply: String,
    pub note: bool,
    pub sent: Vec<(usize, bool, String)>,
    pub resolved: Vec<usize>,
    pub screen: Screen,
    pub spacing: Spacing,
    pub mail: Vec<domain::Mail>,
    pub selected: usize,
    pub unread_only: bool,
    pub search: String,
    pub email: String,
    pub code: String,
    pub to: String,
    pub subject: String,
    pub body: text_editor::Content,
    pub saved: bool,
    pub invite: String,
    pub pending: Vec<api::Invite>,
    pub server: String,
    pub my_role: String,
    pub invite_note: String,
    pub notify: [[bool; 4]; 5],
}

impl App {
    fn new() -> Self {
        Self {
            password: String::new(),
            reveal: false,
            invite_role: "Member",
            member_search: String::new(),
            folder: "Inbox",
            quiet: false,
            digest: "Daily",
            token: None,
            note_auth: String::new(),
            tab: 0,
            snoozed: Vec::new(),
            mine: Vec::new(),
            collapsed: false,
            settings_search: String::new(),
            workspace: String::new(),
            compact: false,
            counts: true,
            size: "Default",
            load_error: String::new(),
            oldest: false,
            status: 0,
            menu: false,
            reply: String::new(),
            note: false,
            sent: Vec::new(),
            resolved: Vec::new(),
            screen: Screen::SignIn,
            spacing: Spacing::DEFAULT,
            mail: Vec::new(),
            selected: 0,
            unread_only: false,
            search: String::new(),
            email: String::new(),
            code: String::new(),
            to: String::new(),
            subject: String::new(),
            body: text_editor::Content::new(),
            saved: false,
            invite: String::new(),
            pending: Vec::new(),
            server: api::load(),
            my_role: String::new(),
            invite_note: String::new(),
            notify: [[true, true, false, true]; 5],
        }
    }

    /// The signed-in person's name, taken from their address.
    pub fn display_name(&self) -> &str {
        self.email.trim().split('@').next().unwrap_or_default()
    }

    pub fn manages(&self) -> bool {
        self.my_role == "Owner" || self.my_role == "Admin"
    }

    /// Threads in a folder or label derived from live `self.mail` state.
    pub fn in_folder(&self, folder: &str) -> Vec<usize> {
        match folder {
            "Assigned to me" => self.mine.iter().copied().filter(|&i| i < self.mail.len()).collect(),
            "Snoozed" => self.snoozed.iter().copied().filter(|&i| i < self.mail.len()).collect(),
            "Unassigned" => (0..self.mail.len())
                .filter(|i| !self.mine.contains(i) && !self.resolved.contains(i))
                .collect(),
            "Resolved" => (0..self.mail.len())
                .filter(|i| self.resolved.contains(i))
                .collect(),
            _ => (0..self.mail.len())
                .filter(|i| !self.resolved.contains(i))
                .collect(),
        }
    }

    pub fn ids(&self) -> Vec<usize> {
        self.in_folder(self.folder)
    }

    fn handle(&mut self, message: Message) -> iced::Task<Message> {
        use iced::Task;
        if matches!(message, Message::Go(_) | Message::SignOut) {
            self.menu = false;
        }
        match message {
            Message::RequestCode => match api::check(&self.server) {
                Ok(server) => {
                    api::save(&server);
                    self.server = server.clone();
                    self.note_auth = "Sending...".into();
                    return Task::perform(api::code(server, self.email.clone()), Message::CodeSent);
                }
                Err(e) => self.note_auth = e,
            },
            Message::CodeSent(Ok(())) => {
                self.note_auth = "Check your email for the code".into();
                self.code.clear();
                self.screen = Screen::Verify;
            }
            Message::VerifyCode => {
                return Task::perform(
                    api::verify(self.server.clone(), self.email.clone(), self.code.clone()),
                    Message::Verified,
                );
            }
            Message::Google => match api::check(&self.server) {
                Ok(server) => {
                    api::save(&server);
                    self.server = server.clone();
                    self.note_auth = "Finish signing in in your browser...".into();
                    return Task::perform(api::google(server), Message::Verified);
                }
                Err(e) => self.note_auth = e,
            },
            Message::Verified(Ok((token, me))) => {
                self.email = me.email;
                self.token = Some(token.clone());
                self.workspace = me.workspace;
                self.my_role = me.role;
                self.pending.clear();
                self.mail.clear();
                self.snoozed.clear();
                self.mine.clear();
                self.resolved.clear();
                self.sent.clear();
                self.reply.clear();
                self.load_error.clear();
                self.selected = 0;
                self.invite_note.clear();
                self.note_auth.clear();
                self.screen = Screen::Support;
                return Task::perform(api::threads(self.server.clone(), token), Message::Threads);
            }
            Message::Threads(Ok(list)) => {
                self.load_error.clear();
                self.mail = list
                    .into_iter()
                    .map(|t| domain::Mail {
                        from: Box::leak(t.from.into_boxed_str()),
                        company: Box::leak(t.company.into_boxed_str()),
                        subject: Box::leak(t.subject.into_boxed_str()),
                        body: Box::leak(t.body.into_boxed_str()),
                        time: Box::leak(t.time.into_boxed_str()),
                        unread: t.unread,
                        verified: t.verified,
                    })
                    .collect();
                if self.selected >= self.mail.len() {
                    self.selected = 0;
                }
            }
            Message::Threads(Err(e)) => {
                if e == "Signed out" {
                    self.token = None;
                    self.mail.clear();
                    self.pending.clear();
                    self.screen = Screen::MagicLink;
                    self.note_auth = e;
                } else {
                    self.load_error = e;
                }
            }
            Message::CodeSent(Err(e)) | Message::Verified(Err(e)) => self.note_auth = e,
            Message::SignOut => {
                if let Some(t) = self.token.take() {
                    self.screen = Screen::MagicLink;
                    self.code.clear();
                    self.note_auth.clear();
                    self.pending.clear();
                    self.mail.clear();
                    self.my_role.clear();
                    return Task::perform(api::logout(self.server.clone(), t), |_| Message::SignedOut);
                }
            }
            Message::Go(Screen::Inbox) | Message::Go(Screen::Support) => {
                let target = match message {
                    Message::Go(s) => s,
                    _ => Screen::Support,
                };
                self.screen = target;
                if let Some(t) = self.token.clone() {
                    return Task::perform(api::threads(self.server.clone(), t), Message::Threads);
                }
            }
            Message::Go(Screen::Members) => {
                self.screen = Screen::Members;
                if let (Some(t), true) = (self.token.clone(), self.manages()) {
                    return Task::perform(api::invites(self.server.clone(), t), Message::Invites);
                }
            }
            Message::Invite => {
                if let Some(t) = self.token.clone() {
                    let email = self.invite.trim().to_string();
                    return Task::perform(
                        api::invite(self.server.clone(), t, email, self.invite_role),
                        Message::Invites,
                    );
                }
            }
            Message::Revoke(i) => {
                if let (Some(t), Some(p)) = (self.token.clone(), self.pending.get(i)) {
                    return Task::perform(
                        api::revoke(self.server.clone(), t, p.email.clone()),
                        Message::Invites,
                    );
                }
            }
            Message::Invites(Ok(list)) => {
                self.pending = list;
                self.invite.clear();
                self.invite_note.clear();
            }
            Message::Invites(Err(e)) => {
                if e == "Signed out" {
                    self.token = None;
                    self.pending.clear();
                    self.screen = Screen::MagicLink;
                    self.note_auth = e;
                } else {
                    self.invite_note = e;
                }
            }
            other => self.update(other),
        }
        Task::none()
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::ReplyText(v) => self.reply = v,
            Message::NoteMode(v) => self.note = v,
            Message::Send => {
                if !self.reply.trim().is_empty() {
                    self.sent.push((self.selected, self.note, std::mem::take(&mut self.reply)));
                }
            }
            Message::Resolve => match self.resolved.iter().position(|i| *i == self.selected) {
                Some(p) => {
                    self.resolved.remove(p);
                }
                None => self.resolved.push(self.selected),
            },
            Message::Go(s) => self.screen = s,
            Message::ToggleDark => theme::colors::toggle(),
            Message::Email(v) => self.email = v,
            Message::Code(v) => self.code = v.chars().filter(char::is_ascii_digit).take(6).collect(),
            Message::Open(i) => {
                if let Some(item) = self.mail.get_mut(i) {
                    item.unread = false;
                }
                self.selected = i;
                self.reply.clear();
                self.screen = Screen::Support;
                if !self.ids().contains(&i) {
                    self.folder = "Inbox";
                }
            }
            Message::Search(v) => self.search = v,
            Message::UnreadOnly(v) => self.unread_only = v,
            Message::Sort => self.oldest = !self.oldest,
            Message::Status(s) => {
                self.status = s;
                self.menu = false;
            }
            Message::Menu => self.menu = !self.menu,
            Message::Password(v) => self.password = v,
            Message::Reveal => self.reveal = !self.reveal,
            Message::InviteRole(r) => self.invite_role = r,
            Message::MemberSearch(v) => self.member_search = v,
            Message::Folder(f) => {
                self.folder = f;
                self.screen = Screen::Support;
                self.unread_only = false;
                self.search.clear();
                self.reply.clear();
                if let Some(&i) = self.ids().first() {
                    self.selected = i;
                    if let Some(item) = self.mail.get_mut(i) {
                        item.unread = false;
                    }
                }
            }
            Message::Quiet(v) => self.quiet = v,
            Message::Digest(v) => self.digest = v,
            Message::ResetNotify => {
                self.notify = [[true, true, false, true]; 5];
                self.quiet = false;
                self.digest = "Daily";
            }
            Message::Discard => {
                self.to.clear();
                self.subject.clear();
                self.body = text_editor::Content::new();
                self.saved = false;
            }
            Message::Tab(t) => {
                self.tab = t;
                self.settings_search.clear();
            }
            Message::ToggleSidebar => self.collapsed = !self.collapsed,
            Message::Snooze => match self.snoozed.iter().position(|&i| i == self.selected) {
                Some(p) => {
                    self.snoozed.remove(p);
                }
                None => self.snoozed.push(self.selected),
            },
            Message::Assign => match self.mine.iter().position(|&i| i == self.selected) {
                Some(p) => {
                    self.mine.remove(p);
                }
                None => self.mine.push(self.selected),
            },
            Message::RequestCode
            | Message::CodeSent(_)
            | Message::VerifyCode
            | Message::Google
            | Message::Verified(_)
            | Message::Threads(_)
            | Message::SignOut
            | Message::SignedOut
            | Message::Invite
            | Message::Revoke(_)
            | Message::Invites(_) => {}
            Message::Server(v) => self.server = v,
            Message::SettingsSearch(v) => self.settings_search = v,
            Message::Workspace(v) => self.workspace = v,
            Message::Compact(v) => self.compact = v,
            Message::Counts(v) => self.counts = v,
            Message::Size(v) => self.size = v,
            Message::SavedReply => {
                self.reply = "Thanks for the details. We are looking into it now.".into();
            }
            Message::Reply(i) => {
                if let Some(item) = self.mail.get(i) {
                    self.to = item.from.into();
                    self.subject = format!("Re: {}", item.subject);
                    self.body = text_editor::Content::new();
                    self.saved = false;
                    self.screen = Screen::Compose;
                }
            }
            Message::To(v) => {
                self.to = v;
                self.saved = false;
            }
            Message::Subject(v) => {
                self.subject = v;
                self.saved = false;
            }
            Message::Body(a) => {
                if a.is_edit() {
                    self.saved = false;
                }
                self.body.perform(a);
            }
            Message::SaveDraft => self.saved = true,
            Message::InviteEmail(v) => self.invite = v,
            Message::Notify(e, c, v) => self.notify[e][c] = v,
        }
    }

    fn view(&self) -> Element<'_, Message> {
        // Signed out: only the login screens can be shown, whatever `screen` says.
        if self.token.is_none() {
            return signin::view(self);
        }
        let page = match self.screen {
            Screen::SignIn | Screen::MagicLink | Screen::Verify => support::view(self),
            Screen::Support => support::view(self),
            Screen::Inbox => inbox::view(self),
            Screen::Compose => compose::view(self),
            Screen::Members => members::view(self),
            Screen::Settings => settings::view(self),
        };
        let layout = if self.collapsed && self.screen == Screen::Support {
            row![page]
        } else {
            row![ui::widgets::sidebar(self), page]
        };
        if self.menu {
            iced::widget::stack![layout, ui::widgets::menu::menu(self)].into()
        } else {
            layout.into()
        }
    }

    fn theme(&self) -> iced::Theme {
        theme::colors::theme()
    }
}