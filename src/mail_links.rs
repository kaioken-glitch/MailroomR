//! A received message with its links as cards: setup links first, destination always shown.
use crate::links::{self, Risk};
use crate::theme::colors::{amber, muted};
use crate::ui::widgets::soft;
use crate::{App, Message};
use iced::widget::{button, column, container, row, text};
use iced::{Border, Element};

fn act(label: &'static str, message: Message) -> Element<'static, Message> {
    button(text(label).size(13)).padding([6, 12]).style(soft(true)).on_press(message).into()
}

pub fn view(app: &App, body: &str) -> Element<'static, Message> {
    let (shown, mut found) = links::from_body(body, &["mailroom.com.de"]);
    found.sort_by_key(|l| !(l.is_setup_link && l.risk_level < Risk::Danger));

    let mut out = column![].spacing(8);
    if let Some(code) = links::otp(body) {
        out = out.push(row![text(format!("Code: {code}")).size(14), act("Copy code", Message::CopyText(code))].spacing(8));
    }
    for link in found {
        let title = if link.is_setup_link && link.risk_level < Risk::Danger { "Account setup" } else { "Link" };
        let name = if link.label.is_empty() { link.domain.clone() } else { link.label.clone() };
        let mut item = column![text(format!("{title}: {name}")).size(14)].spacing(4);
        if link.risk_level == Risk::Blocked {
            item = item.push(text(format!("Blocked: {}", link.reasons.join(", "))).size(12).color(amber()));
        } else {
            item = item.push(text(link.url.clone()).size(12).color(muted()));
            if !link.reasons.is_empty() {
                item = item.push(text(link.reasons.join(", ")).size(12).color(amber()));
            }
            let confirming = app.confirm_link.as_deref() == Some(link.url.as_str());
            let open = if link.risk_level == Risk::Low || confirming {
                act(if confirming { "Open anyway" } else { "Open in browser" }, Message::OpenLink(link.url.clone()))
            } else {
                act("Open...", Message::ConfirmLink(link.url.clone()))
            };
            item = item.push(row![open, act("Copy link", Message::CopyText(link.url))].spacing(8));
        }
        out = out.push(container(item).padding(10).style(|_| container::Style {
            border: Border { color: muted(), width: 1.0, radius: 10.0.into() },
            ..Default::default()
        }));
    }
    out.push(crate::markup::view_owned(shown)).into()
}
