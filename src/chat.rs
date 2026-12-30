//! Chat page: direct chats, groups, broadcast groups and call links.
use crate::api;
use crate::team::{self, Team, STATUSES};
use crate::theme::colors::{ink, muted, TEAL};
use crate::ui::widgets::*;
use crate::{App, Message, Screen};
use iced::widget::{button, checkbox, column, container, row, scrollable, space, text, text_editor, text_input};
use iced::{Center, Element, Fill, Task};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

const CALL_BASE: &str = "https://meet.jit.si/mailroom-";
const VOICE_ONLY: &str = "#config.startWithVideoMuted=true";
/// The server accepts only these.
const REACTIONS: [&str; 4] = ["👍", "❤️", "😂", "🎉"];

#[derive(Default)]
pub struct State {
    groups: Vec<api::Group>,
    open: Option<i64>,
    draft: text_editor::Content,
    creating: bool,
    name: String,
    members: String,
    /// Everyone in the workspace who can be picked, and who is picked.
    people: Vec<String>,
    picked: BTreeSet<String>,
    broadcast: bool,
    busy: bool,
    /// A message on its way: group, text, and whether the server has it.
    sending: Option<(i64, String, bool)>,
    note: String,
    /// The message whose actions are showing, being edited, or awaiting an unsend confirmation.
    menu: Option<i64>,
    editing: Option<i64>,
    unsending: Option<i64>,
    /// The member list is open; who is being typed in; whether delete was pressed once.
    /// Changes not yet confirmed, and a count that marks older refreshes as out of date.
    acting: u32,
    version: u64,
    /// When the refresh still in flight began.
    loading: Option<Instant>,
    roster: bool,
    /// What the server says I may do in the chat whose member list is open.
    access: api::Access,
    adding: String,
    deleting: bool,
    team: Team,
    typed: Option<Instant>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tick,
    Loaded(String, u64, Result<Vec<api::Group>, String>),
    Open(i64),
    Draft(text_editor::Action),
    Send,
    Menu(i64),
    Edit(i64),
    CancelEdit,
    Roster,
    Adding(String),
    AddMember,
    Access(i64, Result<api::Access, String>),
    RemoveMember(String),
    DeleteChat,
    Unsend(i64),
    React(i64, &'static str),
    Acted(String, Result<(), String>),
    /// Account, call link to open, result.
    Posted(String, Option<String>, Result<(), String>),
    New,
    Name(String),
    Members(String),
    Broadcast(bool),
    People(String, Result<Vec<String>, String>),
    Pick(String, bool),
    Create,
    Created(String, Result<i64, String>),
    Call(bool),
    OpenLink(String),
    Join,
    Leave,
    NextStatus,
    Pause,
    Seen(i64, Result<Vec<api::Seen>, String>),
    Tab(bool),
    Folders(i64, Result<Vec<api::Item>, String>),
    Toggle(i64),
    TopLevel,
    Sort(bool),
    ItemName(String),
    ItemLink(String),
    AddItem,
    Remove(i64),
    Changed(String, Result<(), String>),
}

/// The call link in a message, only if it is one this app makes. Other links are never opened.
fn call_link(body: &str) -> Option<&str> {
    let link = body.strip_prefix("Video call: ").or_else(|| body.strip_prefix("Voice call: "))?;
    let room = link.strip_prefix(CALL_BASE)?;
    let room = room.strip_suffix(VOICE_ONLY).unwrap_or(room);
    (!room.is_empty() && room.chars().all(|c| c.is_ascii_alphanumeric())).then_some(link)
}

/// One line for the chat list. Call messages show their kind, not the room address.
fn preview(body: &str) -> String {
    match call_link(body).and_then(|_| body.split_once(": ")) {
        Some((kind, _)) => kind.to_string(),
        None => body.split_whitespace().collect::<Vec<_>>().join(" "),
    }
}

fn iced_json(fields: &[(&str, &str)]) -> ureq::serde_json::Value {
    ureq::serde_json::Value::Object(fields.iter().map(|(k, v)| (k.to_string(), (*v).into())).collect())
}

/// A message with its reactions and, when opened, what can be done with it.
fn message<'a>(chat: &State, p: &'a api::Post, mine: bool, body: Element<'a, Message>) -> Element<'a, Message> {
    let chip = |label: String, on: bool, msg: Msg| {
        button(text(label).size(12).shaping(text::Shaping::Advanced)).padding([3, 8]).style(soft(on)).on_press(Message::Chat(msg))
    };
    let mut out = column![body].spacing(6);
    if p.id == 0 {
        return out.into();
    }
    let mut under = row![].spacing(4).align_y(Center);
    for (emoji, count, own) in &p.reactions {
        if let Some(known) = REACTIONS.iter().find(|e| **e == emoji.as_str()) {
            under = under.push(chip(format!("{emoji} {count}"), *own, Msg::React(p.id, known)));
        }
    }
    if p.edited {
        under = under.push(text("edited").size(11).color(muted()));
    }
    if p.edited || !p.reactions.is_empty() {
        out = out.push(under);
    }
    if chat.menu == Some(p.id) {
        let mut actions = row![].spacing(4);
        for emoji in REACTIONS {
            actions = actions.push(chip(emoji.to_string(), false, Msg::React(p.id, emoji)));
        }
        out = out.push(actions);
        if mine {
            let label = if chat.unsending == Some(p.id) { "Confirm unsend" } else { "Unsend" };
            let mut own = row![].spacing(4);
            if call_link(&p.body).is_none() {
                own = own.push(chip("Edit".into(), false, Msg::Edit(p.id)));
            }
            out = out.push(own.push(chip(label.into(), false, Msg::Unsend(p.id))));
        }
    }
    // Right-click opens and closes the actions, so messages carry no extra buttons.
    iced::widget::mouse_area(out).on_right_press(Message::Chat(Msg::Menu(p.id))).into()
}

fn load(server: &str, token: &str, version: u64) -> Task<Message> {
    let key = token.to_string();
    Task::perform(api::groups(server.to_string(), key.clone()), move |r| Message::Chat(Msg::Loaded(key.clone(), version, r)))
}

fn self_sending(app: &App, group: i64) -> Option<&(i64, String, bool)> {
    app.chat.sending.as_ref().filter(|s| s.0 == group)
}

fn wait() -> Task<Message> {
    let (done, wait) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        let _ = done.send(());
    });
    Task::perform(wait, |_| Message::Chat(Msg::Tick))
}

