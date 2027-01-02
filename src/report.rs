//! Quarterly report setup: a template, the figures to include and who receives it.
use crate::{api, ui::widgets::soft, App, Message};
use iced::widget::{button, column, container, opaque, row, text, text_input};
use iced::{Element, Length, Task};

#[derive(Debug, Clone, Default)]
pub struct State { pub open: bool, pub period: String, template: String, metrics: Vec<String>, recipient: String, note: String }

#[derive(Debug, Clone)]
pub enum Msg {
    /// The key, whether to ask for a missing choice, and the reply.
    Loaded(String, bool, Result<api::Report, String>),
    Open,
    Close,
    Template(&'static str),
    Metric(&'static str),
    Recipient(String),
    Save,
    Saved(Result<(), String>),
}

const TEMPLATES: [(&str, &str); 3] = [("kpi_counter", "KPI counter"), ("bar_race", "Bar race"), ("monthly_spotlight", "Monthly spotlight")];
const METRICS: [(&str, &str); 4] = [("messages_sent", "Messages sent"), ("agreements_started", "Agreements started"),
    ("agreements_completed", "Agreements completed"), ("members_joined", "Members joined")];

/// `prompt` opens the setup when this quarter has no choice yet.
pub fn load(server: String, token: String, prompt: bool) -> Task<Message> {
    let key = token.clone();
    Task::perform(api::report(server, token), move |r| Message::Report(Msg::Loaded(key.clone(), prompt, r)))
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    let s = &mut app.report;
    match msg {
        // A reply for an account that is no longer on screen is dropped.
        Msg::Loaded(key, prompt, Ok(r)) if app.token.as_ref() == Some(&key) => {
            app.switching = None;
            s.open |= prompt && r.template.is_empty();
            s.period = r.period;
            s.template = if r.template.is_empty() { TEMPLATES[0].0.into() } else { r.template };
            s.metrics = r.metrics;
            s.recipient = r.recipient;
        }
        Msg::Loaded(key, _, Err(e)) => {
            if app.token.as_ref() == Some(&key) {
                app.switching = None;
            }
            eprintln!("quarterly report: {e}");
        }
        Msg::Loaded(..) => {}
        Msg::Open => {
            app.menu = false;
            s.open = true;
            s.note.clear();
        }
        Msg::Close => s.open = false,
        Msg::Template(t) => s.template = t.into(),
        Msg::Metric(m) => match s.metrics.iter().position(|x| x == m) {
            Some(i) => { s.metrics.remove(i); }
            None => s.metrics.push(m.into()),
        },
        Msg::Recipient(v) => s.recipient = v,
        Msg::Save => {
            if let Some(token) = app.token.clone() {
                s.note = "Saving...".into();
                return Task::perform(api::save_report(app.server.clone(), token, s.template.clone(), s.metrics.clone(), s.recipient.clone()),
                    |r| Message::Report(Msg::Saved(r)));
            }
        }
        Msg::Saved(Ok(())) => s.open = false,
        Msg::Saved(Err(e)) => s.note = e,
    }
    Task::none()
}

pub fn modal(app: &App) -> Element<'_, Message> {
    let s = &app.report;
    let pick = |label: &'static str, on: bool, msg: Msg| button(text(label).size(13)).padding([8, 16]).style(soft(on)).on_press(Message::Report(msg));
    let templates = TEMPLATES.iter().fold(row![].spacing(8), |r, (id, name)| r.push(pick(name, s.template == *id, Msg::Template(id))));
    let metrics = METRICS.iter().fold(column![].spacing(8), |c, (id, name)| c.push(pick(name, s.metrics.iter().any(|m| m == id), Msg::Metric(id))));
    let card = column![
        text(format!("Quarterly report, {}", s.period)).size(20),
        text("Template").size(13), templates,
        text("Figures to include").size(13), metrics,
        text("Send to").size(13),
        text_input("name@company.co.ke", &s.recipient).on_input(|v| Message::Report(Msg::Recipient(v))).padding(8),
        text(&s.note).size(13),
        row![pick("Not now", false, Msg::Close), pick("Save", true, Msg::Save)].spacing(8),
    ]
    .spacing(12);
    let card = container(card).padding(24).width(480).style(container::rounded_box);
    opaque(container(card).center(Length::Fill).style(|_| container::background(iced::Color::from_rgba(0.0, 0.0, 0.0, 0.6))))
}
