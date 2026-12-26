//! Account menu and presence badge, modelled on Arc's UserMenu.
use crate::theme::colors::{self, TEAL, ink, line, muted, surface};
use crate::ui::widgets::*;
use crate::{App, Message, Screen};
use iced::widget::{button, column, container, mouse_area, opaque, row, space, stack, text};
use iced::{Center, Color, Element, Fill};

pub const STATUSES: [&str; 3] = ["Online", "Busy", "Offline"];
const RED: Color = iced::color!(0xF87171);
/// Letters of the address that fit beside the copy button.
pub const ADDRESS_WIDTH: usize = 21;
const COPY: &str = "M9 9h11v11H9zM5 15H4V4h11v1";

/// A window onto `text` that moves along as `step` grows and wraps around.
fn marquee(text: &str, width: usize, step: usize) -> String {
    let length = text.chars().count();
    if length <= width {
        return text.to_string();
    }
    let gap = "   \u{2022}   ";
    let around = length + gap.chars().count();
    text.chars().chain(gap.chars()).cycle().skip(step % around).take(width).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn marquee_wraps_and_leaves_short_text_alone() {
        assert_eq!(super::marquee("a@b.de", 10, 7), "a@b.de");
        assert_eq!(super::marquee("abcdef", 3, 0), "abc");
        assert_eq!(super::marquee("abcdef", 3, 2), "cde");
        assert_eq!(super::marquee("abcdef", 3, 13), "abc");
    }
}

/// Each status differs in shape as well as colour: solid, barred, hollow.
fn dot<'a>(status: usize, size: f32) -> Element<'a, Message> {
    let color = [iced::color!(0x34D399), RED, iced::color!(0x8A8A8A)][status];
    let fill = if status == 2 { surface() } else { color };
    let mark: Element<'a, Message> = if status == 1 {
        container("").width(size * 0.5).height(2).style(move |_| container::Style { background: Some(Color::WHITE.into()), ..Default::default() }).into()
    } else {
        space::horizontal().width(0).into()
    };
    container(mark).center_x(size).center_y(size)
        .style(move |_| container::Style { background: Some(fill.into()), border: iced::Border { color: if status == 2 { color } else { surface() }, width: 2.0, radius: (size / 2.0).into() }, ..Default::default() })
        .into()
}

pub fn face<'a>(name: &str, status: usize, size: u32) -> Element<'a, Message> {
    stack![orb(name, size), container(dot(status, 12.0)).width(size).height(size).align_right(size).align_bottom(size)].into()
}

fn entry<'a>(lead: Element<'a, Message>, label: &'a str, color: Color, on: bool, msg: Message) -> Element<'a, Message> {
    let mut content = row![container(lead).center_x(16), text(label).size(13).color(color), space::horizontal()].spacing(12).align_y(Center);
    if on {
        content = content.push(icon(CHECK, TEAL));
    }
    button(content).width(Fill).padding([8, 8]).style(item(on)).on_press(msg).into()
}

/// The open panel, with a click-away layer behind it.
pub fn menu(app: &App) -> Element<'_, Message> {
    let header = row![face(app.display_name(), app.status, 36), column![
        bold(app.display_name()).size(13),
        container(text(marquee(&app.mailbox, ADDRESS_WIDTH, app.scroll)).size(12).color(muted()).wrapping(text::Wrapping::None)).width(Fill).clip(true)
    ].width(Fill),
    button(icon(if app.copied { CHECK } else { COPY }, if app.copied { TEAL } else { muted() })).padding(6).style(item(false)).on_press(Message::CopyAddress)].spacing(12).align_y(Center).padding(8);
    let mut list = column![header, divider()].spacing(4);
    for (i, label) in STATUSES.into_iter().enumerate() {
        list = list.push(entry(dot(i, 12.0), label, ink(), app.status == i, Message::Status(i)));
    }
    list = list.push(divider());
    for (i, other) in app.accounts.iter().enumerate() {
        let unread = other.unread();
        let name = text(marquee(&other.mailbox, ADDRESS_WIDTH + 2, 0)).size(12).wrapping(text::Wrapping::None);
        let count = text(if unread > 0 { format!("{unread} new") } else { String::new() }).size(12).color(TEAL);
        let line = row![orb(other.mailbox.as_str(), 16), container(name).width(Fill).clip(true), count].spacing(12).align_y(Center);
        list = list.push(button(line).width(Fill).padding([8, 8]).style(item(false)).on_press(Message::Switch(i)));
    }
    list = list.push(entry(icon(USER, muted()), "Add another account", ink(), false, Message::AddAccount));
    let theme = if colors::dark() { "Light theme" } else { "Dark theme" };
    let list = list
        .push(divider())
        .push(entry(icon(SORT, muted()), "Settings", ink(), false, Message::Go(Screen::Settings)))
        .push(entry(icon(BULB, muted()), theme, ink(), false, Message::ToggleDark))
        .push(divider())
        .push(entry(icon(PANEL, RED), "Sign out", RED, false, Message::SignOut));
    let panel = container(list).padding(8).width(248)
        .style(|_| container::Style { background: Some(surface().into()), border: round(16.0, line()), shadow: iced::Shadow { color: Color { a: 0.4, ..Color::BLACK }, offset: iced::Vector::new(0.0, 8.0), blur_radius: 24.0 }, ..Default::default() });
    let away = mouse_area(container("").width(Fill).height(Fill)).on_press(Message::Menu);
    stack![away, container(opaque(panel)).width(Fill).height(Fill).align_bottom(Fill).padding(iced::Padding { top: 0.0, right: 0.0, bottom: 64.0, left: 8.0 })].into()
}