impl App {
    /// Checks in to the open group and fetches who else is there, plus its folders if shown.
    fn live(&self) -> Task<Message> {
        let (Some(token), Some(group)) = (self.token.clone(), self.chat.open) else { return Task::none() };
        let t = &self.chat.team;
        let typing = self.chat.typed.is_some_and(|at| at.elapsed() < Duration::from_secs(5));
        let beat = Task::perform(
            api::presence(self.server.clone(), token.clone(), group, !t.left, STATUSES[t.status], typing),
            move |r| Message::Chat(Msg::Seen(group, r)),
        );
        if !t.folders_tab {
            return beat;
        }
        let folders = Task::perform(api::folders(self.server.clone(), token, group), move |r| Message::Chat(Msg::Folders(group, r)));
        Task::batch([beat, folders])
    }

    pub fn open_chat(&mut self) -> Task<Message> {
        self.screen = Screen::Chat;
        self.chat.note.clear();
        let Some(token) = self.token.clone() else { return Task::none() };
        let first = load(&self.server, &token, self.chat.version);
        // One timer, which stops by itself once the page is left.
        if std::mem::replace(&mut self.chat_polling, true) {
            first
        } else {
            Task::batch([first, wait()])
        }
    }

    fn post(&mut self, body: String, call: Option<String>) -> Task<Message> {
        let (Some(token), Some(group)) = (self.token.clone(), self.chat.open) else { return Task::none() };
        if self.chat.busy || body.trim().is_empty() {
            return Task::none();
        }
        self.chat.busy = true;
        self.chat.note.clear();
        if call.is_none() {
            self.chat.sending = Some((group, body.trim().to_string(), false));
            self.chat.draft = text_editor::Content::new();
        }
        let key = token.clone();
        Task::perform(api::post_message(self.server.clone(), token, group, body), move |r| {
            Message::Chat(Msg::Posted(key.clone(), call.clone(), r))
        })
    }

