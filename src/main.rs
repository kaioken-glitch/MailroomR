#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accounts;
mod agreements;
mod api;
mod chat;
mod team;
mod domain;
mod links;
mod mail_links;
mod markup;
mod report;
mod billing;
mod contract;
mod session;
mod theme;
mod ui;

use iced::widget::{row, text_editor};
use iced::Element;
use theme::spacing::Spacing;
use ui::screens::{compose, contracts, inbox, lock, members, onboarding, sent, settings, signin, splash, support};

fn main() -> iced::Result {
    iced::application(App::boot, App::handle, App::view)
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
        .font(include_bytes!("../assets/Inter_700Bold.otf").as_slice())
        .default_font(iced::Font::with_name("Inter"))
        .subscription(App::subscription)
        .window(iced::window::Settings {
            icon: iced::window::icon::from_file_data(include_bytes!("../assets/icon.png"), None).ok(),
            ..Default::default()
        })
        .window_size((1280.0, 800.0))
        .run()
}

/// (sent by me, ID): sent and received mail are numbered separately.
pub type Key = (bool, i64);

/// Marks on a message, kept on this PC until the app closes.
#[derive(Debug, Clone, Copy, Default)]
pub struct Mark {
    pub star: bool,
    pub archived: bool,
    pub trashed: bool,
    /// 0 is none, otherwise the label's place in `LABELS` plus one.
    pub label: u8,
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
    Sent,
    Chat,
    Contracts,
}

