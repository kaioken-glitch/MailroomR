use crate::theme::colors::{TEAL, bg, ink, line, muted, side, surface};
use crate::ui::widgets::*;
use crate::{App, Message};
use iced::widget::{button, column, container, row, scrollable, space, text, text_input};
use iced::{Center, Color, Element, Fill};

const RED: Color = iced::color!(0xF87171);
const AMBER: Color = iced::color!(0xFBBF24);

fn label<'a>(path: &str, value: &'a str, color: Color) -> Element<'a, Message> {
    row![icon(path, color), text(value).size(12).color(color)].spacing(6).align_y(Center).into()
}

fn drop<'a>(lead: Element<'a, Message>, value: &'a str, msg: Message) -> Element<'a, Message> {
    button(row![lead, text(value).size(13), icon(DOWN, muted())].spacing(6).align_y(Center)).padding([6, 10]).style(soft(false)).on_press(msg).into()
}

fn trust(company: &str, verified: bool) -> Element<'_, Message> {
    let (mark, color) = if verified { ("Verified", TEAL) } else { ("Unverified", AMBER) };
    row![text(company).size(12).color(muted()), label(if verified { CHECK } else { ALERT }, mark, color)].spacing(8).align_y(Center).into()
}

fn said<'a>(name: &'a str, company: &'a str, verified: bool, note: bool, time: &'a str, body: &'a str) -> Element<'a, Message> {
    let mut head = row![bold(name).size(13), trust(company, verified)].spacing(8).align_y(Center);
    if note {
        head = head.push(label(CARD, "Internal note", AMBER));
    }
    head = head.push(space::horizontal()).push(text(time).size(12).color(muted()));
    row![orb(name, 24), column![head, text(body).size(14)].spacing(8)].spacing(8).into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let query = app.search.to_lowercase();
    let ids = app.ids();
    let unread = ids.iter().filter(|&&i| app.mail[i].unread).count();

    let tab = |value: String, active: bool, message: Message| {
        button(text(value).size(13).center()).width(Fill).padding([5, 4]).style(soft(active)).on_press(message)
    };
    let tabs = container(row![
        tab(format!("All {}", ids.len()), !app.unread_only && !app.due, Message::UnreadOnly(false)),
        tab(format!("Unread {unread}"), app.unread_only, Message::UnreadOnly(true)),
        tab(format!("Due soon {}", ids.iter().filter(|&&i| i < 3).count()), app.due, Message::DueSoon),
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
        let hit = format!("{} {} {}", m.from, m.company, m.subject).to_lowercase().contains(&query);
        if !hit || (app.unread_only && !m.unread) || (app.due && i > 2) {
            continue;
        }
        let name = if app.selected == i { TEAL } else { ink() };
        let lines = column![
            row![bold(m.from).size(13).color(name), space::horizontal(), text(m.time).size(12).color(muted())],
            container(text(m.subject).size(13).color(ink()).wrapping(text::Wrapping::None)).width(Fill).clip(true),
            trust(m.company, m.verified),
        ]
        .spacing(4);
        list = list.push(button(row![orb(m.from, 28), lines].spacing(10)).width(Fill).padding(if app.compact { 4 } else { 10 }).style(item(app.selected == i)).on_press(Message::Open(i)));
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

    if !ids.contains(&app.selected) && ids.is_empty() {
        let none = container(text(format!("Nothing in {} yet", app.folder)).color(muted())).center(Fill);
        let panel = row![left, container("").width(1).height(Fill).style(fill(line())), none];
        return container(container(panel).style(boxed(bg(), 14.0)).clip(true)).padding(8).style(fill(side())).into();
    }

    let i = app.selected;
    let m = &app.mail[i];
    let at = ids.iter().position(|&x| x == i);
    let prev = at.and_then(|a| a.checked_sub(1)).map_or(i, |a| ids[a]);
    let next = at.and_then(|a| ids.get(a + 1)).copied().unwrap_or(i);
    let step = |path: &str, to: usize| button(icon(path, muted())).padding(6).style(item(false)).on_press(Message::Open(to));
    let done = app.resolved.contains(&i);
    let primary = |_: &iced::Theme, _| button::Style { background: Some(TEAL.into()), text_color: Color::WHITE, border: round(999.0, TEAL), ..Default::default() };
    let toolbar = row![
        step(UP, prev),
        step(DOWN, next),
        text(at.map_or_else(|| format!("Moved out of {}", app.folder), |a| format!("{} of {}", a + 1, ids.len()))).size(12).color(muted()),
        space::horizontal(),
        drop(orb("Hannah Walsh", 16), if app.mine.contains(&i) { "You" } else { "Assign" }, Message::Assign),
        drop(icon(CLOCK, ink()), if app.snoozed.contains(&i) { "Unsnooze" } else { "Snooze" }, Message::Snooze),
        button(row![icon(CHECK, Color::WHITE), bold(if done { "Reopen" } else { "Resolve" }).size(13)].spacing(6).align_y(Center)).padding([7, 14]).style(primary).on_press(Message::Resolve),
        button(icon(PANEL, muted())).style(soft(false)).on_press(Message::ToggleSidebar),
    ]
    .spacing(8)
    .align_y(Center)
    .height(56)
    .padding([0, 16]);

    let mut badges = row![label(MAIL, "Email", muted())].spacing(16).align_y(Center);
    let mut thread = column![said(m.from, m.company, m.verified, false, "9:14 AM", m.body)].spacing(24);
    if i == 0 {
        badges = badges.push(label(ALERT, "Urgent", RED)).push(
            container(label(CLOCK, "Reply in 14m", AMBER))
                .padding([3, 8])
                .style(|_| container::Style { background: Some(Color { a: 0.14, ..AMBER }.into()), border: round(999.0, Color::TRANSPARENT), ..Default::default() }),
        );
        thread = thread
            .push(row![divider(), text("Assigned to Hannah Walsh  9:16 AM").size(12).color(muted()).wrapping(text::Wrapping::None), divider()].spacing(12).align_y(Center))
            .push(container(said("Jordan Reyes", "Fieldnote", true, true, "9:31 AM", "Confirmed a 30-second timeout. Try exporting one quarter at a time.")).padding(16).style(boxed(surface(), 12.0)))
            .push(said(m.from, m.company, m.verified, false, "11:38 AM", "Quick follow up: is there a way to split the export by tag in the meantime? Even two smaller files would work."));
    }
    for (_, note, body) in app.sent.iter().filter(|s| s.0 == i) {
        thread = thread.push(said("Hannah Walsh", "Fieldnote", true, *note, "now", body));
    }
    let title = column![bold(m.subject).size(20), badges].spacing(8);

    let mode = |value, note| button(text(value).size(13)).padding([4, 12]).style(soft(app.note == note)).on_press(Message::NoteMode(note));
    let modes = container(row![mode("Reply", false), mode("Internal note", true)]).padding(3).style(boxed(surface(), 999.0));
    let key = |k| container(text(k).size(11).color(muted())).padding([2, 6]).style(boxed(surface(), 6.0));
    let hint = if app.note { "Add an internal note".to_string() } else { format!("Write a reply to {}", m.from.split(' ').next().unwrap_or("")) };
    let composer = column![
        row![modes, space::horizontal(), text(format!("To {} at {}", m.from, m.company)).size(12).color(muted())].align_y(Center),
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
        scrollable(container(column![title, thread].spacing(32)).padding([24, 40])).height(Fill),
        container(container(composer).padding(12).style(boxed(bg(), 16.0))).padding(iced::padding::all(24).top(8)),
    ]
    .width(Fill);

    let panel = row![left, container("").width(1).height(Fill).style(fill(line())), right];
    container(container(panel).style(boxed(bg(), 14.0)).clip(true)).padding(8).style(fill(side())).into()
}
