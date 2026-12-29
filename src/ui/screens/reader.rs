use crate::theme::spacing::BODY;
use crate::ui::widgets::{action, card, page};
use crate::{App, Message, Screen};
use iced::Element;
use iced::widget::{column, text};

pub fn view(app: &App, index: usize) -> Element<'_, Message> {
    let s = app.spacing;
    let mail = &app.mail[index];

    let header = column![
        text(mail.subject).size(24.0),
        text(mail.from).size(BODY).style(text::secondary),
    ]
    .spacing(s.best_friends());

    let letter = column![header, crate::markup::view(mail.body)].spacing(s.friends());

    let content = column![card(app, letter), action(app, "Back to inbox", Message::Go(Screen::Inbox))]
        .spacing(s.friends());

    page(app, "Message", content)
}
