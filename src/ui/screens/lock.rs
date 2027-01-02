use crate::theme::colors::{muted, surface};
use crate::ui::widgets::*;
use crate::{App, Message};
use iced::widget::{button, column, container, text, text_input};
use iced::{Center, Element, Fill};

pub fn view(app: &App) -> Element<'_, Message> {
    let ready = crate::session::valid(&app.lock.input);
    let pin = text_input("PIN", &app.lock.input)
        .secure(true)
        .on_input(Message::PinInput)
        .on_submit_maybe(ready.then_some(Message::Unlock))
        .padding([10, 12])
        .style(field);
    let forgot = button(text("Forgot PIN? Sign out").size(13)).style(soft(false)).on_press(Message::ForgotPin);
    let card = column![
        logo(80),
        bold("Mailroom is locked").size(20),
        text("Enter your PIN to continue.").color(muted()),
        pin,
        button(container(bold("Unlock")).center_x(Fill)).width(Fill).padding(12).style(primary).on_press_maybe(ready.then_some(Message::Unlock)),
        text(&app.lock.note).size(13).color(muted()),
        forgot
    ]
    .spacing(16)
    .align_x(Center);
    container(container(card).padding(24).width(360).style(boxed(surface(), 24.0))).center(Fill).into()
}
