//! The presence card and the project folder tree shown inside a group chat.
use crate::api::{Group, Item, Seen};
use crate::chat::Msg;
use crate::theme::colors::{ink, muted, surface, GREEN, TEAL};
use crate::ui::widgets::*;
use crate::Message;
use iced::widget::{button, column, container, row, scrollable, space, stack, text, text_input};
use iced::{Center, Color, Element, Fill};
use std::collections::HashSet;

pub const STATUSES: [&str; 3] = ["online", "busy", "away"];

/// What the card and tree need to remember for the open group.
#[derive(Default)]
pub struct Team {
    pub seen: Vec<Seen>,
    pub items: Vec<Item>,
    pub open: HashSet<i64>,
    pub newest_first: bool,
    /// The folder new things go into; 0 is the top level.
    pub into: i64,
    pub name: String,
    pub link: String,
    pub folders_tab: bool,
    pub left: bool,
    pub paused: bool,
    pub status: usize,
}

/// Visible rows with their depth. Siblings are sorted inside their parent, so the tree never breaks.
fn flatten<'a>(items: &'a [Item], open: &HashSet<i64>, newest_first: bool) -> Vec<(usize, &'a Item)> {
    fn walk<'a>(items: &'a [Item], parent: i64, depth: usize, open: &HashSet<i64>, newest: bool, out: &mut Vec<(usize, &'a Item)>) {
        let mut kids: Vec<&Item> = items.iter().filter(|i| i.parent == parent).collect();
        if newest {
            kids.sort_by(|a, b| (&b.time, b.id).cmp(&(&a.time, a.id)));
        } else {
            // Folders first, then by name.
            kids.sort_by_key(|i| (!i.link.is_empty(), i.name.to_lowercase()));
        }
        for item in kids {
            out.push((depth, item));
            if item.link.is_empty() && open.contains(&item.id) && depth < 8 {
                walk(items, item.id, depth + 1, open, newest, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(items, 0, 0, open, newest_first, &mut out);
    out
}

fn kind(state: &str) -> Mark {
    match state {
        "online" | "typing" => Mark::Solid,
        "busy" => Mark::Barred,
        "away" => Mark::Ticked,
        _ => Mark::Hollow,
    }
}

fn dot<'a>(state: &str) -> Element<'a, Message> {
    if state != "typing" {
        return mark(kind(state), 12.0);
    }
    container(text("•••").size(9).color(Color::BLACK)).center_x(20).center_y(11).style(boxed(GREEN, 999.0)).into()
}

/// Overlapping pictures, people who are here first, then "+N".
fn faces<'a>(seen: &'a [Seen]) -> Element<'a, Message> {
    let mut people: Vec<&Seen> = seen.iter().collect();
    people.sort_by_key(|s| s.state == "offline");
    let shown = people.len().min(4);
    let extra = people.len() - shown;
    let width = 36 + 27 * shown.saturating_sub(1) as u32 + if extra > 0 { 27 } else { 0 };
    let mut layers = stack![space().width(width).height(38)];
    for (n, person) in people.iter().take(shown).enumerate() {
        let face = stack![orb(&person.mailbox, 36), container(dot(&person.state)).align_right(36).align_bottom(38)];
        layers = layers.push(container(face).padding(iced::padding::left(27 * n as u32)));
    }
    if extra > 0 {
        let more = container(text(format!("+{extra}")).size(12).color(muted())).center_x(36).center_y(36).style(boxed(surface(), 999.0));
        layers = layers.push(container(more).padding(iced::padding::left(27 * shown as u32)));
    }
    layers.into()
}

pub fn card<'a>(title: &'a str, group: &'a Group, me: &str, team: &'a Team, roster: bool) -> Element<'a, Message> {
    let here = team.seen.iter().filter(|s| s.state != "offline" && s.mailbox != me).count();
    let typing: Vec<&str> = team.seen.iter().filter(|s| s.state == "typing" && s.mailbox != me).map(|s| s.mailbox.split('@').next().unwrap_or("")).collect();
    let line = if team.paused {
        "Live updates paused".to_string()
    } else if !typing.is_empty() {
        format!("{} typing...", typing.join(", "))
    } else {
        let others = group.members.len().saturating_sub(1);
        let mut line = format!("You and {others} {} · {here} here now", if others == 1 { "other" } else { "others" });
        for state in ["busy", "away"] {
            let n = team.seen.iter().filter(|s| s.state == state && s.mailbox != me).count();
            if n > 0 {
                line.push_str(&format!(" · {n} {state}"));
            }
        }
        line
    };
    let top = container(
        row![column![bold(title).size(15), text(line).size(13).color(muted())].spacing(8).width(Fill), button(row![faces(&team.seen), bold(if roster { "Hide members" } else { "Members" }).size(13)].spacing(8).align_y(Center))
            .padding([4, 10])
            .style(soft(roster))
            .on_press(Message::Chat(Msg::Roster))]
            .spacing(12)
            .align_y(Center),
    )
    .padding([14, 22])
    .style(boxed(surface(), 22.0));
    let action = |mark, label: String, message: Msg, on: bool| {
        button(row![icon(mark, if on { TEAL } else { ink() }), bold(label).size(13)].spacing(8).align_y(Center))
            .padding([7, 16])
            .style(soft(on))
            .on_press(Message::Chat(message))
    };
    let actions = row![
        action(PLUS, "Go online".into(), Msg::Join, !team.left),
        action(USER, "Go offline".into(), Msg::Leave, team.left),
        button(row![mark(kind(STATUSES[team.status]), 12.0), bold(format!("Status: {}", STATUSES[team.status])).size(13)].spacing(8).align_y(Center))
            .padding([7, 16])
            .style(soft(false))
            .on_press(Message::Chat(Msg::NextStatus)),
        action(CLOCK, if team.paused { "Resume".into() } else { "Pause".into() }, Msg::Pause, team.paused),
    ]
    .spacing(8);
    column![top, actions].spacing(8).into()
}

