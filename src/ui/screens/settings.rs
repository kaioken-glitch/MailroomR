use crate::domain::{CHANNELS, EVENTS};
use crate::theme::colors::{self, TEAL, amber, ink, line, muted, red, side, surface};
use crate::ui::widgets::*;
use crate::{App, Message, Screen};
use iced::widget::{button, column, container, pick_list, row, scrollable, space, text, text_input, toggler};
use iced::{Center, Element, Fill};

const SECTIONS: [(&str, &str); 6] = [("General", SORT), ("Appearance", BULB), ("Notifications", BELL), ("Security", KEY), ("Members", USER), ("Billing", CARD)];
const SIZES: [&str; 3] = ["Small", "Default", "Large"];
type Item<'a> = (usize, &'static str, &'static str, &'static str, Element<'a, Message>);

/// Segmented control: (label, selected, message).
fn segments<'a>(options: impl IntoIterator<Item = (&'static str, bool, Message)>) -> Element<'a, Message> {
    let mut r = row![].spacing(2);
    for (label, on, msg) in options {
        r = r.push(button(text(label).size(13)).padding([5, 14]).style(soft(on)).on_press(msg));
    }
    container(r).padding(3).style(boxed(surface(), 12.0)).into()
}

fn switch<'a>(on: bool, msg: impl Fn(bool) -> Message + 'a) -> Element<'a, Message> {
    toggler(on).size(22).on_toggle(msg).into()
}

fn act<'a>(label: &'static str, msg: Message) -> Element<'a, Message> {
    button(text(label).size(13)).padding([8, 16]).style(soft(false)).on_press(msg).into()
}

fn pin(app: &App) -> Element<'_, Message> {
    let (label, msg) = if app.lock.enabled() { ("Remove PIN", Message::RemovePin) } else { ("Set PIN", Message::SetPin) };
    let ready = app.token.is_some() && crate::session::valid(&app.lock.input);
    let input = text_input("PIN", &app.lock.input).secure(true).on_input(Message::PinInput).size(13).padding([10, 12]).width(120).style(field);
    let act = button(text(label).size(13)).padding([8, 16]).style(soft(false)).on_press_maybe(ready.then_some(msg));
    column![row![input, act].spacing(8).align_y(Center), text(&app.lock.note).size(11).color(muted())].spacing(4).into()
}

fn items(app: &App) -> Vec<Item<'_>> {
    let dark = colors::dark();
    let signed = app.token.is_some();
    let mut all: Vec<Item<'_>> = vec![
        (0, CARD, "Workspace name", "Shown on the members page.", text_input("Workspace", &app.workspace).on_input(Message::Workspace).size(13).padding([10, 12]).width(240).style(field).into()),
        (0, USER, "Status", "Shown as a badge on your picture.", segments((0..3).map(|i| (crate::ui::widgets::menu::STATUSES[i], app.status == i, Message::Status(i))))),
        (1, BULB, "Theme", "Pick light or dark.", segments([("Light", !dark, if dark { Message::ToggleDark } else { Message::Tab(app.tab) }), ("Dark", dark, if dark { Message::Tab(app.tab) } else { Message::ToggleDark })])),
        (1, PANEL, "Density", "Compact fits more threads in the list.", segments([("Comfortable", !app.compact, Message::Compact(false)), ("Compact", app.compact, Message::Compact(true))])),
        (1, SEARCH, "Text size", "Scales the whole app.", pick_list(SIZES, Some(app.size), Message::Size).text_size(13).padding([10, 12]).width(240).style(|_, _| pick_list::Style { text_color: ink(), placeholder_color: muted(), handle_color: muted(), background: surface().into(), border: round(12.0, line()) }).into()),
        (1, INBOX, "Sidebar counts", "Show counts beside each view.", switch(app.counts, Message::Counts)),
    ];
    for (e, event) in EVENTS.into_iter().enumerate() {
        let mut boxes = row![].spacing(16);
        for (c, name) in CHANNELS.into_iter().enumerate() {
            boxes = boxes.push(column![text(name).size(11).color(muted()), switch(app.notify[e][c], move |v| Message::Notify(e, c, v))].spacing(4).align_x(Center));
        }
        all.push((2, BELL, event, "Where this reaches you.", boxes.into()));
    }
    all.extend([
        (2, CLOCK, "Quiet hours", "Pause alerts from 6 PM to 8 AM.", switch(app.quiet, Message::Quiet)),
        (3, KEY, "Session", if signed { "Stays signed in on this computer for up to 30 days." } else { "You are not signed in." }, if signed { button(text("Sign out").size(13).color(red())).padding([8, 16]).style(soft(false)).on_press(Message::SignOut).into() } else { act("Sign in", Message::Go(Screen::SignIn)) }),
        (3, KEY, "App lock", if !signed { "Sign in to set a PIN." } else if app.lock.enabled() { "Asks for your PIN at startup and after 10 idle minutes. Enter it to remove the lock." } else { "Optional PIN of 4 to 8 digits. It hides the window and does not encrypt anything." }, pin(app)),
        (3, ALERT, "Encryption", "Not built yet. Use made-up data only.", text("Off").size(13).color(amber()).into()),
        (3, KEY, "Server", "Sign out to change it.", text(&app.server).size(13).color(muted()).into()),
        (4, USER, "Team members", "Invite people and set roles.", act("Open members", Message::Go(Screen::Members))),
        (5, CARD, "Plan", "Demo workspace. Billing is not set up.", text("Demo").size(13).color(muted()).into()),
    ]);
    all
}

pub fn view(app: &App) -> Element<'_, Message> {
    let search = text_input("Search settings", &app.settings_search).on_input(Message::SettingsSearch).size(13).padding([10, 16]).width(300).style(field);
    let head = row![bold("Settings").size(14), space::horizontal(), search].align_y(Center).height(56).padding([0, 20]);

    let mut nav = column![].spacing(4);
    for (i, (name, path)) in SECTIONS.into_iter().enumerate() {
        let on = app.tab == i;
        let color = if on { TEAL } else { muted() };
        nav = nav.push(button(row![icon(path, color), text(name).size(14).color(if on { TEAL } else { ink() })].spacing(12).align_y(Center)).width(Fill).padding([8, 12]).style(item(on)).on_press(Message::Tab(i)));
    }

    // Choosing a section puts it at the top; a search looks through all of them.
    let q = app.settings_search.to_lowercase();
    let mut body = column![].spacing(24).max_width(720);
    let mut last = usize::MAX;
    for (section, path, title, about, control) in items(app) {
        let hit = if q.is_empty() { section >= app.tab } else { format!("{title} {about}").to_lowercase().contains(&q) };
        if !hit {
            continue;
        }
        if section != last {
            body = body.push(container(bold(SECTIONS[section].0).size(16)).padding(iced::padding::top(if last == usize::MAX { 0 } else { 24 })));
            last = section;
        }
        let words = column![bold(title).size(14), text(about).size(13).color(muted())].spacing(4).width(Fill);
        body = body.push(row![container(icon(path, muted())).padding(iced::padding::top(2)), words, control].spacing(8).align_y(Center));
    }
    if last == usize::MAX {
        body = body.push(text("No settings match").color(muted()));
    }

    let rail = container(nav).width(200).height(Fill).padding(8).style(fill(side()));
    let main = row![rail, container("").width(1).height(Fill).style(fill(line())), scrollable(container(body).padding(32).center_x(Fill)).width(Fill).height(Fill)];
    framed(column![head, divider(), main])
}
