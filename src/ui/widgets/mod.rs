pub mod menu;
use std::sync::LazyLock;
use crate::theme::colors::{self, AMBER, GREEN, GREY, RED, TEAL, bg, ink, line, muted, side, surface, tint};
use crate::theme::spacing::{BODY, TITLE};
use crate::{App, Message, Screen};
use iced::widget::{button, column, container, image, row, space, svg, text, text_input};
use iced::{Center, Color, Element, Fill, Shadow, Theme, Vector};

pub fn round(radius: f32, color: Color) -> iced::Border {
    iced::Border { color, width: 1.0, radius: radius.into() }
}

fn lift() -> Shadow {
    Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.10), offset: Vector::new(0.0, 2.0), blur_radius: 8.0 }
}

static LOGO: LazyLock<image::Handle> =
    LazyLock::new(|| image::Handle::from_bytes(include_bytes!("../../../assets/logo.png").as_slice()));
static ORBS: LazyLock<[image::Handle; 4]> = LazyLock::new(|| {
    [
        include_bytes!("../../../assets/orb0.png").as_slice(),
        include_bytes!("../../../assets/orb1.png").as_slice(),
        include_bytes!("../../../assets/orb2.png").as_slice(),
        include_bytes!("../../../assets/orb3.png").as_slice(),
    ]
    .map(image::Handle::from_bytes)
});

pub fn logo<'a>(width: u32) -> Element<'a, Message> {
    image(LOGO.clone()).width(width).into()
}

/// Line icons on a 24 px grid.
pub fn icon<'a>(path: &str, color: Color) -> Element<'a, Message> {
    let data = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="{path}"/></svg>"#);
    svg(svg::Handle::from_memory(data.into_bytes()))
        .width(16)
        .height(16)
        .style(move |_, _| svg::Style { color: Some(color) })
        .into()
}

pub const INBOX: &str = "M4 5h16v14H4zM4 13h5l1 3h4l1-3h5";
pub const USER: &str = "M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8M5 20a7 7 0 0 1 14 0";
pub const CLOCK: &str = "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M12 7v5l3 2";
pub const CHECK: &str = "M5 12l4 4 10-10";
pub const TAG: &str = "M4 4h8l8 8-8 8-8-8zM8 8h.01";
pub const BELL: &str = "M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 21h4";
pub const MAIL: &str = "M4 6h16v12H4zM4 7l8 6 8-6";
pub const SEARCH: &str = "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14M16 16l5 5";
pub const UP: &str = "M6 15l6-6 6 6";
pub const DOWN: &str = "M6 9l6 6 6-6";
pub const SEND: &str = "M21 4L3 11l7 3 3 7zM10 14l11-10";
pub const PLUS: &str = "M12 5v14M5 12h14";
pub const MINE: &str = "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M12 8a3 3 0 1 0 0 6 3 3 0 0 0 0-6M7 18q5-5 10 0";
pub const DASHED: &str = "M10 3h4M18 5l2 3M21 11v3M19 18l-3 2M13 21h-3M6 19l-2-3M3 13v-3M5 6l3-2";
pub const BUG: &str = "M8 9h8v6a4 4 0 0 1-8 0zM9 9a3 3 0 0 1 6 0M4 8l4 3M20 8l-4 3M3 14h5M16 14h5M5 20l4-3M19 20l-4-3M12 12v7";
pub const CARD: &str = "M3 6h18v12H3zM3 10h18";
pub const BULB: &str = "M9 15a6 6 0 1 1 6 0v3H9zM10 21h4";
pub const CAP: &str = "M2 9l10-5 10 5-10 5zM6 11v5q6 4 12 0v-5";
pub const KEY: &str = "M8 11a4 4 0 1 0 0 8 4 4 0 0 0 0-8M11 12l9-9M16 7l3 3";
pub const SORT: &str = "M8 4v16M4 8l4-4 4 4M16 20V4M12 16l4 4 4-4";
pub const PANEL: &str = "M4 4h16v16H4zM14 4v16";
pub const BOT: &str = "M5 9h14v10H5zM12 5v4M9 13v2M15 13v2";
pub const ALERT: &str = "M4 4h16v16H4zM12 8v5M12 16h.01";

/// Rounded row or button: tinted when selected or hovered.
pub fn item(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        // Hover is much fainter than selected, so the two can't be mistaken.
        background: match status {
            _ if active => Some(tint().into()),
            button::Status::Hovered => Some(Color { a: 0.35, ..tint() }.into()),
            _ => None,
        },
        text_color: if active { TEAL } else { ink() },
        border: round(10.0, Color::TRANSPARENT),
        ..Default::default()
    }
}