    fn open_post(&mut self, post: i64) -> Option<&mut api::Post> {
        let open = self.chat.open;
        self.chat.groups.iter_mut().find(|g| Some(g.id) == open)?.posts.iter_mut().find(|p| p.id == post)
    }

    fn act(&mut self, method: &'static str, tail: String, body: ureq::serde_json::Value) -> Task<Message> {
        let (Some(token), Some(group)) = (self.token.clone(), self.chat.open) else { return Task::none() };
        let key = token.clone();
        self.chat.acting += 1;
        let path = format!("/groups/{group}/messages/{tail}");
        Task::perform(api::message_action(self.server.clone(), token, method, path, body), move |r| {
            Message::Chat(Msg::Acted(key.clone(), r))
        })
    }

    fn manage(&mut self, method: &'static str, tail: &str, body: ureq::serde_json::Value) -> Task<Message> {
        let (Some(token), Some(group)) = (self.token.clone(), self.chat.open) else { return Task::none() };
        let key = token.clone();
        self.chat.acting += 1;
        Task::perform(api::message_action(self.server.clone(), token, method, format!("/groups/{group}{tail}"), body), move |r| {
            Message::Chat(Msg::Acted(key.clone(), r))
        })
    }

    fn fetch_access(&self) -> Task<Message> {
        let (Some(token), Some(group)) = (self.token.clone(), self.chat.open) else { return Task::none() };
        Task::perform(api::access(self.server.clone(), token, group), move |r| Message::Chat(Msg::Access(group, r)))
    }

    fn close_open_chat(&mut self) {
        let open = self.chat.open.take();
        self.chat.groups.retain(|g| Some(g.id) != open);
        (self.chat.roster, self.chat.deleting) = (false, false);
    }

