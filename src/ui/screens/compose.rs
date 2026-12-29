use crate::domain::internal;
use crate::theme::colors::{amber, green, muted};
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
        Some(m) if m.verified => (format!("{} · Verified", m.company), green()),
        Some(_) => ("Earlier mail from this address was unverified".to_string(), amber()),
        None if !app.personal && !app.company_name.is_empty() => (format!("Sending as {} \u{b7} {}", app.company_name, app.mailbox), muted()),
        None => (format!("From {}", app.mailbox), muted()),
    };
    let body = text_editor(&app.body).placeholder("Write your message").on_action(Message::Body).padding(16).height(Fill);
    // Errors get their own line so a long reason is never squeezed out of the footer.
    let failed = !matches!(app.send_note.as_str(), "" | "Sent" | "Sending...");
    let status: Element<'_, Message> = if !app.send_note.is_empty() && !failed {
        send_status(&app.send_note)
    } else {
        text(if app.saved { "Draft saved for this session" } else { "" }).size(12).color(muted()).into()
    };
    let contract = app.company_workspace() && app.contract.on(&app.subject);
    let ready = !app.sending && app.to.contains('@') && (contract || !app.body.text().trim().is_empty());
    let footer = row![
        button(text("Discard").size(13)).padding([8, 14]).style(soft(false)).on_press(Message::Discard),
        space::horizontal(),
        status,
        button(text("Save draft").size(13)).padding([8, 14]).style(soft(false)).on_press(Message::SaveDraft),
        button(row![icon(SEND, iced::Color::WHITE), text("Send").size(13)].spacing(6)).padding([8, 14]).style(primary).on_press_maybe(ready.then_some(Message::SendNew)),
    ]
    .spacing(8)
    .align_y(Center);
    let mut content = column![
        bold("New message").size(20),
        field_row("To", "name@example.com", &app.to, Message::To),
        container(text(note).size(12).color(color)).padding(iced::padding::left(64)),
        field_row("Subject", "What is it about?", &app.subject, Message::Subject),
        divider(),
        body,
        text("Test release: mail is not end-to-end encrypted.").size(12).color(muted()),
    ]
    .spacing(12)
    .max_width(820);
    if app.company_workspace() {
        content = content.push(crate::contract::strip(app));
    }
    if failed {
        content = content.push(send_status(&app.send_note));
    }
    content = content.push(footer);
    framed(container(content).center_x(Fill).padding(24))
}