#[derive(Debug, Clone)]
pub enum Message {
    ToggleLinks(String),
    ConfirmLink(String),
    OpenLink(String),
    CopyText(String),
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
    SendNew,
    Tick(std::time::Instant),
    CopyAddress,
    Delivered(String, bool, Result<(), String>),
    Outbox(String, Result<Vec<api::Thread>, String>),
    Poll,
    AddAccount,
    CancelAdd,
    Switch(usize),
    Chat(chat::Msg),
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
    Threads(String, Result<Vec<api::Thread>, String>),
    Server(String),
    Company(String),
    Workspaces(String, Result<Vec<api::Opened>, String>),
    Invites(String, Result<Vec<api::Invite>, String>),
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
    Invitation(String, Result<api::Invitation, String>),
    ReloadInvitation,
    Waiting(String, Result<Vec<String>, String>),
    Join,
    Report(report::Msg),
    HideSwitching,
    Billing(billing::Msg),
    Invited(String, Result<Vec<api::Opened>, String>),
    JoinStep(u8),
    Agree(bool),
    Accept,
    Accepted(String, Result<(), String>),
    Joined,
    OpenItem(Option<Key>),
    Contract(contract::Msg),
    Agreements(agreements::Msg),
    FileDropped(std::path::PathBuf),
    Download(String),
    Downloaded(Result<String, String>),
    List(&'static str),
    Hover(Option<Key>),
    Star(Key),
    Archive(Key),
    Trash(Key),
    Label(Key),
    Restored(session::Reply),
    Retry,
    Activity,
    PinInput(String),
    SetPin,
    RemovePin,
    Unlock,
    ForgotPin,
    SkipStart,
    More,
    Team,
}

pub struct App {
    pub confirm_link: Option<String>,
    pub show_links: Option<String>,
    pub settings_search: String,
    pub workspace: String,
    pub compact: bool,
    pub counts: bool,
    pub size: &'static str,
    pub token: Option<String>,
    pub note_auth: String,
    pub tab: usize,
    pub snoozed: Vec<i64>,
    pub mine: Vec<i64>,
    pub mailbox: String,
    pub personal: bool,
    pub sending: bool,
    pub send_note: String,
    pub outbox: Vec<api::Thread>,
    /// The sent message picked on the Sent screen.
    pub sent_open: Option<Key>,
    pub list: &'static str,
    pub hover: Option<Key>,
    pub marks: std::collections::HashMap<Key, Mark>,
    pub more: bool,
    pub team_open: bool,
    /// Off where the workspace can't send mail.
    pub mail_on: bool,
    /// The company workspace's name; empty in the personal inbox.
    pub company_name: String,
    pub contract: contract::Draft,
    pub agreements: agreements::State,
    pub report: report::State,
    pub billing: billing::State,
    /// A workspace switch is still loading.
    pub switching: Option<std::time::Instant>,
    /// Where the last download went, or why it failed.
    pub saved_note: String,
    /// When the account menu opened, and how far the address has scrolled since.
    pub menu_since: Option<std::time::Instant>,
    pub scroll: usize,
    pub copied: bool,
    pub accounts: Vec<accounts::Account>,
    pub read: std::collections::HashSet<i64>,
    pub polling: bool,
    pub chat: chat::State,
    pub chat_polling: bool,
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
    pub notes: Vec<(i64, String)>,
    pub resolved: Vec<i64>,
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
    /// The sign-in that has an invitation waiting, and the workspace's name.
    pub invited: Option<(String, String)>,
    pub server: String,
    pub my_role: String,
    pub invite_note: String,
    pub notify: [[bool; 4]; 5],
    /// Set while the open account still has to accept its invitation.
    pub joining: Option<onboarding::Join>,
    pub lock: session::Lock,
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
            notes: Vec::new(),
            mailbox: String::new(),
            personal: false,
            sending: false,
            send_note: String::new(),
            outbox: Vec::new(),
            sent_open: None,
            list: "Sent",
            hover: None,
            marks: Default::default(),
            more: false,
            team_open: false,
            mail_on: true,
            company_name: String::new(),
            contract: Default::default(),
            agreements: Default::default(),
            report: Default::default(),
            billing: Default::default(),
            switching: None,
            saved_note: String::new(),
            menu_since: None,
            scroll: 0,
            copied: false,
            accounts: Vec::new(),
            read: Default::default(),
            polling: false,
            chat: Default::default(),
            chat_polling: false,
            resolved: Vec::new(),
            screen: Screen::SignIn,
            spacing: Spacing::DEFAULT,
            confirm_link: None,
            show_links: None,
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
            invited: None,
            server: api::load(),
            my_role: String::new(),
            invite_note: String::new(),
            notify: [[true, true, false, true]; 5],
            joining: None,
            lock: Default::default(),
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
        (0..self.mail.len())
            .filter(|&i| {
                let id = self.mail[i].id;
                if self.marks.get(&(false, id)).is_some_and(|m| m.archived || m.trashed) {
                    return false;
                }
                match folder {
                    "Assigned to me" => self.mine.contains(&id),
                    "Snoozed" => self.snoozed.contains(&id),
                    "Unassigned" => !self.mine.contains(&id) && !self.resolved.contains(&id),
                    "Resolved" => self.resolved.contains(&id),
                    _ => !self.resolved.contains(&id),
                }
            })
            .collect()
    }

    pub fn contract_of(&self, key: Key) -> &str {
        if key.0 {
            return self.outbox.iter().find(|m| m.id == key.1).map_or("", |m| &m.contract);
        }
        self.mail.iter().find(|m| m.id == key.1).map_or("", |m| &m.contract)
    }

    /// Whether a message belongs in one of the list pages.
    pub fn listed(&self, list: &str, key: Key) -> bool {
        let m = self.marks.get(&key).copied().unwrap_or_default();
        if list == "Trash" || m.trashed {
            return list == "Trash" && m.trashed;
        }
        match list {
            "Sent" => key.0 && !m.archived,
            "Starred" => m.star,
            "Archive" => m.archived,
            "All mail" => true,
            "Contract" => !self.contract_of(key).is_empty(),
            _ => m.label > 0 && ui::widgets::LABELS.get(m.label as usize - 1) == Some(&list),
        }
    }

    /// The ID of the open message.
    pub fn current(&self) -> Option<i64> {
        self.mail.get(self.selected).map(|m| m.id)
    }

    /// IDs of every message from the open sender, the open one first.
    pub fn conversation(&self) -> Vec<i64> {
        let Some(open) = self.mail.get(self.selected) else { return Vec::new() };
        let others = self.mail.iter().filter(|m| m.company == open.company && m.id != open.id);
        std::iter::once(open.id).chain(others.map(|m| m.id)).collect()
    }

