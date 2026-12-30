//! A received message with its links as cards: setup links first, destination always shown.
use crate::links::{self, Link, Risk};
use crate::theme::colors::{amber, muted};
use crate::ui::widgets::soft;
use crate::{App, Message};
use iced::widget::{button, column, container, row, text};
use iced::{Border, Element, Fill};

fn act(label: &'static str, message: Message) -> Element<'static, Message> {
    button(text(label).size(13)).padding([6, 12]).style(soft(true)).on_press(message).into()
}

const WRAP: text::Wrapping = text::Wrapping::WordOrGlyph;

/// Buttons for one link. The full address appears only while confirming an outside link.
fn actions(app: &App, link: Link) -> Element<'static, Message> {
    if link.risk_level == Risk::Blocked {
        return text("Blocked: unsafe link").size(12).color(amber()).into();
    }
    let confirming = app.confirm_link.as_deref() == Some(link.url.as_str());
    let open = if confirming {
        act("Open anyway", Message::OpenLink(link.url.clone()))
    } else if link.risk_level == Risk::Low {
        act("Open", Message::OpenLink(link.url.clone()))
    } else {
        act("Open...", Message::ConfirmLink(link.url.clone()))
    };
    let mut out = column![].spacing(4);
    // "external domain" is already clear from the domain shown, so only real problems are listed.
    let warnings: Vec<&str> = link.reasons.iter().map(String::as_str).filter(|r| *r != "external domain").collect();
    if !warnings.is_empty() {
        out = out.push(text(warnings.join(", ")).size(12).color(amber()));
    }
    if confirming {
        out = out.push(text(link.url.clone()).size(12).color(muted()).wrapping(WRAP));
    }
    out.push(row![open, act("Copy link", Message::CopyText(link.url))].spacing(8)).into()
}

fn short(name: &str) -> String {
    let cut: String = name.chars().take(40).collect();
    if cut.len() < name.len() { format!("{cut}...") } else { cut }
}

pub fn view(app: &App, body: &str) -> Element<'static, Message> {
    let (shown, found) = links::from_body(body, &["mailroom.com.de"]);
    let (mut setup, mut others): (Vec<Link>, Vec<Link>) =
        found.into_iter().partition(|l| l.is_setup_link && l.risk_level < Risk::Danger);
    others.splice(0..0, setup.split_off(setup.len().min(2)));

    let mut out = column![].spacing(10);
    for link in setup {
        let card = column![text(format!("Sign-in or setup link · {}", link.domain)).size(14).wrapping(WRAP), actions(app, link)].spacing(8);
        out = out.push(container(card).padding(12).width(Fill).style(|_| container::Style {
            border: Border { color: muted(), width: 1.0, radius: 10.0.into() },
            ..Default::default()
        }));
    }
    if let Some(code) = links::otp(body) {
        out = out.push(row![text(format!("Code: {code}")).size(14), act("Copy code", Message::CopyText(code))].spacing(8));
    }
    out = out.push(crate::markup::view_owned(shown));

    if let Some(key) = others.first().map(|l| l.url.clone()) {
        let open = app.show_links.as_deref() == Some(key.as_str());
        let count = others.len();
        let label = format!("{} {count} {}", if open { "Hide" } else { "Show" }, if count == 1 { "link" } else { "links" });
        out = out.push(button(text(label).size(13)).padding([6, 12]).style(soft(true)).on_press(Message::ToggleLinks(key)));
        if open {
            for link in others {
                let name = if link.label.is_empty() { link.domain.clone() } else { format!("{} · {}", short(&link.label), link.domain) };
                out = out.push(column![text(name).size(13).wrapping(WRAP), actions(app, link)].spacing(4));
            }
        }
    }
    out.into()
}
