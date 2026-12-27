//! Chat page: direct chats, groups, broadcast groups and call links.
use crate::api;
use crate::theme::colors::{bg, ink, line, muted, side, TEAL};
use crate::ui::widgets::*;
use crate::{App, Message, Screen};
use iced::widget::{button, checkbox, column, container, row, scrollable, space, text, text_input};
use iced::{Center, Element, Fill, Task};
use std::time::Duration;

const CALL_BASE: &str = "https://meet.jit.si/mailroom-";
const VOICE_ONLY: &str = "#config.startWithVideoMuted=true";

#[derive(Default)]
pub struct State {
    groups: Vec<api::Group>,
    open: Option<i64>,
    draft: String,
    creating: bool,
    name: String,
    members: String,
    broadcast: bool,
    busy: bool,
    note: String,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tick,
    Loaded(String, Result<Vec<api::Group>, String>),
    Open(i64),
    Draft(String),
    Send,
    /// Account, call link to open, result.
    Posted(String, Option<String>, Result<(), String>),
    New,
    Name(String),
    Members(String),
    Broadcast(bool),
    Create,
    Created(String, Result<i64, String>),
    Call(bool),
    Join(String),
}

/// The call link in a message, only if it is one this app makes. Other links are never opened.
fn call_link(body: &str) -> Option<&str> {
    let link = body.strip_prefix("Video call: ").or_else(|| body.strip_prefix("Voice call: "))?;
    let room = link.strip_prefix(CALL_BASE)?;
    let room = room.strip_suffix(VOICE_ONLY).unwrap_or(room);
    (!room.is_empty() && room.chars().all(|c| c.is_ascii_alphanumeric())).then_some(link)
}