/// The one frame every page sits in, so that switching pages never changes its size.
pub fn framed<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let panel = container(content).width(Fill).height(Fill).style(boxed(bg(), 14.0)).clip(true);
    container(panel).padding(8).width(Fill).height(Fill).style(fill(side())).into()
}

/// Status marks differ in shape as well as colour.
#[derive(Clone, Copy)]
pub enum Mark {
    /// Online, joined, sent.
    Solid,
    /// Busy.
    Barred,
    /// Away, invited, waiting.
    Ticked,
    /// Offline, ended.
    Hollow,
}

impl Mark {
    pub fn color(self) -> Color {
        match self {
            Mark::Solid => GREEN,
            Mark::Barred => RED,
            Mark::Ticked => AMBER,
            Mark::Hollow => GREY,
        }
    }
}

pub fn mark<'a>(kind: Mark, size: f32) -> Element<'a, Message> {
    let color = kind.color();
    let hollow = matches!(kind, Mark::Hollow);
    let stroke = |width: f32, height: f32| -> Element<'a, Message> {
        container("").width(width).height(height).style(fill(Color::WHITE)).into()
    };
    let inside = match kind {
        Mark::Barred => stroke(size * 0.5, 2.0),
        Mark::Ticked => stroke(2.0, size * 0.5),
        _ => space::horizontal().width(0).into(),
    };
    let back = if hollow { surface() } else { color };
    let edge = if hollow { color } else { surface() };
    container(inside)
        .center_x(size)
        .center_y(size)
        .style(move |_| container::Style {
            background: Some(back.into()),
            border: iced::Border { color: edge, width: if size < 11.0 && !hollow { 0.0 } else { 2.0 }, radius: (size / 2.0).into() },
            ..Default::default()
        })
        .into()
}

/// The line under a message being sent: green once sent, amber while waiting, red if it failed.
pub fn send_status<'a>(note: &'a str) -> Element<'a, Message> {
    let (kind, color) = match note {
        "Sent" => (Mark::Solid, colors::green()),
        "Sending..." => (Mark::Ticked, colors::amber()),
        _ => (Mark::Barred, colors::red()),
    };
    row![mark(kind, 10.0), text(note).size(12).color(color)].spacing(6).align_y(Center).into()
}

/// List drawer, divider, body: the shell Chat uses.
pub fn two_pane<'a>(drawer: impl Into<Element<'a, Message>>, body: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let panel = row![
        container(drawer).width(312).height(Fill),
        container("").width(1).height(Fill).style(fill(line())),
        container(body).width(Fill).height(Fill),
    ];
    framed(panel)
}

/// A page in the body: 48 px padding, at most 640 px wide, scrolling when the window is short.
pub fn reading<'a>(content: impl Into<Element<'a, Message>>) -> iced::widget::Scrollable<'a, Message> {
    iced::widget::scrollable(container(container(content).max_width(640)).center_x(Fill).padding(48))
}

pub fn boxed(background: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(background.into()), border: round(radius, line()), ..Default::default() }
}

pub fn fill(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(color.into()), ..Default::default() }
}

/// Ghost pill that tints when hovered or selected.
pub fn soft(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: (active || status == button::Status::Hovered).then_some(tint().into()),
        text_color: if active { TEAL } else { ink() },
        border: round(999.0, Color::TRANSPARENT),
        ..Default::default()
    }
}

pub fn field(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let focus = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: surface().into(),
        border: round(14.0, if focus { TEAL } else { line() }),
        ..text_input::default(theme, status)
    }
}

pub fn action<'a>(app: &App, label: &'a str, message: Message) -> button::Button<'a, Message> {
    let s = app.spacing;
    button(text(label).size(BODY).center())
        .padding([s.best_friends(), s.friends()])
        .on_press(message)
        .style(|t, st| button::Style {
            border: round(999.0, Color::TRANSPARENT),
            shadow: lift(),
            ..button::primary(t, st)
        })
}

pub fn primary(_: &Theme, status: button::Status) -> button::Style {
    let a = if status == button::Status::Disabled { 0.45 } else { 1.0 };
    button::Style { background: Some(Color { a, ..TEAL }.into()), text_color: Color { a, ..Color::WHITE }, border: round(999.0, Color::TRANSPARENT), ..Default::default() }
}

pub fn bold<'a>(value: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(value).font(iced::Font { weight: iced::font::Weight::Semibold, ..iced::Font::with_name("Inter") })
}