    pub fn chat_update(&mut self, msg: Msg) -> Task<Message> {
        // Answers that belong to another account are dropped.
        let mine = |key: &String| self.token.as_ref() == Some(key);
        match msg {
            Msg::Tick => match (&self.screen, self.token.clone()) {
                (Screen::Chat, Some(_)) if self.chat.team.paused => return wait(),
                (Screen::Chat, Some(t)) => {
                    if self.chat.loading.is_some_and(|at| at.elapsed() < Duration::from_secs(10)) {
                        return wait();
                    }
                    self.chat.loading = Some(Instant::now());
                    return Task::batch([load(&self.server, &t, self.chat.version), self.live(), wait()]);
                }
                _ => self.chat_polling = false,
            },
            // A refresh that may predate a change would bring back what was just removed.
            Msg::Loaded(key, version, _) if mine(&key) && (self.chat.acting > 0 || version != self.chat.version) => self.chat.loading = None,
            Msg::Loaded(key, _, result) if mine(&key) => match result {
                Ok(groups) => {
                    self.chat.loading = None;
                    self.chat.groups = groups;
                    // Removed by someone else, or deleted.
                    if self.chat.open.is_some_and(|id| !self.chat.groups.iter().any(|g| g.id == id)) {
                        self.chat.open = None;
                        self.chat.roster = false;
                    }
                    if self.chat.sending.as_ref().is_some_and(|s| s.2) {
                        self.chat.sending = None;
                    }
                    if self.chat.open.is_none() {
                        self.chat.open = self.chat.groups.first().map(|g| g.id);
                        return self.live();
                    }
                }
                Err(e) => self.chat.note = e,
            },
            Msg::Open(id) => {
                self.chat.open = Some(id);
                self.chat.creating = false;
                (self.chat.menu, self.chat.editing, self.chat.unsending) = (None, None, None);
                (self.chat.roster, self.chat.deleting) = (false, false);
                self.chat.adding.clear();
                self.chat.draft = text_editor::Content::new();
                self.chat.note.clear();
                self.chat.typed = None;
                // Live settings carry over; what was loaded for the last group does not.
                let old = std::mem::take(&mut self.chat.team);
                self.chat.team = Team { left: old.left, paused: old.paused, status: old.status, newest_first: old.newest_first, ..Default::default() };
                return self.live();
            }
            Msg::Draft(action) => {
                crate::markup::type_into(&mut self.chat.draft, action);
                self.chat.typed = Some(Instant::now());
            }
            Msg::Join => {
                self.chat.team.left = false;
                return self.live();
            }
            Msg::Leave => {
                self.chat.team.left = true;
                return self.live();
            }
            Msg::NextStatus => {
                self.chat.team.status = (self.chat.team.status + 1) % STATUSES.len();
                return self.live();
            }
            Msg::Pause => self.chat.team.paused = !self.chat.team.paused,
            Msg::Seen(group, Ok(seen)) if self.chat.open == Some(group) => self.chat.team.seen = seen,
            Msg::Folders(group, Ok(items)) if self.chat.open == Some(group) => self.chat.team.items = items,
            Msg::Seen(..) | Msg::Folders(..) => {}
            Msg::Tab(folders) => {
                self.chat.team.folders_tab = folders;
                return self.live();
            }
            Msg::Toggle(id) => {
                if !self.chat.team.open.remove(&id) {
                    self.chat.team.open.insert(id);
                }
                self.chat.team.into = id;
            }
            Msg::TopLevel => self.chat.team.into = 0,
            Msg::Sort(newest) => self.chat.team.newest_first = newest,
            Msg::ItemName(v) => self.chat.team.name = v,
            Msg::ItemLink(v) => self.chat.team.link = v,
            Msg::AddItem => {
                let (Some(token), Some(group)) = (self.token.clone(), self.chat.open) else { return Task::none() };
                if self.chat.busy || self.chat.team.name.trim().is_empty() {
                    return Task::none();
                }
                self.chat.busy = true;
                let key = token.clone();
                let t = &self.chat.team;
                return Task::perform(
                    api::add_item(self.server.clone(), token, group, t.into, t.name.clone(), t.link.clone()),
                    move |r| Message::Chat(Msg::Changed(key.clone(), r)),
                );
            }
            Msg::Remove(item) => {
                let (Some(token), Some(group)) = (self.token.clone(), self.chat.open) else { return Task::none() };
                if self.chat.team.into == item {
                    self.chat.team.into = 0;
                }
                let key = token.clone();
                return Task::perform(api::remove_item(self.server.clone(), token, group, item), move |r| {
                    Message::Chat(Msg::Changed(key.clone(), r))
                });
            }
            Msg::Changed(key, result) if mine(&key) => {
                self.chat.busy = false;
                match result {
                    Ok(()) => {
                        self.chat.note.clear();
                        self.chat.team.name.clear();
                        self.chat.team.link.clear();
                        return self.live();
                    }
                    Err(e) => self.chat.note = e,
                }
            }
            Msg::Changed(..) => {}
            Msg::Send => {
                let Some(post) = self.chat.editing else { return self.post(self.chat.draft.text(), None) };
                let body = self.chat.draft.text().trim().to_string();
                if body.is_empty() {
                    return Task::none();
                }
                self.chat.editing = None;
                self.chat.draft = text_editor::Content::new();
                if let Some(p) = self.open_post(post) {
                    (p.body, p.edited) = (body.clone(), true);
                }
                return self.act("PATCH", format!("{post}"), iced_json(&[("body", &body)]));
            }
            Msg::Roster => {
                self.chat.roster = !self.chat.roster;
                self.chat.deleting = false;
                self.chat.note.clear();
                self.chat.access = Default::default();
                if self.chat.roster {
                    return self.fetch_access();
                }
            }
            Msg::Access(group, result) if self.chat.open == Some(group) => match result {
                Ok(access) => self.chat.access = access,
                Err(e) => self.chat.note = format!("Couldn't load permissions: {e}"),
            },
            Msg::Access(..) => {}
            Msg::Adding(v) => self.chat.adding = v,
            Msg::AddMember => {
                let address = self.chat.adding.trim().to_string();
                if address.is_empty() {
                    return Task::none();
                }
                self.chat.adding.clear();
                return self.manage("POST", "/members", iced_json(&[("address", &address)]));
            }
            Msg::RemoveMember(address) => {
                let leaving = address == self.mailbox;
                let task = self.manage("DELETE", "/members", iced_json(&[("address", &address)]));
                if leaving {
                    self.close_open_chat();
                }
                return task;
            }
            Msg::DeleteChat => {
                if !std::mem::replace(&mut self.chat.deleting, true) {
                    return Task::none();
                }
                let task = self.manage("DELETE", "", iced_json(&[]));
                self.close_open_chat();
                return task;
            }
            Msg::Menu(post) => {
                self.chat.menu = (self.chat.menu != Some(post)).then_some(post);
                self.chat.unsending = None;
            }
            Msg::Edit(post) => {
                if let Some(body) = self.open_post(post).map(|p| p.body.clone()) {
                    self.chat.draft = text_editor::Content::with_text(&body);
                    self.chat.editing = Some(post);
                    self.chat.menu = None;
                }
            }
            Msg::CancelEdit => {
                self.chat.editing = None;
                self.chat.draft = text_editor::Content::new();
            }
            Msg::Unsend(post) => {
                // The first press asks, the second one does it.
                if self.chat.unsending != Some(post) {
                    self.chat.unsending = Some(post);
                    return Task::none();
                }
                (self.chat.unsending, self.chat.menu) = (None, None);
                let open = self.chat.open;
                if let Some(g) = self.chat.groups.iter_mut().find(|g| Some(g.id) == open) {
                    g.posts.retain(|p| p.id != post);
                }
                return self.act("DELETE", format!("{post}"), iced_json(&[]));
            }
            Msg::React(post, emoji) => {
                self.chat.menu = None;
                if let Some(p) = self.open_post(post) {
                    match p.reactions.iter_mut().find(|r| r.0 == emoji) {
                        Some(r) => {
                            r.1 += if r.2 { -1 } else { 1 };
                            r.2 = !r.2;
                        }
                        None => p.reactions.push((emoji.to_string(), 1, true)),
                    }
                    p.reactions.retain(|r| r.1 > 0);
                }
                return self.act("POST", format!("{post}/reactions"), iced_json(&[("emoji", emoji)]));
            }
            // Reload either way, so a refused change is undone on screen.
            Msg::Acted(key, result) if mine(&key) => {
                self.chat.acting = self.chat.acting.saturating_sub(1);
                self.chat.version += 1;
                if let Err(e) = result {
                    self.chat.note = e;
                }
                let again = if self.chat.roster { self.fetch_access() } else { Task::none() };
                return Task::batch([load(&self.server, &key, self.chat.version), again]);
            }
            Msg::Acted(..) => {}
            Msg::Call(video) => {
                let room: String = rand::random::<[u8; 16]>().iter().map(|b| format!("{b:02x}")).collect();
                let (kind, options) = if video { ("Video", "") } else { ("Voice", VOICE_ONLY) };
                let link = format!("{CALL_BASE}{room}{options}");
                return self.post(format!("{kind} call: {link}"), Some(link));
            }
            Msg::Posted(key, call, result) if mine(&key) => {
                self.chat.busy = false;
                match result {
                    Ok(()) => {
                        match call {
                            Some(link) => self.chat.note = api::open_browser(&link).err().unwrap_or_default(),
                            None => {
                                if let Some(s) = &mut self.chat.sending {
                                    s.2 = true;
                                }
                            }
                        }
                        return load(&self.server, &key, self.chat.version);
                    }
                    Err(e) => {
                        // Give the text back so nothing typed is lost.
                        if let Some((_, text, _)) = self.chat.sending.take() {
                            if self.chat.draft.text().trim().is_empty() {
                                self.chat.draft = text_editor::Content::with_text(&text);
                            }
                        }
                        self.chat.note = e;
                    }
                }
            }
            Msg::OpenLink(link) if link.starts_with("https://") => self.chat.note = api::open_browser(&link).err().unwrap_or_default(),
            Msg::OpenLink(_) => {}
            Msg::New => {
                self.chat.creating = !self.chat.creating;
                self.chat.note.clear();
                if let (true, Some(token)) = (self.chat.creating, self.token.clone()) {
                    let key = token.clone();
                    return Task::perform(api::people(self.server.clone(), token), move |r| Message::Chat(Msg::People(key.clone(), r)));
                }
            }
            // Without a list, typing addresses still works.
            Msg::People(key, result) if mine(&key) => self.chat.people = result.unwrap_or_default(),
            Msg::Pick(address, on) => {
                if on {
                    self.chat.picked.insert(address);
                } else {
                    self.chat.picked.remove(&address);
                }
            }
            Msg::Name(v) => self.chat.name = v,
            Msg::Members(v) => self.chat.members = v,
            Msg::Broadcast(v) => self.chat.broadcast = v,
            Msg::Create => {
                let Some(token) = self.token.clone() else { return Task::none() };
                let typed = self.chat.members.split([',', ' ', ';']).filter(|s| !s.is_empty()).map(str::to_string);
                let members: Vec<String> = self.chat.picked.iter().cloned().chain(typed).collect();
                if members.is_empty() {
                    self.chat.note = "Pick or type at least one person.".into();
                }
                if self.chat.busy || members.is_empty() {
                    return Task::none();
                }
                self.chat.busy = true;
                let key = token.clone();
                return Task::perform(
                    api::create_group(self.server.clone(), token, self.chat.name.clone(), members, self.chat.broadcast),
                    move |r| Message::Chat(Msg::Created(key.clone(), r)),
                );
            }
            Msg::Created(key, result) if mine(&key) => {
                self.chat.busy = false;
                match result {
                    Ok(id) => {
                        self.chat = State { groups: std::mem::take(&mut self.chat.groups), open: Some(id), ..Default::default() };
                        return load(&self.server, &key, self.chat.version);
                    }
                    Err(e) => self.chat.note = e,
                }
            }
            Msg::Loaded(..) | Msg::Posted(..) | Msg::Created(..) | Msg::People(..) => {}
        }
        Task::none()
    }
}