pub fn folders<'a>(team: &'a Team, me: &'a str, admin: bool, can_add: bool) -> Element<'a, Message> {
    let sort = |label, newest| button(text(label).size(12)).padding([4, 10]).style(soft(team.newest_first == newest)).on_press(Message::Chat(Msg::Sort(newest)));
    let header = row![
        bold("Name").size(12).width(Fill),
        sort("By name", false),
        sort("Newest", true),
        text("Added by").size(12).color(muted()).width(120),
        space().width(34),
    ]
    .spacing(8)
    .align_y(Center);
    let mut list = column![].spacing(2);
    for (depth, item) in flatten(&team.items, &team.open, team.newest_first) {
        let folder = item.link.is_empty();
        let mark = if folder { icon(if team.open.contains(&item.id) { DOWN } else { PANEL }, muted()) } else { icon(SEND, TEAL) };
        let name = button(row![mark, text(&item.name).size(14)].spacing(8).align_y(Center))
            .width(Fill)
            .padding([7, 8])
            .style(crate::ui::widgets::item(folder && team.into == item.id))
            .on_press(Message::Chat(if folder { Msg::Toggle(item.id) } else { Msg::OpenLink(item.link.clone()) }));
        let remove: Element<'a, Message> = if admin || item.by == me {
            button(text("×").size(16)).padding([4, 10]).style(soft(false)).on_press(Message::Chat(Msg::Remove(item.id))).into()
        } else {
            space().width(34).into()
        };
        list = list.push(
            row![space().width(depth as u32 * 20), name, text(item.by.split('@').next().unwrap_or("")).size(12).color(muted()).width(120), remove]
                .spacing(4)
                .align_y(Center),
        );
    }
    if team.items.is_empty() {
        list = list.push(text("No folders yet").size(13).color(muted()));
    }
    let mut body = column![header, divider(), scrollable(list).height(Fill)].spacing(8);
    if can_add {
        let place = team.items.iter().find(|i| i.id == team.into).map_or("the top level", |i| i.name.as_str());
        let top = button(text("Top level").size(12)).padding([4, 10]).style(soft(team.into == 0)).on_press(Message::Chat(Msg::TopLevel));
        body = body.push(row![text(format!("Adding to {place}")).size(12).color(muted()), space::horizontal(), top].align_y(Center));
        body = body.push(
            row![
                text_input("Folder or file name", &team.name).on_input(|v| Message::Chat(Msg::ItemName(v))).padding(8).style(field),
                text_input("https:// link (empty makes a folder)", &team.link).on_input(|v| Message::Chat(Msg::ItemLink(v))).padding(8).style(field),
                button(text("Add").size(13)).padding([8, 16]).style(primary).on_press(Message::Chat(Msg::AddItem)),
            ]
            .spacing(8),
        );
    }
    body.padding(16).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_shows_only_open_folders_and_keeps_children_together() {
        let item = |id, parent, name: &str, link: &str| Item { id, parent, name: name.into(), link: link.into(), by: String::new(), time: format!("{id}") };
        let items = [item(1, 0, "b", ""), item(2, 0, "a", "https://x"), item(3, 1, "c", ""), item(4, 3, "d", "https://x")];
        let ids = |open: &[i64], newest| flatten(&items, &open.iter().copied().collect(), newest).iter().map(|(d, i)| (*d, i.id)).collect::<Vec<_>>();
        assert_eq!(ids(&[], false), [(0, 1), (0, 2)]);
        assert_eq!(ids(&[1, 3], false), [(0, 1), (1, 3), (2, 4), (0, 2)]);
        assert_eq!(ids(&[1], true), [(0, 2), (0, 1), (1, 3)]);
    }
}