fn load(server: &str, token: &str) -> Task<Message> {
    let key = token.to_string();
    Task::perform(api::groups(server.to_string(), key.clone()), move |r| Message::Chat(Msg::Loaded(key.clone(), r)))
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
    pub fn open_chat(&mut self) -> Task<Message> {
        self.screen = Screen::Chat;
        self.chat.note.clear();
        let Some(token) = self.token.clone() else { return Task::none() };
        let first = load(&self.server, &token);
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
        let key = token.clone();
        Task::perform(api::post_message(self.server.clone(), token, group, body), move |r| {
            Message::Chat(Msg::Posted(key.clone(), call.clone(), r))
        })
    }

    pub fn chat_update(&mut self, msg: Msg) -> Task<Message> {
        // Answers that belong to another account are dropped.
        let mine = |key: &String| self.token.as_ref() == Some(key);
        match msg {
            Msg::Tick => match (&self.screen, self.token.clone()) {
                (Screen::Chat, Some(t)) => return Task::batch([load(&self.server, &t), wait()]),
                _ => self.chat_polling = false,
            },
            Msg::Loaded(key, result) if mine(&key) => match result {
                Ok(groups) => {
                    self.chat.groups = groups;
                    if self.chat.open.is_none() {
                        self.chat.open = self.chat.groups.first().map(|g| g.id);
                    }
                }
                Err(e) => self.chat.note = e,
            },
            Msg::Open(id) => {
                self.chat.open = Some(id);
                self.chat.creating = false;
                self.chat.draft.clear();
                self.chat.note.clear();
            }
            Msg::Draft(v) => self.chat.draft = v,
            Msg::Send => return self.post(self.chat.draft.clone(), None),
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
                            None => self.chat.draft.clear(),
                        }
                        return load(&self.server, &key);
                    }
                    Err(e) => self.chat.note = e,
                }
            }
            Msg::Join(link) => self.chat.note = api::open_browser(&link).err().unwrap_or_default(),
            Msg::New => {
                self.chat.creating = !self.chat.creating;
                self.chat.note.clear();
            }
            Msg::Name(v) => self.chat.name = v,
            Msg::Members(v) => self.chat.members = v,
            Msg::Broadcast(v) => self.chat.broadcast = v,
            Msg::Create => {
                let Some(token) = self.token.clone() else { return Task::none() };
                let members: Vec<String> = self.chat.members.split([',', ' ', ';']).filter(|s| !s.is_empty()).map(str::to_string).collect();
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
                        return load(&self.server, &key);
                    }
                    Err(e) => self.chat.note = e,
                }
            }
            Msg::Loaded(..) | Msg::Posted(..) | Msg::Created(..) => {}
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
        let last = g.posts.last().map_or("No messages yet", |p| p.body.as_str());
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
    let left = column![new, scrollable(list).height(Fill)].spacing(8).padding(8).width(312);

    let right: Element<'_, Message> = if chat.creating {
        let field = |hint, value, on: fn(String) -> Msg| text_input(hint, value).on_input(move |v| Message::Chat(on(v))).padding(10).style(crate::ui::widgets::field);
        column![
            bold("New chat or group").size(20),
            text("Enter Mailroom addresses, separated by commas. One person makes a direct chat.").size(13).color(muted()),
            field("name@example.com, other@example.com", &chat.members, Msg::Members),
            field("Group name (needed for groups)", &chat.name, Msg::Name),
            checkbox(chat.broadcast).label("Broadcast group: only I can post").on_toggle(|v| Message::Chat(Msg::Broadcast(v))),
            button(text("Create").size(13)).padding([8, 18]).style(primary).on_press(Message::Chat(Msg::Create)),
            text(&chat.note).size(13).color(muted()),
        ]
        .spacing(14)
        .padding(32)
        .max_width(640)
        .width(Fill)
        .into()
    } else if let Some(g) = chat.groups.iter().find(|g| Some(g.id) == chat.open) {
        let can_post = !g.broadcast || g.admin;
        let call = |label, video| {
            button(text(label).size(13)).padding([7, 14]).style(soft(true)).on_press_maybe(can_post.then_some(Message::Chat(Msg::Call(video))))
        };
        let header = row![
            column![bold(title(app, g)).size(16), text(format!("{} people: {}", g.members.len(), g.members.join(", "))).size(12).color(muted()).wrapping(text::Wrapping::None)]
                .spacing(2)
                .width(Fill)
                .clip(true),
            call("Voice call", false),
            call("Video call", true),
        ]
        .spacing(8)
        .align_y(Center)
        .padding([10, 16]);
        let mut posts = column![].spacing(10);
        for p in &g.posts {
            let body: Element<'_, Message> = match call_link(&p.body) {
                Some(link) => column![
                    text(if p.body.starts_with("Voice") { "Voice call" } else { "Video call" }).size(14),
                    button(text("Join in browser").size(13)).padding([6, 12]).style(primary).on_press(Message::Chat(Msg::Join(link.to_string()))),
                ]
                .spacing(6)
                .into(),
                None => text(&p.body).size(14).into(),
            };
            posts = posts.push(bubble(p.sender == app.mailbox, &p.sender, &p.time, body));
        }
        let composer: Element<'_, Message> = if can_post {
            row![
                text_input("Write a message", &chat.draft)
                    .on_input(|v| Message::Chat(Msg::Draft(v)))
                    .on_submit(Message::Chat(Msg::Send))
                    .padding(10)
                    .style(field),
                button(icon(SEND, iced::Color::WHITE)).padding(10).style(primary).on_press(Message::Chat(Msg::Send)),
            ]
            .spacing(8)
            .align_y(Center)
            .into()
        } else {
            text("Only the admin can post here.").size(13).color(muted()).into()
        };
        column![
            header,
            divider(),
            scrollable(container(posts).padding([16, 24])).height(Fill).anchor_bottom(),
            column![text(&chat.note).size(12).color(muted()), composer].spacing(4).padding(16),
        ]
        .width(Fill)
        .into()
    } else {
        let hint = if chat.note.is_empty() { "Start a chat or a group" } else { &chat.note };
        container(text(hint).color(muted())).center(Fill).into()
    };

    let panel = row![left, container("").width(1).height(Fill).style(fill(line())), right];
    container(container(panel).style(boxed(bg(), 14.0)).clip(true)).padding(8).style(fill(side())).into()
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