/// A direct chat is named after the other person.
fn title<'a>(app: &App, g: &'a api::Group) -> &'a str {
    if !g.name.is_empty() {
        return &g.name;
    }
    g.members.iter().find(|m| **m != app.mailbox).map_or("Chat", String::as_str)
}

pub fn view(app: &App) -> Element<'_, Message> {
    let chat = &app.chat;
    let new = button(row![icon(PLUS, TEAL), bold("New chat or group").size(13)].spacing(8).align_y(Center))
        .width(Fill)
        .padding([8, 12])
        .style(soft(chat.creating))
        .on_press(Message::Chat(Msg::New));
    let mut list = column![].spacing(4);
    for g in &chat.groups {
        let last = g.posts.last().map_or_else(|| "No messages yet".to_string(), |p| preview(&p.body));
        let name = title(app, g);
        let lines = column![
            row![bold(name).size(13).color(ink()), space::horizontal(), text(if g.broadcast { "Broadcast" } else { "" }).size(11).color(TEAL)],
            container(text(last).size(12).color(muted()).wrapping(text::Wrapping::None)).width(Fill).clip(true),
        ]
        .spacing(4);
        list = list.push(
            button(row![orb(name, 28), lines].spacing(10))
                .width(Fill)
                .padding(10)
                .style(item(chat.open == Some(g.id) && !chat.creating))
                .on_press(Message::Chat(Msg::Open(g.id))),
        );
    }
    let list: Element<'_, Message> = if chat.groups.is_empty() {
        container(text("No chats yet").size(13).color(muted())).center(Fill).into()
    } else {
        scrollable(list).height(Fill).into()
    };
    let left = column![new, list].spacing(8).padding(8);

    let right: Element<'_, Message> = if chat.creating {
        container(reading(new_chat(app))).center(Fill).into()
    } else if let Some(g) = chat.groups.iter().find(|g| Some(g.id) == chat.open) {
        let can_post = !g.broadcast || g.admin;
        let call = |label, video| {
            button(text(label).size(13)).padding([7, 14]).style(soft(true)).on_press_maybe(can_post.then_some(Message::Chat(Msg::Call(video))))
        };
        let tab = |label, folders| {
            button(text(label).size(13)).padding([6, 14]).style(soft(chat.team.folders_tab == folders)).on_press(Message::Chat(Msg::Tab(folders)))
        };
        let header = column![
            team::card(title(app, g), g, &app.mailbox, &chat.team, chat.roster),
            row![tab("Messages", false), tab("Project folders", true), space::horizontal(), call("Voice call", false), call("Video call", true)]
                .spacing(8)
                .align_y(Center),
        ]
        .spacing(10)
        .padding([10, 16]);
        let mut posts = column![].spacing(10);
        for p in &g.posts {
            let body: Element<'_, Message> = match call_link(&p.body) {
                Some(link) => column![
                    text(if p.body.starts_with("Voice") { "Voice call" } else { "Video call" }).size(14),
                    button(text("Join in browser").size(13)).padding([6, 12]).style(primary).on_press(Message::Chat(Msg::OpenLink(link.to_string()))),
                ]
                .spacing(6)
                .into(),
                None => crate::markup::view(&p.body),
            };
            posts = posts.push({
                let mine = p.sender == app.mailbox;
                let who = if mine { "You".into() } else { crate::domain::person(&p.sender) };
                bubble(mine, who, (!mine).then_some(p.sender.as_str()), &p.time, message(chat, p, mine, body))
            });
        }
        if let Some((_, body, _)) = self_sending(app, g.id) {
            posts = posts.push(bubble(true, "You".into(), None, "Sending...", text(body.as_str()).size(14).into()));
        }
        let composer: Element<'_, Message> = if can_post {
            row![
                // Enter sends; Shift+Enter starts a new line.
                text_editor(&chat.draft)
                    .placeholder("Write a message")
                    .on_action(|a| Message::Chat(Msg::Draft(a)))
                    .key_binding(|press| {
                        let enter = matches!(press.key, iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter));
                        if enter && !press.modifiers.shift() {
                            Some(text_editor::Binding::Custom(Message::Chat(Msg::Send)))
                        } else {
                            text_editor::Binding::from_key_press(press)
                        }
                    })
                    .max_height(140)
                    .padding(10),
                button(icon(SEND, iced::Color::WHITE)).padding(10).style(primary).on_press(Message::Chat(Msg::Send)),
            ]
            .spacing(8)
            .align_y(Center)
            .into()
        } else {
            text("Only the admin can post here.").size(13).color(muted()).into()
        };
        let below: Element<'_, Message> = if chat.roster {
            column![members(app, g), container(text(&chat.note).size(12).color(muted())).padding([0, 16])].into()
        } else if chat.team.folders_tab {
            column![team::folders(&chat.team, &app.mailbox, g.admin, can_post), container(text(&chat.note).size(12).color(muted())).padding([0, 16])].into()
        } else {
            column![
                scrollable(container(posts).padding([16, 24])).height(Fill).anchor_bottom(),
                {
                    let mut bottom = column![text(&chat.note).size(12).color(muted())].spacing(4).padding(16);
                    if chat.editing.is_some() {
                        let cancel = button(text("Cancel").size(12)).padding([3, 8]).style(soft(false)).on_press(Message::Chat(Msg::CancelEdit));
                        bottom = bottom.push(row![text("Editing message").size(12).color(TEAL), cancel].spacing(8).align_y(Center));
                    }
                    bottom.push(composer)
                },
            ]
            .into()
        };
        column![header, divider(), below].width(Fill).into()
    } else {
        let hint = if chat.note.is_empty() { "Start a chat or a group" } else { &chat.note };
        container(text(hint).color(muted())).center(Fill).into()
    };

    two_pane(left, right)
}

