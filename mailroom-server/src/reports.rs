//! Quarterly report schedules. A company owner picks a premade template, allowed
//! metrics and one recipient. Apps send names only; queries stay in the server.
use super::{billing::owner, broken, now, workspace, Fail, Reply, Shared};
use crate::{db::Connection, params};
use axum::{extract::State, http::{HeaderMap, StatusCode}, Json};
use serde::{Deserialize, Serialize};

pub const TEMPLATES: [&str; 3] = ["kpi_counter", "bar_race", "monthly_spotlight"];
/// Only figures with their own timestamps, so a late freeze still counts the right quarter.
pub const METRICS: [&str; 4] = ["messages_sent", "agreements_started", "agreements_completed", "members_joined"];

#[derive(Deserialize, Serialize, Clone)]
pub struct Choice { pub template: String, pub metrics: Vec<String>, pub recipient: String }

#[derive(Serialize)]
pub struct Current { pub period: String, pub closes_at: i64, pub choice: Option<Choice>, pub templates: [&'static str; 3], pub metrics: [&'static str; 4] }

pub fn check(c: &Choice) -> Result<Choice, Fail> {
    let bad = |m| (StatusCode::BAD_REQUEST, m);
    if !TEMPLATES.contains(&c.template.as_str()) {
        return Err(bad("Unknown template"));
    }
    if c.metrics.is_empty() || c.metrics.iter().any(|m| !METRICS.contains(&m.as_str())) {
        return Err(bad("Choose from the listed metrics"));
    }
    let recipient = c.recipient.trim().to_lowercase();
    let valid = recipient.len() <= 254 && !recipient.contains(|ch: char| ch.is_whitespace() || ",;<>\"".contains(ch))
        && matches!(recipient.split_once('@'), Some((a, d)) if !a.is_empty() && d.contains('.') && !d.contains('@'));
    if !valid {
        return Err(bad("Enter one email address"));
    }
    // Stored in allowlist order, without repeats.
    let metrics = METRICS.iter().filter(|m| c.metrics.iter().any(|x| x == *m)).map(|m| m.to_string()).collect();
    Ok(Choice { template: c.template.clone(), metrics, recipient })
}

/// The Nairobi calendar quarter holding `at`, and the second it closes.
pub fn quarter(db: &Connection, at: i64) -> Result<(String, i64), postgres::Error> {
    let local = "timezone('Africa/Nairobi', to_timestamp($1::bigint))";
    let sql = format!("SELECT to_char({local}, 'YYYY-\"Q\"Q'), \
        extract(epoch FROM timezone('Africa/Nairobi', date_trunc('quarter', {local}) + interval '3 months'))::bigint");
    Ok(db.find(&sql, params![at], |r| Ok((r.get(0)?, r.get(1)?)))?.expect("one row"))
}

pub fn save(db: &Connection, company: &str, who: &str, c: &Choice, at: i64) -> Result<(), postgres::Error> {
    let (period, closes) = quarter(db, at)?;
    db.execute("INSERT INTO report_schedules(company, period, closes_at, template, metrics, recipient, updated_by, updated) \
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (company, period) DO UPDATE SET template=excluded.template, \
        metrics=excluded.metrics, recipient=excluded.recipient, updated_by=excluded.updated_by, updated=excluded.updated",
        params![company, period, closes, c.template, c.metrics.join(","), c.recipient, who, at])?;
    db.execute("INSERT INTO audit(company, actor, action, subject) VALUES ($1,$2,'report_scheduled',$3)", params![company, who, c.recipient])?;
    Ok(())
}

pub fn load(db: &Connection, company: &str, at: i64) -> Result<Current, postgres::Error> {
    let (period, closes_at) = quarter(db, at)?;
    let choice = db.find("SELECT template, metrics, recipient FROM report_schedules WHERE company=$1 AND period=$2", params![company, period], |r| {
        let metrics: String = r.get(1)?;
        Ok(Choice { template: r.get(0)?, metrics: metrics.split(',').map(String::from).collect(), recipient: r.get(2)? })
    })?;
    Ok(Current { period, closes_at, choice, templates: TEMPLATES, metrics: METRICS })
}

pub async fn get_current(State(app): Shared, h: HeaderMap) -> Reply<Json<Current>> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    owner(&db, w, &h)?;
    Ok(Json(load(&db, &w.slug, now()).map_err(broken)?))
}

pub async fn put_current(State(app): Shared, h: HeaderMap, Json(choice): Json<Choice>) -> Reply<StatusCode> {
    let w = workspace(&app.config, &h)?;
    let db = app.db.lock().unwrap();
    let who = owner(&db, w, &h)?;
    save(&db, &w.slug, &who, &check(&choice)?, now()).map_err(broken)?;
    Ok(StatusCode::NO_CONTENT)
}
