use crate::theme::colors::{TEAL, ink, line, muted, surface};
use crate::ui::widgets::*;
use crate::{App, Message, Screen};
use iced::widget::{button, column, container, row, rule, space, text, text_input};
use iced::{Center, Element, Fill};

/// Shape check only. The server decides who may sign in to a workspace.
fn plausible(email: &str) -> bool {
    email.trim().split_once('@').is_some_and(|(user, host)| !user.is_empty() && host.contains('.'))
}

fn input<'a>(hint: &str, value: &str) -> text_input::TextInput<'a, Message> {
    text_input(hint, value).padding([12, 16]).style(field)
}

fn google<'a>() -> Element<'a, Message> {
    button(bold("Continue with Google").center()).width(Fill).padding(12).style(soft(true)).on_press(Message::Google).into()
}

fn wide<'a>(label: &'a str, to: Option<Message>) -> Element<'a, Message> {
    button(bold(label).center()).width(Fill).padding(12).style(primary).on_press_maybe(to).into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let ok = plausible(&app.email);
    let heading = |title, sub| column![bold(title).size(20), text(sub).color(muted())].spacing(4);
    let card = |content, width: u32| container(container(content).padding(24).width(width).style(boxed(surface(), 24.0))).center(Fill);

    match app.screen {
        Screen::Verify => {
            let mut boxes = row![].spacing(8);
            for i in 0..6 {
                let digit = app.code.chars().nth(i).map(String::from).unwrap_or_default();
                let edge = if i == app.code.len() { TEAL } else { line() };
                boxes = boxes.push(container(bold(digit).size(20).color(ink())).center_x(48).center_y(56)
                    .style(move |_| container::Style { border: round(12.0, edge), ..Default::default() }));
            }
            let ready = app.code.len() == 6;
            card(
                column![heading("Verification code", "Enter the six digit code we emailed you. It expires in 10 minutes."), boxes,
                    input("Type the code", &app.code).on_input(Message::Code),
                    wide("Verify", ready.then_some(Message::VerifyCode)), text(&app.note_auth).size(13).color(muted()),
                    row![button(text("Use a different email").size(13)).style(soft(false)).on_press(Message::Go(Screen::SignIn)),
                        space::horizontal(),
                        button(text("Send a new code").size(13)).style(soft(false)).on_press(Message::RequestCode)]]
                .spacing(16),
                376,
            )
            .into()
        }
        // SignIn and MagicLink share one card.
        _ => {
            let email = input("you@company.com", &app.email)
                .on_input(Message::Email)
                .on_submit_maybe(ok.then_some(Message::RequestCode));
            let or = row![rule::horizontal(1), text("or").size(13).color(muted()), rule::horizontal(1)]
                .spacing(12)
                .align_y(Center);
            card(
                column![logo(100), heading("Sign in to Mailroom", "Pick up where your team left off."),
                    column![bold("Work email"), email].spacing(8),
                    column![bold("Company workspace (optional)"), input("Leave empty for your personal inbox", crate::api::company(&app.server)).on_input(Message::Company)].spacing(8),
                    wide("Email me a code", ok.then_some(Message::RequestCode)),
                    or,
                    google(),
                    text(&app.note_auth).size(13).color(muted()),
                    container(text("By continuing, you agree to the Terms and Privacy Policy.").size(13).color(muted())).center_x(Fill)]
                .spacing(16),
                400,
            )
            .into()
        }
    }
}