/// Who is in the chat, and what can be done about it.
fn members<'a>(app: &'a App, g: &'a api::Group) -> Element<'a, Message> {
    let small = |label: &'static str, msg: Msg| button(text(label).size(12)).padding([5, 12]).style(soft(true)).on_press(Message::Chat(msg));
    let mut list = column![bold(format!("Members ({})", g.members.len())).size(15)].spacing(12);
    for m in &g.members {
        let me = *m == app.mailbox;
        let state = app.chat.team.seen.iter().find(|s| s.mailbox == *m).map_or("offline", |s| s.state.as_str());
        let name = if me { "You".to_string() } else { crate::domain::person(m) };
        let may = &app.chat.access;
        let name = match may.titles.iter().find(|t| t.0 == *m) {
            Some(t) => format!("{name} · {}", t.1),
            None => name,
        };
        let who = column![bold(name).size(13), text(format!("{m} · {state}")).size(12).color(muted())].spacing(2);
        let mut line = row![orb(m, 28), who.width(Fill)].spacing(10).align_y(Center);
        if may.removable.contains(m) {
            line = line.push(small("Remove", Msg::RemoveMember(m.clone())));
        }
        list = list.push(line);
    }
    if app.chat.access.add {
        let input = text_input("name@example.com", &app.chat.adding)
            .on_input(|v| Message::Chat(Msg::Adding(v)))
            .on_submit(Message::Chat(Msg::AddMember))
            .padding(8)
            .style(field);
        list = list
            .push(row![input, small("Add", Msg::AddMember)].spacing(8).align_y(Center))
            .push(text("New members can read earlier messages.").size(12).color(muted()));
    }
    let mut end = row![small("Leave chat", Msg::RemoveMember(app.mailbox.clone()))].spacing(8);
    if app.chat.access.delete {
        end = end.push(small(if app.chat.deleting { "Confirm: delete for everyone" } else { "Delete chat" }, Msg::DeleteChat));
    }
    scrollable(container(list.push(end)).padding([16, 24])).height(Fill).into()
}

