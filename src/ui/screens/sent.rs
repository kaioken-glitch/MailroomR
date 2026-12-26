use crate::theme::colors::{bg, muted, side};
use crate::ui::widgets::*;
use crate::{App, Message};
use iced::widget::{column, container, row, scrollable, space, text};
use iced::{Element, Fill};

pub fn view(app: &App) -> Element<'_, Message> {
    let mut list = column![bold("Sent").size(20)].spacing(20);
    if app.outbox.is_empty() {
        list = list.push(text("Nothing sent yet").color(muted()));
    }
    for m in &app.outbox {
        list = list.push(
            column![
                row![bold(m.subject.as_str()).size(14), space::horizontal(), text(m.time.as_str()).size(12).color(muted())],
                text(format!("To {}", m.company)).size(12).color(muted()),
                text(m.body.as_str()).size(13),
                divider(),
            ]
            .spacing(6),
        );
    }
    let page = scrollable(container(list.max_width(820)).center_x(Fill).padding(24)).height(Fill);
    container(container(page).style(boxed(bg(), 14.0)).height(Fill)).padding(8).style(fill(side())).into()
}
