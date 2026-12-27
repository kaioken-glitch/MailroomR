use crate::domain::internal;
use crate::theme::colors::{TEAL, bg, muted, side};
use crate::ui::widgets::*;
use crate::{App, Message};
use iced::widget::{button, column, container, row, space, text, text_editor, text_input};
use iced::{Center, Element, Fill};

pub fn view(app: &App) -> Element<'_, Message> {
    let field_row = |label, hint, value: &str, on: fn(String) -> Message| {
        row![text(label).size(13).color(muted()).width(64), text_input(hint, value).on_input(on).padding([8, 12]).style(field)].align_y(Center)
    };
    let known = app.mail.iter().find(|m| m.company == app.to);
    let (note, color) = match known {
        Some(m) if m.verified && internal(&m.company, &app.mailbox) => (format!("{} · Internal", m.company), muted()),
        Some(m) if m.verified => (format!("{} · Verified", m.company), TEAL),
        Some(_) => ("Earlier mail from this address was unverified".to_string(), iced::color!(0xFBBF24)),
        None => (format!("From {}", app.mailbox), muted()),
    };
    let body = text_editor(&app.body).placeholder("Write your message").on_action(Message::Body).padding(16).height(Fill);
    let status = if !app.send_note.is_empty() { app.send_note.as_str() } else if app.saved { "Draft saved for this session" } else { "" };
    let ready = !app.sending && app.to.contains('@') && !app.body.text().trim().is_empty();
    let footer = row![
        button(text("Discard").size(13)).padding([8, 14]).style(soft(false)).on_press(Message::Discard),
        space::horizontal(),
        text(status).size(12).color(muted()),
        button(text("Save draft").size(13)).padding([8, 14]).style(soft(false)).on_press(Message::SaveDraft),
        button(row![icon(SEND, iced::Color::WHITE), text("Send").size(13)].spacing(6)).padding([8, 14]).style(primary).on_press_maybe(ready.then_some(Message::SendNew)),
    ]
    .spacing(8)
    .align_y(Center);
    let content = column![
        bold("New message").size(20),
        field_row("To", "name@example.com", &app.to, Message::To),
        container(text(note).size(12).color(color)).padding(iced::padding::left(64)),
        field_row("Subject", "What is it about?", &app.subject, Message::Subject),
        divider(),
        body,
        text("Test release: mail is not end-to-end encrypted.").size(12).color(muted()),
        footer,
    ]
    .spacing(12)
    .max_width(820);
    container(container(container(content).center_x(Fill).padding(24)).style(boxed(bg(), 14.0)).height(Fill)).padding(8).style(fill(side())).into()
}
