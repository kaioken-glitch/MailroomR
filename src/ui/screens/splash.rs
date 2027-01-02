//! Shown while saved sign-ins are being checked, so the sign-in page never flashes up first.
use crate::theme::colors::{TEAL, line, muted};
use crate::ui::widgets::{fill, logo, soft};
use crate::{App, Message};
use iced::widget::{button, column, container, row, space, text};
use iced::{Center, Element, Fill};

const TRACK: f32 = 160.0;
const BAR: f32 = 48.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let t = app.lock.since.elapsed().as_secs_f32();
    // The logo rises into place, then floats gently.
    let arrive = 1.0 - (1.0 - (t / 0.45).min(1.0)).powi(3);
    let lift = 12.0 * (1.0 - arrive) + 4.0 * (t * 3.0).sin() * arrive;
    let mark = container(logo(220)).height(90).padding(iced::padding::top(12.0 + lift));
    // A short bar sweeps from side to side.
    let x = (TRACK - BAR) * (0.5 - 0.5 * (t * 2.6).cos());
    let bar = container("").width(BAR).height(3).style(fill(TEAL));
    let track = container(row![space().width(x), bar]).width(TRACK).height(3).style(fill(line()));
    // A sleeping free server can take a while; say so rather than look stuck.
    let note = if t > 4.0 { "Waking up the server..." } else { "" };
    let mut all = column![mark, track, text(note).size(13).color(muted())].spacing(16).align_x(Center);
    if t > 10.0 {
        all = all.push(button(text("Sign in instead").size(13)).style(soft(false)).on_press(Message::SkipStart));
    }
    container(all).center(Fill).into()
}
