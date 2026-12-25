use crate::domain::{CHANNELS, EVENTS};
use crate::theme::colors::{TEAL, bg, muted, side, surface};
use crate::ui::widgets::*;
use crate::{App, Message};
use iced::widget::{button, column, container, pick_list, row, scrollable, space, text, toggler};
use iced::{Center, Element, Fill};

const ABOUT: [&str; 5] = [
    "Someone names you in a thread or internal note",
    "A company answers a thread you are on",
    "A message addressed only to you",
    "A teammate hands you a thread",
    "A reply you owe is due within a day",
];
const DIGESTS: [&str; 3] = ["Off", "Daily", "Weekly"];

pub fn view(app: &App) -> Element<'_, Message> {
    let mut header = row![bold("Activity").size(13).width(Fill)];
    for name in CHANNELS {
        header = header.push(container(text(name).size(12).color(muted())).center_x(72));
    }
    let mut table = column![header].spacing(16);
    for (e, (event, about)) in EVENTS.into_iter().zip(ABOUT).enumerate() {
        let mut line = row![column![bold(event).size(13), text(about).size(12).color(muted())].spacing(2).width(Fill)].align_y(Center);
        for c in 0..CHANNELS.len() {
            let switch = toggler(app.notify[e][c]).size(20).on_toggle(move |v| Message::Notify(e, c, v));
            line = line.push(container(switch).center_x(72));
        }
        table = table.push(divider()).push(line);
    }

    let setting = |title, about, control: Element<'static, Message>| {
        row![column![bold(title).size(13), text(about).size(12).color(muted())].spacing(2), space::horizontal(), control].align_y(Center)
    };
    let delivery = column![
        setting("Quiet hours", "Pause push and Slack from 6 PM to 8 AM", toggler(app.quiet).size(20).on_toggle(Message::Quiet).into()),
        divider(),
        setting("Email digest", "A summary of open threads", pick_list(DIGESTS, Some(app.digest), Message::Digest).text_size(13).width(120).into()),
    ]
    .spacing(16);

    let on: Vec<&str> = (0..CHANNELS.len()).filter(|&c| app.notify[0][c]).map(|c| CHANNELS[c]).collect();
    let via = if on.is_empty() { "Mentions are switched off".to_string() } else { format!("Mentions arrive by {}", on.join(", ")) };
    let preview = column![
        bold("Preview"),
        row![orb("Jasmine Brooks", 32), column![bold("Jasmine Brooks mentioned you").size(13), text("Fieldnote · Verified").size(12).color(TEAL), text("Can you check the export timeout before 3 PM?").size(13).color(muted())].spacing(4)].spacing(12),
        text(via).size(12).color(muted()),
    ]
    .spacing(12);

    let panel = |content: Element<'static, Message>| container(content).padding(24).width(Fill).style(boxed(surface(), 16.0));
    let head = row![
        column![bold("Notifications").size(20), text("Choose what reaches you, and where. Changes last for this session.").size(13).color(muted())].spacing(4),
        space::horizontal(),
        button(text("Reset to defaults").size(13)).padding([8, 14]).style(soft(false)).on_press(Message::ResetNotify),
    ]
    .align_y(Center);
    let body = column![head, container(table).padding(24).style(boxed(surface(), 16.0)), panel(delivery.into()), container(preview).padding(24).width(Fill).style(boxed(surface(), 16.0))]
        .spacing(16)
        .max_width(820);
    let page = scrollable(container(body).center_x(Fill).padding(24)).width(Fill).height(Fill);
    container(container(page).style(boxed(bg(), 14.0))).padding(8).style(fill(side())).into()
}