    fn mark_read(&mut self) {
        for id in self.conversation() {
            self.read.insert(id);
            if let Some(m) = self.mail.iter_mut().find(|m| m.id == id) {
                m.unread = false;
            }
        }
    }

    pub fn company_workspace(&self) -> bool {
        !self.personal && !self.company_name.is_empty()
    }

    fn submit(&mut self, reply: bool) -> iced::Task<Message> {
        let Some(token) = self.token.clone() else { return iced::Task::none() };
        let (to, subject, body) = if reply {
            let Some(m) = self.mail.get(self.selected) else { return iced::Task::none() };
            let subject = if m.subject.starts_with("Re: ") { m.subject.clone() } else { format!("Re: {}", m.subject) };
            (m.company.clone(), subject, self.reply.clone())
        } else {
            (self.to.clone(), self.subject.clone(), self.body.text())
        };
        // A contract may go without a message; anything else needs one.
        let contract = !reply && self.company_workspace() && self.contract.on(&subject);
        if self.sending || !to.contains('@') || (!contract && body.trim().is_empty()) {
            return iced::Task::none();
        }
        let problem = match (&self.contract.file, contract) {
            (None, true) => Some("Attach the contract PDF, or untick Contract"),
            (Some(_), false) if !reply => Some("Tick Contract to send the PDF, or remove it"),
            (Some(_), true) if self.contract.role.trim().is_empty() || !self.contract.consent => Some("Give your signer role and tick consent"),
            _ => None,
        };
        if let Some(problem) = problem {
            self.send_note = problem.into();
            return iced::Task::none();
        }
        self.sending = true;
        self.send_note = "Sending...".into();
        let key = token.clone();
        let done = move |r| Message::Delivered(key.clone(), reply, r);
        match &self.contract.file {
            Some((_, pdf, _)) if contract => iced::Task::perform(
                api::send_contract(self.server.clone(), token, to, subject, body, self.contract.role.clone(), self.contract.consent, pdf.clone()),
                done,
            ),
            _ => iced::Task::perform(api::send(self.server.clone(), token, to, subject, body), done),
        }
    }

    /// Fetches the invitation for the open account, if it is still waiting to join.
    pub fn load_invitation(&mut self) -> iced::Task<Message> {
        let (Some(t), Some(join)) = (self.token.clone(), &mut self.joining) else { return iced::Task::none() };
        join.error.clear();
        let key = t.clone();
        iced::Task::perform(api::invitation(self.server.clone(), t), move |r| Message::Invitation(key.clone(), r))
    }

    pub fn ids(&self) -> Vec<usize> {
        self.in_folder(self.folder)
    }

    fn handle(&mut self, message: Message) -> iced::Task<Message> {
        self.check_idle();
        let task = self.route(message);
        self.persist();
        task
    }

