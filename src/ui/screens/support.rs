use crate::domain::{internal, person, short_time};
use crate::theme::colors::{TEAL, amber, bg, green, ink, line, muted, surface};
use crate::ui::widgets::*;
use crate::{App, Message};
use iced::widget::{button, column, container, row, scrollable, space, text, text_input};
use iced::{Center, Color, Element, Fill};

fn label<'a>(path: &str, value: &'a str, color: Color) -> Element<'a, Message> {
    row![icon(path, color), text(value).size(12).color(color)].spacing(6).align_y(Center).into()
}

fn drop<'a>(lead: Element<'a, Message>, value: &'a str, msg: Message) -> Element<'a, Message> {
    button(row![lead, text(value).size(13), icon(DOWN, muted())].spacing(6).align_y(Center)).padding([6, 10]).style(soft(false)).on_press(msg).into()
}

/// Company mail is marked Internal; only outside senders are Verified or Unverified.
fn standing(internal: bool, verified: bool) -> (&'static str, &'static str, Color) {
    match (verified, internal) {
        (false, _) => (ALERT, "Unverified", amber()),
        (true, true) => (USER, "Internal", muted()),
        (true, false) => (CHECK, "Verified", green()),
    }
}

pub fn view(app: &App) -> Element<'_, Message> {
    let query = app.search.to_lowercase();
    let ids = app.ids();
    // One row per sender, standing for their newest message.
    let mut seen = std::collections::HashSet::new();
    let ids: Vec<usize> = ids.into_iter().filter(|&i| seen.insert(app.mail[i].company.as_str())).collect();
    let fresh = |i: usize| app.mail.iter().any(|m| m.unread && m.company == app.mail[i].company);
    let unread = ids.iter().filter(|&&i| fresh(i)).count();

    let tab = |value: String, active: bool, message: Message| {
        button(text(value).size(13).center()).width(Fill).padding([5, 4]).style(soft(active)).on_press(message)
    };
    let tabs = container(row![
        tab(format!("All {}", ids.len()), !app.unread_only, Message::UnreadOnly(false)),
        tab(format!("Unread {unread}"), app.unread_only, Message::UnreadOnly(true)),
    ])
    .padding(3)
    .style(boxed(surface(), 999.0));

    let mut order = ids.clone();
    if app.oldest {
        order.reverse();
    }
    let mut list = column![].spacing(4);
    for i in order {
        let m = &app.mail[i];
        let who = person(&m.from);
        let hit = format!("{who} {} {} {}", m.from, m.company, m.subject).to_lowercase().contains(&query);
        if !hit || (app.unread_only && !fresh(i)) {
            continue;
        }
        let open = app.mail.get(app.selected).is_some_and(|o| o.company == m.company);
        let name = if open { TEAL } else if fresh(i) { ink() } else { muted() };
        let (mark, _, tone) = standing(internal(&m.company, &app.mailbox), m.verified);
        let head = row![
            container(row![bold(who).size(13).color(name).wrapping(text::Wrapping::None), icon(mark, tone)].spacing(6).align_y(Center)).width(Fill).clip(true),
            text(short_time(&m.time)).size(12).color(muted()),
        ]
        .spacing(8)
        .align_y(Center);
        let preview = row![
            bold(m.subject.as_str()).size(13).color(ink()).wrapping(text::Wrapping::None),
            text(m.body.replace('\n', " ")).size(13).color(muted()).wrapping(text::Wrapping::None),
        ]
        .spacing(8);
        let lines = column![head, container(preview).width(Fill).clip(true)].spacing(6);
        list = list.push(button(row![orb(&m.from, 32), lines].spacing(10).align_y(Center)).width(Fill).padding(if app.compact { 4 } else { 10 }).style(item(open)).on_press(Message::Open(i)));
    }
    let search = container(
        row![
            icon(SEARCH, muted()),
            text_input("Search", &app.search).size(13).on_input(Message::Search).padding([4, 0])
                .style(|t, st| text_input::Style { background: Color::TRANSPARENT.into(), border: iced::Border::default(), ..field(t, st) }),
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding([3, 12])
    .style(boxed(bg(), 999.0));
    let sort = button(row![icon(SORT, ink()), text(if app.oldest { "Oldest" } else { "Newest" }).size(13), icon(DOWN, muted())].spacing(6).align_y(Center))
        .padding([7, 10])
        .style(soft(false))
        .on_press(Message::Sort);
    let left = column![row![search, sort].spacing(8).align_y(Center), tabs, scrollable(container(list).padding(iced::padding::right(12))).height(Fill)].spacing(8).padding(8).width(312);

    if ids.is_empty() {
        let message = if !app.load_error.is_empty() {
            format!("Couldn't load messages: {}", app.load_error)
        } else {
            format!("Nothing in {} yet", app.folder)
        };
        let none = container(text(message).color(muted())).center(Fill);
        let panel = row![left, container("").width(1).height(Fill).style(fill(line())), none];
        return framed(panel);
    }

    let i = app.selected;
    let m = &app.mail[i];
    let at = ids.iter().position(|&x| app.mail[x].company == m.company);
    let prev = at.and_then(|a| a.checked_sub(1)).map_or(i, |a| ids[a]);
    let next = at.and_then(|a| ids.get(a + 1)).copied().unwrap_or(i);
    let step = |path: &str, to: usize| button(icon(path, muted())).padding(6).style(item(false)).on_press(Message::Open(to));
    let done = app.resolved.contains(&m.id);
    let primary = |_: &iced::Theme, _| button::Style { background: Some(TEAL.into()), text_color: Color::WHITE, border: round(999.0, TEAL), ..Default::default() };
    let assign: Element<'_, Message> = if app.personal {
        space::horizontal().width(0).into()
    } else {
        drop(orb(app.display_name(), 16), if app.mine.contains(&m.id) { "You" } else { "Assign" }, Message::Assign).into()
    };
    let toolbar = row![
        step(UP, prev),
        step(DOWN, next),
        text(at.map_or_else(|| format!("Moved out of {}", app.folder), |a| format!("{} of {}", a + 1, ids.len()))).size(12).color(muted()),
        space::horizontal(),
        assign,
        drop(icon(CLOCK, ink()), if app.snoozed.contains(&m.id) { "Unsnooze" } else { "Snooze" }, Message::Snooze),
        button(row![icon(CHECK, Color::WHITE), bold(if done { "Reopen" } else { "Resolve" }).size(13)].spacing(6).align_y(Center)).padding([7, 14]).style(primary).on_press(Message::Resolve),
        button(icon(PANEL, muted())).style(soft(false)).on_press(Message::ToggleSidebar),
    ]
    .spacing(8)
    .align_y(Center)
    .height(56)
    .padding([0, 16]);

    // Their mail and your replies, oldest first. Times are "YYYY-MM-DD HH:MM UTC", so they sort as text.
    let mut entries: Vec<(&str, i64, bool, Element<'_, Message>)> = Vec::new();
    for got in app.mail.iter().filter(|x| x.company == m.company) {
        let mut body = column![bold(got.subject.as_str()).size(13), crate::mail_links::view(app, &got.body)].spacing(6);
        if !got.verified {
            body = body.push(label(ALERT, "Sender not verified", amber()));
        }
        for (_, note) in app.notes.iter().filter(|n| n.0 == got.id) {
            body = body.push(label(CARD, note, amber()));
        }
        body = body.push(crate::ui::screens::sent::attachment(app, &got.contract));
        entries.push((&got.time, got.id, false, bubble(false, person(&got.from), Some(&got.company), &got.time, body.into())));
    }
    for sent in app.outbox.iter().filter(|x| x.company == m.company) {
        let body = column![bold(sent.subject.as_str()).size(13), text(sent.body.as_str()).size(14), crate::ui::screens::sent::attachment(app, &sent.contract)].spacing(6);
        entries.push((&sent.time, sent.id, true, bubble(true, "You".into(), None, &sent.time, body.into())));
    }
    entries.sort_by(|a, b| (a.0, a.2, a.1).cmp(&(b.0, b.2, b.1)));
    let mut thread = column![].spacing(12);
    for (.., entry) in entries {
        thread = thread.push(entry);
    }
    let (mark, word, tone) = standing(internal(&m.company, &app.mailbox), m.verified);
    let title = column![bold(person(&m.from)).size(20), label(mark, word, tone)].spacing(8);

    let mode = |value, note| button(text(value).size(13)).padding([4, 12]).style(soft(app.note == note)).on_press(Message::NoteMode(note));
    let modes = container(row![mode("Reply", false), mode("Internal note", true)]).padding(3).style(boxed(surface(), 999.0));
    let key = |k| container(text(k).size(11).color(muted())).padding([2, 6]).style(boxed(surface(), 6.0));
    let hint = if app.note { "Add an internal note".to_string() } else { format!("Write a reply to {}", person(&m.from)) };
    let composer = column![
        row![modes, space::horizontal(), if app.note || app.send_note.is_empty() {
            Element::from(text(format!("To {}", m.company)).size(12).color(muted()))
        } else {
            send_status(&app.send_note)
        }].align_y(Center),
        text_input(&hint, &app.reply).size(14).on_input(Message::ReplyText).on_submit(Message::Send).padding([16, 4])
            .style(|t, st| text_input::Style { background: Color::TRANSPARENT.into(), border: iced::Border::default(), ..field(t, st) }),
        row![
            button(row![icon(PLUS, ink()), text("Saved reply").size(13), icon(DOWN, muted())].spacing(6).align_y(Center)).padding([4, 4]).style(soft(false)).on_press(Message::SavedReply),
            space::horizontal(),
            key("Ctrl"),
            key("Enter"),
            button(row![icon(SEND, Color::WHITE), text("Send").size(13)].spacing(6).align_y(Center)).padding([7, 14]).style(primary).on_press(Message::Send),
        ]
        .spacing(8)
        .align_y(Center),
    ]
    .spacing(4);

    let right = column![
        toolbar,
        divider(),
        container(title).padding([16, 40]),
        divider(),
        scrollable(container(thread).padding([16, 40])).height(Fill).anchor_bottom(),
        container(container(composer).padding(12).style(boxed(bg(), 16.0))).padding(iced::padding::all(24).top(8)),
    ]
    .width(Fill);

    let panel = row![left, container("").width(1).height(Fill).style(fill(line())), right];
    framed(panel)
}
