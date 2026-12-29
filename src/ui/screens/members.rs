use crate::theme::colors::{TEAL, amber, bg, green, muted};
use crate::ui::widgets::*;
use crate::{App, Message};
use iced::widget::{button, column, container, pick_list, row, scrollable, space, text, text_input};
use iced::{Center, Color, Element, Fill};

const ROLES: [&str; 2] = ["Admin", "Member"];

fn role_color(role: &str) -> Color {
    match role {
        "Owner" => iced::color!(0xD97706),
        "Admin" => iced::color!(0x8B5CF6),
        _ => TEAL,
    }
}

fn dot<'a>(color: Color) -> Element<'a, Message> {
    container("")
        .width(13)
        .height(13)
        .style(move |_| container::Style {
            background: Some(color.into()),
            border: iced::Border { color: bg(), width: 2.0, radius: 7.0.into() },
            ..Default::default()
        })
        .into()
}

/// Where an invitation stands. Older servers send nothing, so nothing is shown.
fn standing<'a>(status: &str) -> Element<'a, Message> {
    let (kind, word, color) = match status {
        "active" => (Mark::Solid, "Joined", green()),
        "invited" => (Mark::Ticked, "Invited", amber()),
        "ended" => (Mark::Hollow, "Ended", muted()),
        _ => return space::horizontal().width(0).into(),
    };
    row![mark(kind, 11.0), text(word).size(12).color(color)].spacing(6).align_y(Center).width(72).into()
}

fn tinted(color: Color) -> iced::Border {
    round(999.0, Color { a: 0.5, ..color })
}

pub fn view(app: &App) -> Element<'_, Message> {
    let head = row![
        bold(format!("{} access", app.workspace)).size(16),
        space::horizontal(),
        // Older servers don't say who joined, so don't claim nobody has.
        text(match app.pending.iter().filter(|i| i.status == "active").count() {
            0 => format!("{} invited", app.pending.len()),
            joined => format!("{} invited, {joined} of them joined", app.pending.len()),
        })
            .size(13)
            .color(muted())
    ]
    .align_y(Center);

    let invite = column![
        bold("Invite people").size(13),
        row![
            text_input("name@company.com", &app.invite)
                .on_input(Message::InviteEmail)
                .on_submit(Message::Invite)
                .padding([8, 12])
                .style(field),
            pick_list(ROLES, Some(app.invite_role), Message::InviteRole).padding([8, 12]),
            button(bold("Add invite").size(13))
                .padding([10, 16])
                .style(primary)
                .on_press_maybe((app.manages() && app.invite.contains('@')).then_some(Message::Invite)),
        ]
        .spacing(8),
    ]
    .spacing(8);

    let search = text_input("Search by email", &app.member_search)
        .on_input(Message::MemberSearch)
        .size(13)
        .padding([8, 12])
        .width(240)
        .style(field);
    let mut list = column![row![bold("Invited addresses").size(13), space::horizontal(), search].align_y(Center)].spacing(4);
    let mut legend = row![].spacing(16);
    for name in ["Owner", "Admin", "Member"] {
        legend = legend.push(row![dot(role_color(name)), text(name).size(12).color(muted())].spacing(6).align_y(Center));
    }
    list = list.push(legend);

    let note = if !app.manages() {
        "Only owners and admins can manage invites."
    } else if app.invite_note.is_empty() {
        "In a company workspace, they get an email with how to join."
    } else {
        &app.invite_note
    };
    list = list.push(text(note).size(13).color(muted()));

    let q = app.member_search.to_lowercase();
    let filtered: Vec<(usize, &_)> = app
        .pending
        .iter()
        .enumerate()
        .filter(|(_, inv)| inv.email.to_lowercase().contains(&q))
        .collect();

    if filtered.is_empty() {
        list = list.push(text("No invited addresses yet.").size(13).color(muted()));
    } else {
        for (i, inv) in filtered {
            let kind = format!("{}{}", if inv.external { "External " } else { "" }, inv.role);
            let color = role_color(&inv.role);
            list = list.push(
                row![
                    orb(&inv.email, 34),
                    column![bold(inv.email.as_str()).size(13), text(kind).size(13).color(muted())].width(Fill),
                    standing(&inv.status),
                    container(text(inv.role.as_str()).size(12).color(color))
                        .padding([4, 10])
                        .style(move |_| container::Style {
                            background: Some(Color { a: 0.14, ..color }.into()),
                            border: tinted(color),
                            ..Default::default()
                        }),
                    button(bold("Revoke").size(13)).style(soft(false)).on_press(Message::Revoke(i))
                ]
                .spacing(12)
                .align_y(Center)
                .height(52),
            );
        }
    }

    let body = column![head, divider(), invite, divider(), list, divider(), text(app.workspace.as_str()).size(13).color(muted())].spacing(16);
    framed(scrollable(container(body.max_width(860)).center_x(Fill).padding(24)).width(Fill).height(Fill))
}