//! Sent, Starred, Archive, Trash, All mail and label lists share this page.
use crate::domain::{person, short_time};
use crate::theme::colors::{AMBER, RED, TEAL, ink, muted};
use crate::ui::widgets::*;
use crate::{Key, Message, App};
use iced::widget::{button, column, container, mouse_area, row, scrollable, space, text};
use iced::{Center, Element, Fill};

struct Item<'a> {
    key: Key,
    who: &'a str,
    subject: &'a str,
    body: &'a str,
    time: &'a str,
    contract: &'a str,
}

fn items(app: &App) -> Vec<Item<'_>> {
    let sent = app.outbox.iter().map(|m| Item { key: (true, m.id), who: &m.company, subject: &m.subject, body: &m.body, time: &m.time, contract: &m.contract });
    let got = app.mail.iter().map(|m| Item { key: (false, m.id), who: &m.from, subject: &m.subject, body: &m.body, time: &m.time, contract: &m.contract });
    let mut all: Vec<_> = sent.chain(got).filter(|i| app.listed(app.list, i.key)).collect();
    all.sort_by(|a, b| b.time.cmp(a.time));
    all
}

fn heading<'a>(i: &Item<'a>) -> String {
    let name = if i.who.contains('@') { person(i.who) } else { i.who.to_string() };
    if i.key.0 { format!("To {name}") } else { name }
}

fn small<'a>(path: &str, color: iced::Color, message: Message) -> Element<'a, Message> {
    button(icon(path, color)).padding(4).style(soft(false)).on_press(message).into()
}

fn line_of<'a>(app: &'a App, i: Item<'a>) -> Element<'a, Message> {
    let mark = app.marks.get(&i.key).copied().unwrap_or_default();
    let tag = small(TAG, muted(), Message::Label(i.key));
    let tag: Element<'_, Message> = match mark.label {
        0 => tag,
        n => button(icon(TAG, label_color(n as usize - 1))).padding(4).style(soft(false)).on_press(Message::Label(i.key)).into(),
    };
    let right: Element<'_, Message> = if app.hover == Some(i.key) {
        row![
            small(STAR, if mark.star { AMBER } else { muted() }, Message::Star(i.key)),
            small(ARCHIVE, if mark.archived { TEAL } else { muted() }, Message::Archive(i.key)),
            small(TRASH, RED, Message::Trash(i.key)),
        ]
        .spacing(12)
        .into()
    } else {
        let time = text(short_time(i.time)).size(12).color(muted());
        // A set star stays in sight when the pointer is elsewhere.
        let line = if mark.star { row![icon(STAR, AMBER), time] } else { row![time] };
        container(line.spacing(8).align_y(Center)).padding([4, 0]).into()
    };
    let preview = i.body.split_whitespace().collect::<Vec<_>>().join(" ");
    let words = column![
        row![text(heading(&i)).size(13).color(ink()), tag, text(if i.contract.is_empty() { "" } else { "Contract" }).size(11).color(crate::theme::colors::TEAL), space::horizontal(), right].spacing(6).align_y(Center).height(24),
        container(
            row![bold(i.subject).size(13).wrapping(text::Wrapping::None), text(preview).size(13).color(muted()).wrapping(text::Wrapping::None)].spacing(8)
        )
        .width(Fill)
        .clip(true),
    ]
    .spacing(2);
    let face = orb(i.who, 34);
    let key = i.key;
    mouse_area(
        button(row![face, words].spacing(12).align_y(Center))
            .width(Fill)
            .height(61)
            .padding([6, 20])
            .style(item(false))
            .on_press(Message::OpenItem(Some(key))),
    )
    .on_enter(Message::Hover(Some(key)))
    .on_exit(Message::Hover(None))
    .into()
}

/// The download button for a sealed contract; nothing for other mail.
pub fn attachment<'a>(app: &'a App, id: &str) -> Element<'a, Message> {
    if id.is_empty() {
        return space().into();
    }
    let get = button(text(format!("Download contract {id}")).size(13)).padding([6, 12]).style(soft(true)).on_press(Message::Download(id.to_string()));
    column![get, text(app.saved_note.as_str()).size(12).color(muted())].spacing(4).into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let all = items(app);
    let count = all.len();
    let toggle = button(icon(PANEL, muted())).padding(6).style(soft(false)).on_press(Message::ToggleSidebar);
    let head = row![
        toggle,
        bold(app.list).size(16),
        space::horizontal(),
        text(format!("{count} message{}", if count == 1 { "" } else { "s" })).size(13).color(muted()),
    ]
    .spacing(14)
    .align_y(Center)
    .height(56)
    .padding([0, 20]);

    let open = app.sent_open.and_then(|k| all.iter().position(|i| i.key == k));
    let body: Element<'_, Message> = if let Some(n) = open {
        let i = &all[n];
        reading(
            column![
                button(text("\u{2190} Back").size(13)).style(soft(false)).on_press(Message::OpenItem(None)),
                bold(i.subject).size(20),
                row![text(heading(i)).size(13).color(muted()), space::horizontal(), text(short_time(i.time)).size(12).color(muted())],
                divider(),
                crate::markup::view(i.body),
                attachment(app, i.contract),
            ]
            .spacing(16),
        )
        .height(Fill)
        .into()
    } else if all.is_empty() {
        let hint = if app.send_note.is_empty() { "Messages appear here." } else { &app.send_note };
        container(empty("No messages", hint)).center(Fill).into()
    } else {
        let mut list = column![];
        for i in all {
            list = list.push(line_of(app, i)).push(divider());
        }
        scrollable(list).height(Fill).into()
    };

    let foot = container(text("Point at a message to star, archive or delete it. Click its tag to label it.").size(13).color(muted()))
        .padding([0, 20])
        .center_y(52);
    framed(column![head, divider(), body, divider(), foot].width(Fill))
}