    fn route(&mut self, message: Message) -> iced::Task<Message> {
        use iced::Task;
        if matches!(message, Message::Go(_) | Message::SignOut) {
            self.menu = false;
        }
        match message {
            message @ (Message::Restored(_) | Message::Retry | Message::Activity | Message::PinInput(_) | Message::SetPin | Message::RemovePin | Message::Unlock | Message::ForgotPin | Message::SkipStart) => return self.lock_update(message),
            Message::Download(id) => {
                if let Some(token) = self.token.clone() {
                    self.saved_note = "Downloading...".into();
                    return iced::Task::perform(api::download(self.server.clone(), token, id), Message::Downloaded);
                }
            }
            Message::Send if !self.note => return self.submit(true),
            Message::ToggleLinks(key) => {
                self.show_links = if self.show_links.as_ref() == Some(&key) { None } else { Some(key) };
            }
            Message::ConfirmLink(url) => self.confirm_link = Some(url),
            Message::OpenLink(url) => {
                self.confirm_link = None;
                let _ = open::that_detached(url);
            }
            Message::CopyText(value) => return iced::clipboard::write(value),
            Message::CopyAddress => {
                self.copied = true;
                return iced::clipboard::write(self.mailbox.clone());
            }
            Message::SendNew => return self.submit(false),
            Message::Delivered(key, reply, result) => {
                if self.token.as_ref() != Some(&key) {
                    if let (Ok(()), Some(a)) = (&result, self.accounts.iter_mut().find(|a| a.token.as_ref() == Some(&key))) {
                        a.sent_while_away(reply);
                    }
                    return Task::none();
                }
                self.sending = false;
                match result {
                    Ok(()) => {
                        if reply {
                            self.reply.clear();
                        } else {
                            self.update(Message::Discard);
                        }
                        self.send_note = "Sent".into();
                        // Mail to yourself or a teammate is already in the inbox.
                        return accounts::both(&self.server, &key);
                    }
                    Err(e) => self.send_note = e,
                }
            }
            Message::Chat(msg) => return self.chat_update(msg),
            Message::Agreements(msg) => return self.agreements_update(msg),
            Message::Go(Screen::Contracts) => return self.open_contracts(),
            Message::Go(Screen::Chat) => return self.open_chat(),
            Message::Go(Screen::Sent) => {
                self.update(Message::List("Sent"));
                if let Some(t) = self.token.clone() {
                    let key = t.clone();
                    return Task::perform(api::sent(self.server.clone(), t), move |r| Message::Outbox(key.clone(), r));
                }
            }
            Message::Outbox(key, result) if self.token.as_ref() == Some(&key) => match result {
                Ok(list) => self.outbox = list,
                Err(e) => self.send_note = e,
            },
            Message::Outbox(key, result) => {
                if let (Ok(list), Some(a)) = (result, self.accounts.iter_mut().find(|a| a.token.as_ref() == Some(&key))) {
                    a.outbox = list;
                }
            }
            Message::Poll => {
                let signed_in = self.token.iter().map(|t| accounts::both(&self.server, t));
                let parked = self.accounts.iter().filter_map(|a| a.token.as_ref().map(|t| accounts::both(&a.server, t)));
                let checks: Vec<_> = signed_in.chain(parked).collect();
                let contracts = if self.screen == Screen::Contracts { self.load_contracts() } else { Task::none() };
                return Task::batch(checks).chain(Task::batch([contracts, self.check_invitations(), self.lock_update(Message::Retry), accounts::wait()]));
            }
            Message::Waiting(key, Ok(names)) => match names.into_iter().next() {
                Some(name) => self.invited = Some((key, name)),
                None => {
                    if self.invited.as_ref().is_some_and(|i| i.0 == key) {
                        self.invited = None;
                    }
                }
            },
            Message::Waiting(..) => {}
            Message::Join => return self.join_invitation(),
            Message::Report(m) => return report::update(self, m),
            Message::HideSwitching => self.switching = None,
            Message::Billing(m) => return billing::update(self, m),
            Message::Go(Screen::Settings) => {
                self.update(Message::Go(Screen::Settings));
                return billing::load(self);
            }
            Message::Invited(key, Ok(list)) => {
                self.add_companies(&key, list);
                self.invited = None;
                return self.show_invitation();
            }
            Message::Invited(_, Err(e)) => eprintln!("Could not open the invitation: {e}"),
            Message::Switch(i) => return self.switch_to(i),
            Message::CancelAdd => return self.switch_to(self.accounts.len().saturating_sub(1)),
            Message::AddAccount => self.add_account(),
            Message::Folder(f) => {
                self.update(Message::Folder(f));
                // Opening a folder also checks for new mail.
                if let Some(t) = self.token.clone() {
                    return accounts::fetch(&self.server, &t);
                }
            }
            Message::RequestCode => match api::check(&self.server) {
                Ok(server) => {
                    api::save(api::base(&server));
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
                    api::save(api::base(&server));
                    self.server = server.clone();
                    self.note_auth = "Finish signing in in your browser...".into();
                    return Task::perform(api::google(server), Message::Verified);
                }
                Err(e) => self.note_auth = e,
            },
            Message::Verified(Ok((token, me))) => {
                // A late sign-in must not overwrite whoever is open now.
                self.add_account();
                // Signing in to a parked account again replaces its old session.
                self.accounts.retain(|a| a.mailbox != me.mailbox);
                self.email = me.email;
                self.folder = "Inbox";
                self.read.clear();
                self.token = Some(token.clone());
                self.workspace = me.workspace;
                self.my_role = me.role;
                self.mailbox = me.mailbox;
                self.personal = me.personal;
                self.mail_on = me.mail;
                self.company_name = me.name;
                self.sent_open = None;
                self.marks.clear();
                self.list = "Sent";
                self.outbox.clear();
                self.send_note.clear();
                self.sending = false;
                self.to.clear();
                self.contract = Default::default();
                self.subject.clear();
                self.body = text_editor::Content::new();
                self.pending.clear();
                self.mail.clear();
                self.snoozed.clear();
                self.mine.clear();
                self.resolved.clear();
                self.notes.clear();
                self.reply.clear();
                self.load_error.clear();
                self.selected = 0;
                self.invite_note.clear();
                self.note_auth.clear();
                self.screen = Screen::Support;
                self.chat = Default::default();
                self.agreements = Default::default();
                self.report = Default::default();
                self.billing = Default::default();
                self.joining = me.pending.then(Default::default);
                let mut first = if me.pending { self.load_invitation() } else { accounts::both(&self.server, &token) };
                if me.personal {
                    let key = token.clone();
                    let companies = Task::perform(api::workspaces(self.server.clone(), token.clone()), move |r| Message::Workspaces(key.clone(), r));
                    first = Task::batch([first, companies]);
                }
                if !me.personal && !me.pending && self.my_role == "Owner" {
                    first = Task::batch([first, report::load(self.server.clone(), token.clone(), true)]);
                }
                // One timer serves every account.
                if !std::mem::replace(&mut self.polling, true) {
                    return Task::batch([first, accounts::wait()]);
                }
                return first;
            }
            // An older server has no list, and the personal inbox works without one.
            Message::Workspaces(key, result) => {
                if let Ok(list) = result {
                    self.add_companies(&key, list);
                }
            }
            Message::Invitation(key, result) if self.token.as_ref() == Some(&key) => {
                if let Some(join) = &mut self.joining {
                    match result {
                        Ok(info) => join.info = Some(info),
                        Err(e) => join.error = e,
                    }
                }
            }
            Message::ReloadInvitation => return self.load_invitation(),
            Message::Accept => {
                if let (Some(t), Some(join)) = (self.token.clone(), &mut self.joining) {
                    if let (Some(info), true, false) = (&join.info, join.agreed, join.busy) {
                        let version = info.version;
                        join.busy = true;
                        join.error.clear();
                        let key = t.clone();
                        return Task::perform(api::accept(self.server.clone(), t, version), move |r| Message::Accepted(key.clone(), r));
                    }
                }
            }
            Message::Accepted(key, result) if self.token.as_ref() == Some(&key) => {
                if let Some(join) = &mut self.joining {
                    join.busy = false;
                    match result {
                        Ok(()) => join.step = 2,
                        Err(e) => {
                            // The policy may have changed, so read it again.
                            join.agreed = false;
                            join.error = e.clone();
                            if e.starts_with("The policy changed") {
                                if let Some(t) = self.token.clone() {
                                    return Task::perform(api::invitation(self.server.clone(), t), move |r| Message::Invitation(key.clone(), r));
                                }
                            }
                        }
                    }
                }
            }
            // Replies for an account that is no longer open. It asks again when reopened.
            Message::Invitation(..) | Message::Accepted(..) => {}
            Message::Joined => {
                self.joining = None;
                self.screen = Screen::Support;
                if let Some(t) = self.token.clone() {
                    return accounts::both(&self.server, &t);
                }
            }
            Message::Threads(key, result) if self.token.as_ref() == Some(&key) => match {
                // An owner's workspace also waits for its report, unless the mail failed.
                if result.is_err() || self.personal || self.my_role != "Owner" {
                    self.switching = None;
                }
                result
            } {
                Ok(list) => {
                    self.load_error.clear();
                    let open = self.current();
                    self.mail = accounts::messages(list, &self.read);
                    self.selected = self.mail.iter().position(|m| Some(m.id) == open).unwrap_or(0);
                }
                Err(e) if e == "Signed out" => {
                    self.token = None;
                    if !self.accounts.is_empty() {
                        return self.switch_to(0);
                    }
                    self.mail.clear();
                    self.pending.clear();
                    self.screen = Screen::MagicLink;
                    self.note_auth = e;
                }
                Err(e) => self.load_error = e,
            },
            // A reply for a parked account. Anything from a signed-out one is dropped.
            Message::Threads(key, result) => {
                if let Some(i) = self.accounts.iter().position(|a| a.token.as_ref() == Some(&key)) {
                    match result {
                        Ok(list) => {
                            let a = &mut self.accounts[i];
                            a.mail = accounts::messages(list, &a.read);
                        }
                        Err(e) if e == "Signed out" => {
                            self.accounts.remove(i);
                        }
                        Err(_) => {}
                    }
                }
            }
            Message::CodeSent(Err(e)) | Message::Verified(Err(e)) => self.note_auth = e,
            Message::SignOut => {
                self.switching = None;
                if let Some(t) = self.token.take() {
                    self.screen = Screen::MagicLink;
                    self.code.clear();
                    self.note_auth.clear();
                    self.pending.clear();
                    self.mail.clear();
                    self.my_role.clear();
                    self.joining = None;
                    let out = Task::perform(api::logout(self.server.clone(), t), |_| Message::SignedOut);
                    if !self.accounts.is_empty() {
                        return Task::batch([out, self.switch_to(0)]);
                    }
                    return out;
                }
            }
            Message::Go(Screen::Inbox) | Message::Go(Screen::Support) => {
                let target = match message {
                    Message::Go(s) => s,
                    _ => Screen::Support,
                };
                self.screen = target;
                if let Some(t) = self.token.clone() {
                    return accounts::fetch(&self.server, &t);
                }
            }
            Message::Go(Screen::Members) => {
                self.screen = Screen::Members;
                if let (Some(t), true) = (self.token.clone(), self.manages()) {
                    let key = t.clone();
                    return Task::perform(api::invites(self.server.clone(), t), move |r| Message::Invites(key.clone(), r));
                }
            }
            Message::Invite => {
                if let Some(t) = self.token.clone() {
                    let email = self.invite.trim().to_string();
                    let key = t.clone();
                    return Task::perform(api::invite(self.server.clone(), t, email, self.invite_role), move |r| Message::Invites(key.clone(), r));
                }
            }
            Message::Revoke(i) => {
                if let (Some(t), Some(p)) = (self.token.clone(), self.pending.get(i)) {
                    let key = t.clone();
                    return Task::perform(api::revoke(self.server.clone(), t, p.email.clone()), move |r| Message::Invites(key.clone(), r));
                }
            }
            Message::Invites(key, result) if self.token.as_ref() == Some(&key) => match result {
                Ok(list) => {
                    self.pending = list;
                    self.invite.clear();
                    self.invite_note.clear();
                }
                Err(e) => self.invite_note = e,
            },
            Message::Invites(..) => {}
            other => self.update(other),
        }
        Task::none()
    }

