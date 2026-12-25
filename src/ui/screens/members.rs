use crate::theme::colors::{TEAL, bg, line, muted};
use crate::ui::widgets::*;
use crate::{App, Message};
use iced::widget::{button, column, container, pick_list, row, scrollable, space, text, text_input};
use iced::{Center, Color, Element, Fill, FillPortion};

const PEOPLE: [(&str, &str, &str); 5] = [
    ("Emma Collins", "emma@mailroom.example", "Active now"),
    ("Ava Mitchell", "ava@mailroom.example", "Active now"),
    ("Marcus Johnson", "marcus@mailroom.example", "2 hours ago"),
    ("Jasmine Brooks", "jasmine@mailroom.example", "Yesterday"),
    ("Sofia Ramirez", "sofia@mailroom.example", "Sep 14"),
];
const ROLES: [&str; 2] = ["Admin", "Member"];

/// One colour per role, chosen to read on both themes.
fn role_color(role: &str) -> Color {
    match role {
        "Owner" => iced::color!(0xD97706),
        "Admin" => iced::color!(0x8B5CF6),
        _ => TEAL,
    }
}

fn dot<'a>(color: Color) -> Element<'a, Message> {
    container("").width(13).height(13)
        .style(move |_| container::Style { background: Some(color.into()), border: iced::Border { color: bg(), width: 2.0, radius: 7.0.into() }, ..Default::default() })
        .into()
}

fn tinted(color: Color) -> iced::Border {
    round(999.0, Color { a: 0.5, ..color })
}

pub fn view(app: &App) -> Element<'_, Message> {
    let used = (PEOPLE.len() - app.removed.len() + app.pending.len()).min(10) as u16;
    let mut bar = row![container("").height(4).width(FillPortion(used.max(1))).style(fill(TEAL))];
    if used < 10 {
        bar = bar.push(container("").height(4).width(FillPortion(10 - used)).style(fill(line())));
    }
    let head = row![bold(format!("{} members", app.workspace)).size(16), space::horizontal(), column![text(format!("{used} of 10 seats")).size(13), bar].spacing(8).width(180)].align_y(Center);

    let invite = column![
        bold("Invite people").size(13),
        row![
            text_input("name@company.com", &app.invite).on_input(Message::InviteEmail).on_submit(Message::Invite).padding([8, 12]).style(field),
            pick_list(ROLES, Some(app.invite_role), Message::InviteRole).padding([8, 12]),
            button(bold("Add invite").size(13)).padding([10, 16]).style(primary).on_press_maybe((app.manages() && app.invite.contains('@') && used < 10).then_some(Message::Invite)),
        ]
        .spacing(8),
    ]
    .spacing(8);

    let search = text_input("Search by name or email", &app.member_search).on_input(Message::MemberSearch).size(13).padding([8, 12]).width(240).style(field);
    let mut list = column![row![bold("Members").size(13), space::horizontal(), search].align_y(Center)].spacing(4);
    let mut legend = row![].spacing(16);
    for name in ["Owner", "Admin", "Member"] {
        legend = legend.push(row![dot(role_color(name)), text(name).size(12).color(muted())].spacing(6).align_y(Center));
    }
    list = list.push(legend);
    let q = app.member_search.to_lowercase();
    for (i, (name, email, seen)) in PEOPLE.into_iter().enumerate() {
        if app.removed.contains(&i) || !format!("{name} {email}").to_lowercase().contains(&q) {
            continue;
        }
        let color = role_color(app.roles[i]);
        let role: Element<'_, Message> = if i == 0 {
            container(text("Owner").size(13).color(color)).padding([6, 12]).width(110)
                .style(move |_| container::Style { background: Some(Color { a: 0.14, ..color }.into()), border: tinted(color), ..Default::default() }).into()
        } else {
            pick_list(ROLES, Some(app.roles[i]), move |r| Message::Role(i, r)).text_size(13).padding([6, 12]).width(110)
                .style(move |_, _| pick_list::Style { text_color: color, placeholder_color: color, handle_color: color, background: Color { a: 0.14, ..color }.into(), border: tinted(color) })
                .into()
        };
        let avatar = iced::widget::stack![orb(name, 34), container(dot(color)).width(34).height(34).align_right(34).align_bottom(34)];
        let remove = button(icon(USER, muted())).style(soft(false)).on_press_maybe((i > 0).then_some(Message::Remove(i)));
        list = list.push(row![avatar, column![bold(name).size(13), text(email).size(13).color(muted())].width(Fill),
            text(seen).size(13).color(muted()).width(140), role, remove].spacing(12).align_y(Center).height(52));
    }
    list = list.push(bold(format!("Invited addresses  {}", app.pending.len())).size(13));
    let note = if !app.manages() { "Only owners and admins can manage invites." }
        else if app.invite_note.is_empty() { "No email is sent. Tell the person the server address." }
        else { &app.invite_note };
    list = list.push(text(note).size(13).color(muted()));
    for (i, inv) in app.pending.iter().enumerate() {
        let kind = format!("{}{}", if inv.external { "External " } else { "" }, inv.role);
        list = list.push(row![orb(&inv.email, 34), column![bold(inv.email.as_str()).size(13), text(kind).size(13).color(muted())].width(Fill),
            button(bold("Revoke").size(13)).style(soft(false)).on_press(Message::Revoke(i))].spacing(12).align_y(Center).height(52));
    }
    let body = column![head, divider(), invite, divider(), list, divider(), text("Demo workspace").size(13).color(muted())].spacing(16);
    scrollable(container(container(body).padding(24).max_width(860).style(boxed(bg(), 20.0))).center_x(Fill).padding(24)).width(Fill).height(Fill).into()
}
