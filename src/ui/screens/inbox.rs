use crate::domain::{internal, person};
use crate::theme::colors::{amber, green, ink, muted, TEAL};
use crate::ui::widgets::*;
use crate::{App, Message};
use iced::widget::{button, column, container, row, scrollable, space, text};
use iced::{Center, Color, Element, Fill};

pub fn view(app: &App) -> Element<'_, Message> {
    let unread = app.mail.iter().filter(|m| m.unread).count();
    let top = row![
        icon(PANEL, muted()),
        bold("Inbox").size(16),
        space::horizontal(),
        text(format!("{} messages, {unread} unread", app.mail.len())).size(13).color(muted())
    ]
    .spacing(16)
    .align_y(Center)
    .height(56)
    .padding([0, 20]);

    let body: Element<'_, Message> = if app.mail.is_empty() {
        container(
            column![
                bold(if app.load_error.is_empty() { "No messages yet" } else { "Couldn't load messages" }).size(15),
                text(if app.load_error.is_empty() { "New threads will appear here once mail arrives." } else { app.load_error.as_str() })
                    .size(13)
                    .color(muted()),
            ]
            .spacing(6)
            .align_x(Center),
        )
        .width(Fill)
        .height(Fill)
        .center_x(Fill)
        .center_y(Fill)
        .into()
    } else {
        let mut list = column![];
        for (i, m) in app.mail.iter().enumerate() {
            let dot = container(text(if m.unread { "•" } else { "" }).size(8).color(TEAL)).width(8);
            let color = match (m.verified, internal(&m.company, &app.mailbox)) {
                (false, _) => amber(),
                (true, true) => muted(),
                (true, false) => green(),
            };
            // A different shape for each, not only a different colour.
            let standing = if !m.verified { ALERT } else if internal(&m.company, &app.mailbox) { USER } else { CHECK };
            let head = row![
                bold(person(&m.from)).size(13),
                icon(standing, color),
                space::horizontal(),
                text(m.time.as_str()).size(12).color(muted())
            ]
            .spacing(8)
            .align_y(Center);
            let preview = row![
                bold(m.subject.as_str()).size(13).wrapping(text::Wrapping::None),
                text(crate::links::from_body(&m.body, &[]).0.replace('\n', " ")).size(13).color(muted()).wrapping(text::Wrapping::None)
            ]
            .spacing(8);
            let line = row![dot, orb(&m.from, 34), column![head, container(preview).width(Fill).clip(true)].spacing(4)]
                .spacing(12)
                .align_y(Center);
            list = list
                .push(
                    button(line)
                        .width(Fill)
                        .height(60)
                        .padding([8, 8])
                        .style(|_, s| button::Style {
                            background: (s == button::Status::Hovered).then_some(Color { a: 0.06, ..Color::WHITE }.into()),
                            text_color: ink(),
                            ..Default::default()
                        })
                        .on_press(Message::Open(i)),
                )
                .push(divider());
        }
        scrollable(container(list).padding(iced::padding::right(12))).height(Fill).into()
    };

    let panel = column![top, divider(), body].width(Fill);
    framed(panel)
}