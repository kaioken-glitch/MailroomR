use crate::theme::colors::{TEAL, bg, ink, line, muted, surface};
use crate::ui::widgets::*;
use crate::{App, Message, Screen};
use iced::widget::{button, column, container, image, row, space, stack, text, text_input};
use iced::{Center, ContentFit, Element, Fill};

/// Built into the program, so the .exe runs on any PC.
static ART: std::sync::LazyLock<image::Handle> =
    std::sync::LazyLock::new(|| image::Handle::from_bytes(include_bytes!("../../../assets/art.jpg").as_slice()));

/// Shape check only. The server decides who may sign in to a workspace.
fn plausible(email: &str) -> bool {
    email.trim().split_once('@').is_some_and(|(user, host)| !user.is_empty() && host.contains('.'))
}

fn input<'a>(hint: &str, value: &str) -> text_input::TextInput<'a, Message> {
    text_input(hint, value).padding([12, 16]).style(field)
}

fn wide<'a>(label: &'a str, to: Option<Message>) -> Element<'a, Message> {
    button(bold(label).center()).width(Fill).padding(12).style(primary).on_press_maybe(to).into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let ok = plausible(&app.email);
    let server = || column![bold("Server"), input("https://yourcompany.example.com", &app.server).on_input(Message::Server)].spacing(8);
    let email = |label| column![bold(label), input("you@company.com", &app.email).on_input(Message::Email)].spacing(8);
    let heading = |title, sub| column![bold(title).size(20), text(sub).color(muted())].spacing(4);
    let card = |content, width: u32| container(container(content).padding(24).width(width).style(boxed(surface(), 24.0))).center(Fill);

    match app.screen {
        Screen::MagicLink => card(
            column![heading("Sign in to Mailroom", "Get a sign-in code by email."), email("Work email"), server(), text(&app.note_auth).size(13).color(muted()),
                wide("Email me a code", ok.then_some(Message::RequestCode)), divider(),
                container(text("By continuing, you agree to the Terms and Privacy Policy.").size(13).color(muted())).center_x(Fill)]
            .spacing(16),
            400,
        )
        .into(),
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
        _ => {
            let form = column![logo(100), heading("Sign in to Mailroom", "Pick up where your team left off."), email("Work email"), server(),
                wide("Email me a code", ok.then_some(Message::RequestCode)),
                text(&app.note_auth).size(13).color(muted())]
            .spacing(16)
            .width(336);
            let quote = container(column![text("“Reviews used to take days. Now we finish before lunch.”"),
                row![orb("Sofia Ramirez", 32), column![bold("Sofia Ramirez").size(13), text("Head of design, Northwind").size(12).color(muted())]].spacing(12)]
            .spacing(12))
            .padding(16)
            .width(310)
            .style(boxed(surface(), 18.0));
            let art = stack![
                image(ART.clone()).width(400).height(622).content_fit(ContentFit::Cover).border_radius(16.0),
                container(quote).align_bottom(622).padding(32),
            ];
            container(container(row![art, container(form).center_y(622).padding([0, 32])]).padding(8).style(boxed(bg(), 24.0))).center(Fill).into()
        }
    }
}
