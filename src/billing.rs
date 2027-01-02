//! The company's prepaid plan. The server fixes the price; Paystack takes the payment in the browser.
use crate::{api, theme::colors::muted, ui::widgets::soft, App, Message};
use iced::widget::{button, column, row, text};
use iced::{Element, Task};

#[derive(Debug, Clone, Default)]
pub struct State { plan: Option<api::Plan>, note: String, busy: bool }

#[derive(Debug, Clone)]
pub enum Msg {
    Refresh,
    Loaded(String, Result<api::Plan, String>),
    Buy(i64),
    Checkout(String, Result<String, String>),
}

fn owner(app: &App) -> bool {
    !app.personal && app.my_role == "Owner"
}

pub fn load(app: &App) -> Task<Message> {
    match &app.token {
        Some(token) if owner(app) => {
            let key = token.clone();
            Task::perform(api::plan(app.server.clone(), token.clone()), move |r| Message::Billing(Msg::Loaded(key.clone(), r)))
        }
        _ => Task::none(),
    }
}

pub fn update(app: &mut App, msg: Msg) -> Task<Message> {
    match msg {
        Msg::Refresh => {
            app.billing.note.clear();
            return load(app);
        }
        // Replies for an account that is no longer on screen are dropped.
        Msg::Loaded(key, result) if app.token.as_ref() == Some(&key) => match result {
            Ok(plan) => app.billing.plan = Some(plan),
            Err(e) => app.billing.note = e,
        },
        Msg::Buy(months) => {
            if let Some(token) = app.token.clone() {
                app.billing.busy = true;
                app.billing.note = "Opening Paystack...".into();
                let key = token.clone();
                return Task::perform(api::checkout(app.server.clone(), token, months), move |r| Message::Billing(Msg::Checkout(key.clone(), r)));
            }
        }
        Msg::Checkout(key, result) if app.token.as_ref() == Some(&key) => {
            app.billing.busy = false;
            app.billing.note = match result.and_then(|url| api::open_browser(&url)) {
                Ok(()) => "Pay in your browser, then press Refresh.".into(),
                Err(e) => e,
            };
        }
        Msg::Loaded(..) | Msg::Checkout(..) => {}
    }
    Task::none()
}

/// The control beside "Plan" in Settings.
pub fn view(app: &App) -> Element<'_, Message> {
    if !owner(app) {
        let why = if app.personal { "Personal inbox is free" } else { "Only the owner manages billing" };
        return text(why).size(13).color(muted()).into();
    }
    let s = &app.billing;
    let act = |label: String, msg: Msg, on: bool| button(text(label).size(13)).padding([8, 16]).style(soft(false)).on_press_maybe(on.then_some(Message::Billing(msg)));
    let mut all = column![].spacing(8);
    if let Some(p) = &s.plan {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let days = (p.paid_until - now + 86_399).max(0) / 86_400;
        let status = if days > 0 { format!("Paid, {days} days left") } else { "Not paid".to_string() };
        all = all.push(text(status).size(13));
        all = all.push(text(format!("KES {} x {} members per month", p.price_kes, p.members)).size(13).color(muted()));
        let month = p.price_kes * p.members.max(1);
        all = all.push(row![
            act(format!("1 month: KES {month}"), Msg::Buy(1), !s.busy),
            act(format!("12 months: KES {}", month * 12), Msg::Buy(12), !s.busy),
        ].spacing(8));
    }
    all = all.push(row![act("Refresh".into(), Msg::Refresh, true), text(&s.note).size(13).color(muted())].spacing(8).align_y(iced::Center));
    all.into()
}