pub fn avatar<'a>(name: &str) -> Element<'a, Message> {
    orb(name, 32)
}

pub fn orb<'a>(name: &str, size: u32) -> Element<'a, Message> {
    let i = name.bytes().map(usize::from).sum::<usize>() % ORBS.len();
    image(ORBS[i].clone()).width(size).height(size).into()
}

pub fn divider<'a>() -> Element<'a, Message> {
    container("").width(Fill).height(1).style(fill(line())).into()
}

pub fn card<'a>(app: &App, content: impl Into<Element<'a, Message>>) -> container::Container<'a, Message> {
    container(content)
        .padding(app.spacing.casual_friends())
        .width(Fill)
        .style(|_| container::Style {
            background: Some(surface().into()),
            border: round(20.0, line()),
            shadow: lift(),
            ..Default::default()
        })
}

pub fn chip<'a>(label: &str, count: usize, active: bool, message: Message) -> button::Button<'a, Message> {
    button(text(format!("{label}  {count}")).size(14))
        .padding([8, 16])
        .style(soft(active))
        .on_press(message)
}

pub fn stat<'a>(app: &App, value: usize, label: &'a str) -> Element<'a, Message> {
    card(app, column![bold(value.to_string()).size(TITLE), text(label).size(14).color(muted())]).into()
}

pub fn banner<'a>(message: String) -> Element<'a, Message> {
    container(text(message).color(TEAL))
        .padding([8, 16])
        .width(Fill)
        .style(|_| container::Style { background: Some(tint().into()), border: round(14.0, Color::TRANSPARENT), ..Default::default() })
        .into()
}

pub fn empty<'a>(title: &'a str, hint: &'a str) -> Element<'a, Message> {
    container(column![bold(title), text(hint).size(14).color(muted())].spacing(8).align_x(Center))
        .center_x(Fill)
        .padding(24)
        .into()
}

/// A chat bubble: the other person's on the left, yours on the right.
pub fn bubble<'a>(mine: bool, who: String, address: Option<&'a str>, time: &'a str, body: Element<'a, Message>) -> Element<'a, Message> {
    let head = iced::widget::row![
        bold(who).size(12).color(if mine { TEAL } else { ink() }),
        iced::widget::text(time).size(11).color(muted())
    ]
    .spacing(8);
    let mut top = iced::widget::column![head].spacing(2);
    if let Some(address) = address {
        top = top.push(iced::widget::text(address).size(12).color(muted()));
    }
    let color = if mine { tint() } else { surface() };
    let card = iced::widget::container(iced::widget::column![top, body].spacing(6))
        .padding([10, 14])
        .max_width(560)
        .style(boxed(color, 14.0));
    let line = iced::widget::container(card).width(iced::Fill);
    if mine { line.align_right(iced::Fill).into() } else { line.into() }
}

pub const STAR: &str = "M12 4l2.4 5 5.6.7-4 3.9 1 5.4-5-2.7-5 2.7 1-5.4-4-3.9 5.6-.7z";
pub const ARCHIVE: &str = "M4 5h16v4H4zM5 9v10h14V9M10 13h4";
pub const TRASH: &str = "M4 7h16M10 7V4h4v3M6 7l1 13h10l1-13";
pub const FILE: &str = "M6 3h8l4 4v14H6zM9 12h6M9 16h6";
pub const PEN: &str = "M4 20l1-4L16 5l3 3L8 19zM13 20h7";

pub const LABELS: [&str; 4] = ["Design review", "Launch", "Research", "Hiring"];

pub fn label_color(i: usize) -> Color {
    [iced::color!(0xA78BFA), iced::color!(0x4ADE80), iced::color!(0x60A5FA), iced::color!(0xFBBF24)][i % 4]
}

