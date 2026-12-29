//! What an invited person sees before the workspace opens: the invitation, the policy, then in.
use crate::api::Invitation;
use crate::theme::colors::{bg, muted, side, surface, TEAL};
use crate::ui::widgets::*;
use crate::{App, Message};
use iced::widget::{button, checkbox, column, container, row, scrollable, space, text};
use iced::{Center, Element, Fill};

/// Progress through joining, kept per account.
#[derive(Default)]
pub struct Join {
    pub info: Option<Invitation>,
    /// 0 invitation, 1 policy, 2 joined.
    pub step: u8,
    pub agreed: bool,
    pub busy: bool,
    pub error: String,
}

fn pill<'a>(label: &'a str, to: Option<Message>) -> Element<'a, Message> {
    button(bold(label).size(13)).padding([10, 20]).style(primary).on_press_maybe(to).into()
}

fn quiet<'a>(label: &'a str, to: Message) -> Element<'a, Message> {
    button(text(label).size(13)).padding([10, 16]).style(soft(false)).on_press(to).into()
}

fn steps<'a>(app: &'a App, join: &'a Join) -> Element<'a, Message> {
    let company = join.info.as_ref().map_or(app.workspace.as_str(), |i| i.company.as_str());
    let mut nav = column![container(bold(company).size(14)).padding([8, 8])].spacing(2);
    for (n, (mark, label)) in [(MAIL, "Invitation"), (TAG, "Company policy"), (INBOX, "Ready")].into_iter().enumerate() {
        let here = usize::from(join.step) == n;
        let done = usize::from(join.step) > n;
        let color = if here || done { TEAL } else { muted() };
        let line = row![icon(if done { CHECK } else { mark }, color), text(label).size(13).color(if here { TEAL } else { muted() })]
            .spacing(10)
            .align_y(Center);
        nav = nav.push(container(line).width(Fill).padding([8, 8]).style(move |t| {
            let mut style = container::transparent(t);
            if here {
                style.background = Some(crate::theme::colors::tint().into());
                style.border.radius = 10.0.into();
            }
            style
        }));
    }
    let me = row![orb(app.display_name(), 32), column![bold(app.display_name()).size(13), text(&app.email).size(11).color(muted())]]
        .spacing(10)
        .align_y(Center);
    container(column![nav, space::vertical(), container(me).padding(8)]).padding(8).width(224).height(Fill).into()
}

fn invitation<'a>(info: &'a Invitation) -> (Element<'a, Message>, Element<'a, Message>) {
    let meta = row![icon(MAIL, muted()), text(&info.email).size(13).color(muted()), text("Role").size(13).color(muted()), bold(&info.role).size(13).color(TEAL)]
        .spacing(8)
        .align_y(Center);
    let by = info.invited_by.as_str();
    let note = row![
        orb(&info.invited_by, 32),
        column![
            bold(by).size(13),
            text(format!("Join us on Mailroom. It's where {} handles mail, chat and project folders.", info.company)).size(14),
        ]
        .spacing(6)
    ]
    .spacing(12);
    let body = column![bold(format!("You're invited to join {}", info.company)).size(22), meta, note].spacing(20);
    let actions = row![quiet("Not now", Message::SignOut), space::horizontal(), pill("Read the company policy", Some(Message::JoinStep(1)))];
    (body.into(), actions.align_y(Center).into())
}

fn policy<'a>(join: &'a Join, info: &'a Invitation) -> (Element<'a, Message>, Element<'a, Message>) {
    let mut rules = column![].spacing(8);
    for (n, rule) in info.rules.iter().enumerate() {
        let mark = [MAIL, USER, TAG, KEY][n % 4];
        rules = rules.push(
            container(row![icon(mark, muted()), text(rule).size(14)].spacing(12).align_y(Center))
                .width(Fill)
                .padding([12, 14])
                .style(boxed(surface(), 12.0)),
        );
    }
    let body = column![
        bold(format!("{} company policy", info.company)).size(22),
        text(format!("Version {}", info.version)).size(13).color(muted()),
        rules,
        text(&info.clause).size(14),
        checkbox(join.agreed).label("I have read this policy and accept it").on_toggle(Message::Agree).size(18).text_size(14),
    ]
    .spacing(16);
    let ready = join.agreed && !join.busy;
    let actions = row![
        quiet("Back", Message::JoinStep(0)),
        space::horizontal(),
        pill(if join.busy { "Joining..." } else { "Accept and join" }, ready.then_some(Message::Accept))
    ];
    (body.into(), actions.align_y(Center).into())
}

pub fn view<'a>(app: &'a App, join: &'a Join) -> Element<'a, Message> {
    let (body, actions) = match &join.info {
        Some(info) if join.step == 0 => invitation(info),
        Some(info) if join.step == 1 => policy(join, info),
        Some(info) => (
            column![
                bold(format!("You're in {}", info.company)).size(22),
                text(format!("Your {} access is ready.", info.role)).color(muted()),
            ]
            .spacing(8)
            .into(),
            row![space::horizontal(), pill("Open inbox", Some(Message::Joined))].into(),
        ),
        None => (
            text(if join.error.is_empty() { "Loading your invitation..." } else { "Your invitation didn't load." }).color(muted()).into(),
            row![quiet("Sign out", Message::SignOut), space::horizontal(), pill("Try again", (!join.error.is_empty()).then_some(Message::ReloadInvitation))].into(),
        ),
    };
    let column = column![
        scrollable(container(container(body).width(Fill).max_width(620).padding(32)).center_x(Fill)).height(Fill),
        container(column![text(&join.error).size(13).color(iced::color!(0xF87171)), actions].spacing(8)).width(Fill).max_width(620).padding([20, 32]),
    ]
    .width(Fill)
    .align_x(Center);
    let panel = container(column).width(Fill).height(Fill).style(boxed(bg(), 14.0));
    container(row![steps(app, join), panel]).padding(8).style(fill(side())).into()
}