    fn update(&mut self, message: Message) {
        match message {
            // Handled by `session`.
            Message::Restored(_) | Message::Retry | Message::Activity | Message::PinInput(_) | Message::SetPin | Message::RemovePin | Message::Unlock | Message::ForgotPin | Message::SkipStart => {}
            Message::ReplyText(v) => self.reply = v,
            Message::NoteMode(v) => self.note = v,
            Message::Send => {
                if !self.reply.trim().is_empty() {
                    if let Some(id) = self.current() {
                        self.notes.push((id, std::mem::take(&mut self.reply)));
                    }
                }
            }
            Message::Resolve => toggle_all(&self.conversation(), &mut self.resolved),
            Message::Go(s) => self.screen = s,
            Message::ToggleDark => theme::colors::toggle(),
            Message::Email(v) => self.email = v,
            Message::Code(v) => self.code = v.chars().filter(char::is_ascii_digit).take(6).collect(),
            Message::Open(i) => {
                if let Some(item) = self.mail.get_mut(i) {
                    item.unread = false;
                }
                self.selected = i;
                self.mark_read();
                self.reply.clear();
                self.send_note.clear();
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
            Message::Menu => {
                self.menu = !self.menu;
                self.menu_since = None;
                self.scroll = 0;
                self.copied = false;
            }
            Message::Tick(now) if self.menu => {
                let open = now.duration_since(*self.menu_since.get_or_insert(now)).as_millis();
                // Hold the start of the address for a moment, then move one letter at a time.
                self.scroll = (open.saturating_sub(1500) / 220) as usize;
            }
            // Only redraws the startup screen.
            Message::Tick(_) => {}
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
                        self.read.insert(item.id);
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
                self.contract = Default::default();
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
            Message::Snooze => toggle_all(&self.conversation(), &mut self.snoozed),
            Message::Assign => toggle_all(&self.conversation(), &mut self.mine),
            Message::JoinStep(step) => {
                if let Some(join) = &mut self.joining {
                    join.step = step;
                    join.error.clear();
                }
            }
            Message::Agree(v) => {
                if let Some(join) = &mut self.joining {
                    join.agreed = v;
                }
            }
            Message::Invitation(..)
            | Message::ReloadInvitation
            | Message::Accept
            | Message::Accepted(..)
            | Message::Joined
            | Message::RequestCode
            | Message::CodeSent(_)
            | Message::VerifyCode
            | Message::Google
            | Message::Verified(_)
            | Message::Threads(..)
            | Message::Poll
            | Message::Chat(_)
            | Message::Agreements(_)
            | Message::Switch(_)
            | Message::Waiting(..)
            | Message::Join
            | Message::Report(_)
            | Message::HideSwitching
            | Message::Billing(_)
            | Message::Invited(..)
            | Message::Workspaces(..)
            | Message::Download(..)
            | Message::AddAccount
            | Message::CancelAdd
            | Message::SignOut
            | Message::SignedOut
            | Message::Invite
            | Message::Revoke(_)
            | Message::Invites(..)
            | Message::SendNew
            | Message::CopyAddress
            | Message::Delivered(..)
            | Message::Outbox(..) => {}
            Message::OpenItem(k) => {
                self.sent_open = k;
                self.saved_note.clear();
            }
            Message::Contract(m) => self.contract.update(m),
            Message::FileDropped(path) => self.contract.attach(path),
            Message::Downloaded(r) => self.saved_note = r.unwrap_or_else(|e| e),
            Message::List(name) => {
                self.list = name;
                self.sent_open = None;
                self.hover = None;
                self.screen = Screen::Sent;
            }
            Message::Hover(k) => self.hover = k,
            Message::Star(k) => self.marks.entry(k).or_default().star ^= true,
            Message::Archive(k) => self.marks.entry(k).or_default().archived ^= true,
            Message::Trash(k) => self.marks.entry(k).or_default().trashed ^= true,
            Message::Label(k) => {
                let m = self.marks.entry(k).or_default();
                m.label = (m.label + 1) % (ui::widgets::LABELS.len() as u8 + 1);
            }
            Message::More => self.more = !self.more,
            Message::Team => self.team_open = !self.team_open,
            Message::Server(v) => self.server = v,
            Message::Company(v) => self.server = api::at(&self.server, &v),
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
                    self.to = item.company.clone();
                    self.subject = format!("Re: {}", item.subject);
                    self.body = text_editor::Content::new();
                    self.saved = false;
                    self.screen = Screen::Compose;
                }
            }
            Message::To(v) => {
                self.send_note.clear();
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
                markup::type_into(&mut self.body, a);
            }
            Message::SaveDraft => self.saved = true,
            Message::InviteEmail(v) => self.invite = v,
            Message::Notify(e, c, v) => self.notify[e][c] = v,
            Message::ToggleLinks(_) | Message::ConfirmLink(_) | Message::OpenLink(_) | Message::CopyText(_) => {}
        }
    }

    fn view(&self) -> Element<'_, Message> {
        if self.lock.locked {
            return lock::view(self);
        }
        if self.lock.starting && self.token.is_none() {
            return splash::view(self);
        }
        if let Some(since) = self.switching {
            return splash::switching(self, since);
        }
        // Signed out: only the login screens can be shown, whatever `screen` says.
        if self.token.is_none() {
            if self.accounts.is_empty() {
                return signin::view(self);
            }
            let back = iced::widget::button(iced::widget::text("\u{2190} Back to my account").size(13))
                .padding([8, 14])
                .style(ui::widgets::soft(true))
                .on_press(Message::CancelAdd);
            return iced::widget::stack![signin::view(self), iced::widget::container(back).padding(16)].into();
        }
        if let Some(join) = &self.joining {
            return onboarding::view(self, join);
        }
        let page = match self.screen {
            Screen::SignIn | Screen::MagicLink | Screen::Verify => support::view(self),
            Screen::Support => support::view(self),
            Screen::Inbox => inbox::view(self),
            Screen::Compose => compose::view(self),
            Screen::Members => members::view(self),
            Screen::Sent => sent::view(self),
            Screen::Chat => chat::view(self),
            Screen::Contracts => contracts::view(self),
            Screen::Settings => settings::view(self),
        };
        let hidden = (self.collapsed && matches!(self.screen, Screen::Support | Screen::Sent))
            || (self.screen == Screen::Contracts && self.agreements.full);
        let layout = if hidden { row![page] } else { row![ui::widgets::sidebar(self), page] };
        let layout: Element<'_, Message> = layout.into();
        let layout: Element<'_, Message> = match &self.invited {
            Some((_, name)) => {
                let join = iced::widget::button(iced::widget::text(format!("Join {name}")).size(13))
                    .padding([8, 16])
                    .style(ui::widgets::soft(true))
                    .on_press(Message::Join);
                let note = iced::widget::text(format!("You're invited to {name}.")).size(14);
                iced::widget::column![row![note, join].spacing(12).padding([8, 16]).align_y(iced::Center), layout].into()
            }
            None => layout,
        };
        let modal = if self.screen == Screen::Contracts { contracts::modal(self) } else { None };
        let screen: Element<'_, Message> = if let Some(modal) = modal {
            iced::widget::stack![layout, modal].into()
        } else if self.report.open {
            iced::widget::stack![layout, report::modal(self)].into()
        } else if self.menu {
            iced::widget::stack![layout, ui::widgets::menu::menu(self)].into()
        } else {
            layout
        };
        screen
    }

    /// Redraws only while an address that needs scrolling is on screen.
    fn subscription(&self) -> iced::Subscription<Message> {
        let drops = if !self.lock.locked && self.screen == Screen::Compose && self.company_workspace() {
            iced::event::listen_with(|event, _, _| match event {
                iced::Event::Window(iced::window::Event::FileDropped(path)) => Some(Message::FileDropped(path)),
                _ => None,
            })
        } else {
            iced::Subscription::none()
        };
        let splash = self.lock.starting && !self.lock.locked;
        let marquee = if splash || self.switching.is_some() || (self.menu && self.mailbox.chars().count() > ui::widgets::menu::ADDRESS_WIDTH) {
            iced::window::frames().map(Message::Tick)
        } else {
            iced::Subscription::none()
        };
        // Input is only watched while there is a PIN to lock with.
        let activity = if self.lock.enabled() && !self.lock.locked {
            iced::event::listen_with(|event, _, _| match event {
                iced::Event::Keyboard(_) | iced::Event::Mouse(_) | iced::Event::Touch(_) => Some(Message::Activity),
                _ => None,
            })
        } else {
            iced::Subscription::none()
        };
        iced::Subscription::batch([drops, marquee, activity])
    }

    fn theme(&self) -> iced::Theme {
        theme::colors::theme()
    }
}

/// Marks a whole conversation, or clears it if the open message is already marked.
fn toggle_all(ids: &[i64], list: &mut Vec<i64>) {
    let Some(first) = ids.first() else { return };
    let marked = list.contains(first);
    list.retain(|x| !ids.contains(x));
    if !marked {
        list.extend_from_slice(ids);
    }
}