fn new_chat(app: &App) -> Element<'_, Message> {
    let chat = &app.chat;
    let input = |hint, value, on: fn(String) -> Msg| {
        text_input(hint, value)
            .on_input(move |v| Message::Chat(on(v)))
            .on_submit(Message::Chat(Msg::Create))
            .padding(10)
            .style(field)
    };
    let mut to = column![bold("People").size(13)].spacing(8);
    let others: Vec<&String> = chat.people.iter().filter(|p| **p != app.mailbox).collect();
    if !others.is_empty() {
        let mut picks = column![].spacing(8);
        for p in others {
            picks = picks.push(
                checkbox(chat.picked.contains(p))
                    .label(format!("{}  ({p})", crate::domain::person(p)))
                    .on_toggle(move |on| Message::Chat(Msg::Pick(p.clone(), on))),
            );
        }
        // A long roster scrolls inside the form.
        to = to.push(container(scrollable(picks.width(Fill))).max_height(168));
    }
    to = to
        .push(input("name@example.com, other@example.com", &chat.members, Msg::Members))
        .push(text("Type any other addresses, separated by commas. One person makes a direct chat.").size(12).color(muted()));

    let mut form = column![
        bold("New chat or group").size(20),
        to,
        column![bold("Group name").size(13), input("Needed for three or more people", &chat.name, Msg::Name)].spacing(8),
        column![
            checkbox(chat.broadcast).label("Broadcast group").on_toggle(|v| Message::Chat(Msg::Broadcast(v))),
            text("Everyone can read it, but only you can post.").size(12).color(muted()),
        ]
        .spacing(8),
        button(text("Create").size(13)).padding([8, 18]).style(primary).on_press(Message::Chat(Msg::Create)),
    ]
    .spacing(24);
    if !chat.note.is_empty() {
        form = form.push(text(&chat.note).size(13).color(muted()));
    }
    form.into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_our_own_call_links_open() {
        use super::call_link;
        assert!(call_link("Video call: https://meet.jit.si/mailroom-0af3").is_some());
        assert!(call_link("Voice call: https://meet.jit.si/mailroom-0af3#config.startWithVideoMuted=true").is_some());
        for bad in ["https://meet.jit.si/mailroom-0af3", "Video call: https://evil.example/", "Video call: https://meet.jit.si/mailroom-a&calc",
            "Video call: https://meet.jit.si/mailroom-", "Video call: https://meet.jit.si/mailroom-ab cd"] {
            assert!(call_link(bad).is_none(), "{bad}");
        }
    }
}