pub fn sidebar(app: &App) -> Element<'_, Message> {
    let entry = |path: &str, color: Option<Color>, label: &'static str, count: usize, active: bool, message: Message| {
        let color = color.unwrap_or(if active { TEAL } else { muted() });
        let badge = if count > 0 && app.counts { count.to_string() } else { String::new() };
        button(row![icon(path, color), text(label).size(13), space::horizontal(), text(badge).size(12).color(muted())].spacing(9).align_y(Center))
            .width(Fill)
            .height(33)
            .padding([8, 12])
            .style(item(active))
            .on_press(message)
    };
    let section = |label: &'static str, open: bool, message: Option<Message>| {
        button(row![text(label).size(13).color(muted()), icon(if open { DOWN } else { "M9 6l6 6-6 6" }, muted())].spacing(4).align_y(Center))
            .padding(iced::padding::all(6).left(12).top(14))
            .style(|_, _| button::Style::default())
            .on_press_maybe(message)
    };
    let listing = |name| app.screen == Screen::Sent && app.list == name;
    let folder = |name| app.screen == Screen::Support && app.folder == name;
    let keys = || app.outbox.iter().map(|m| (true, m.id)).chain(app.mail.iter().map(|m| (false, m.id)));
    let count = |name: &str| keys().filter(|&k| app.listed(name, k)).count();
    let list = |path, name: &'static str, n| entry(path, None, name, n, listing(name), Message::List(name));
    let support = |path, name: &'static str| entry(path, None, name, app.in_folder(name).len(), folder(name), Message::Folder(name));
    let drafted = !(app.to.is_empty() && app.subject.is_empty() && app.body.text().trim().is_empty());

    let mut nav = column![].spacing(0);
    if app.mail_on {
        let compose = row![icon(PEN, Color::WHITE), bold("Compose").size(14)].spacing(9).align_y(Center);
        nav = nav.push(button(compose).width(Fill).padding([8, 14]).style(primary).on_press(Message::Go(Screen::Compose)));
        nav = nav.push(space().height(8));
    }
    nav = nav.push(support(INBOX, "Inbox"));
    nav = nav.push(list(STAR, "Starred", count("Starred")));
    nav = nav.push(support(CLOCK, "Snoozed"));
    if app.mail_on {
        nav = nav.push(entry(SEND, None, "Sent", 0, listing("Sent"), Message::Go(Screen::Sent)));
        nav = nav.push(entry(FILE, None, "Drafts", drafted as usize, app.screen == Screen::Compose, Message::Go(Screen::Compose)));
    }
    nav = nav.push(list(ARCHIVE, "Archive", count("Archive")));

    nav = nav.push(section("Labels", true, None));
    for (i, name) in LABELS.into_iter().enumerate() {
        nav = nav.push(entry(TAG, Some(label_color(i)), name, count(name), listing(name), Message::List(name)));
    }

    nav = nav.push(section("Team", app.team_open, Some(Message::Team)));
    if app.team_open {
        nav = nav.push(entry(USER, None, "Chat & groups", 0, app.screen == Screen::Chat, Message::Go(Screen::Chat)));
        if app.company_workspace() {
            nav = nav.push(entry(FILE, None, "Contracts", 0, app.screen == Screen::Contracts, Message::Go(Screen::Contracts)));
        }
        if !app.personal {
            nav = nav.push(support(MINE, "Assigned to me"));
            nav = nav.push(support(DASHED, "Unassigned"));
            nav = nav.push(support(CHECK, "Resolved"));
            if app.mail_on {
                nav = nav.push(entry(MAIL, None, "Mail", 0, app.screen == Screen::Inbox, Message::Go(Screen::Inbox)));
            }
            nav = nav.push(entry(USER, None, "Members", app.pending.len(), app.screen == Screen::Members, Message::Go(Screen::Members)));
        }
    }

    nav = nav.push(section("More", app.more, Some(Message::More)));
    if app.more {
        nav = nav.push(list(MAIL, "All mail", 0));
        nav = nav.push(entry(TRASH, Some(RED), "Trash", count("Trash"), listing("Trash"), Message::List("Trash")));
    }

    let name = crate::domain::person(&app.mailbox);
    // The address is in the account menu; this line says how others see you.
    let tone = [colors::green(), colors::red(), muted()][app.status];
    let state = row![mark(menu::kind(app.status), 10.0), text(menu::STATUSES[app.status]).size(12).color(tone)].spacing(6).align_y(Center);
    let who = column![bold(name).size(13), state];
    let me = button(row![menu::face(app.display_name(), app.status, 28), container(who).width(Fill).clip(true)].spacing(10).align_y(Center))
        .width(Fill)
        .padding(8)
        .style(item(app.menu))
        .on_press(Message::Menu);

    container(column![iced::widget::scrollable(nav).height(Fill), divider(), me].spacing(8))
        .padding(12)
        .width(240)
        .height(Fill)
        .style(fill(side()))
        .into()
}

/// Every screen: title, then content, with the same outer padding.
pub fn page<'a>(app: &App, title: &'a str, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let s = app.spacing;
    container(column![bold(title).size(TITLE), content.into()].spacing(s.casual_friends()))
        .padding(s.casual_friends())
        .width(Fill)
        .height(Fill)
        .into()
}
