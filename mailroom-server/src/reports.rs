//! Quarterly report schedules. A company owner picks a premade template, allowed
//! metrics and one recipient. Apps send names only; queries stay in the server.
use super::{billing::owner, broken, hash, now, random_token, workspace, App, Fail, Reply, Shared};
use crate::{db::Connection, params};
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode}, response::{Html, IntoResponse, Response}, Json};
use serde_json::json;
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

const PAGE: &str = include_str!("report.html");
const LINK_DAYS: i64 = 90;

/// Saves the figures of every closed quarter once. Later changes to the data don't touch them.
pub fn freeze(db: &Connection, at: i64) -> Result<(), postgres::Error> {
    let due = db.query("SELECT s.company, s.period, s.closes_at, s.metrics, c.name FROM report_schedules s JOIN companies c ON c.slug=s.company \
        WHERE s.closes_at <= $1 AND NOT EXISTS (SELECT 1 FROM report_snapshots x WHERE x.company=s.company AND x.period=s.period)", params![at],
        |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<i64>(2)?, r.get::<String>(3)?, r.get::<String>(4)?)))?;
    for (company, period, closes, metrics, name) in due {
        // The start of each of the quarter's months, then its close.
        let mut edge = [closes; 4];
        for (i, e) in edge.iter_mut().enumerate().take(3) {
            *e = db.one("SELECT extract(epoch FROM timezone('Africa/Nairobi', timezone('Africa/Nairobi', to_timestamp($1::bigint)) \
                - make_interval(months => $2::bigint::int)))::bigint", params![closes, 3 - i as i64])?;
        }
        let mut rows = Vec::new();
        for m in metrics.split(',') {
            let (label, sql) = match m {
                "messages_sent" => ("Messages sent", "SELECT count(*) FROM sent WHERE workspace=$1 AND at>=$2 AND at<$3"),
                "agreements_started" => ("Agreements started", "SELECT count(*) FROM agreements WHERE workspace=$1 AND created>=$2 AND created<$3"),
                "agreements_completed" => ("Agreements completed", "SELECT count(*) FROM agreements WHERE workspace=$1 AND status='completed' AND completed>=$2 AND completed<$3"),
                "members_joined" => ("Members joined", "SELECT count(*) FROM memberships WHERE company=$1 AND accepted_at>=to_timestamp($2::bigint) AND accepted_at<to_timestamp($3::bigint)"),
                _ => continue,
            };
            let mut values = Vec::new();
            for month in edge.windows(2) {
                values.push(db.one(sql, params![company, month[0], month[1]])?);
            }
            rows.push(json!({ "label": label, "values": values }));
        }
        let first: usize = period.split_once('Q').and_then(|(_, q)| q.parse::<usize>().ok()).map_or(0, |q| (q - 1) * 3);
        let months = &["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"][first..first + 3];
        let data = json!({ "company": name, "period": period, "months": months, "metrics": rows }).to_string();
        db.execute("INSERT INTO report_snapshots(company, period, template, recipient, data) \
            SELECT company, period, template, recipient, $3 FROM report_schedules WHERE company=$1 AND period=$2 ON CONFLICT DO NOTHING",
            params![company, period, data])?;
    }
    Ok(())
}

/// Freezes what is due, then emails each unsent report. A failed send is tried again next time.
pub fn run(app: &App) {
    let waiting = {
        let db = app.db.lock().unwrap();
        freeze(&db, now()).and_then(|()| db.query("SELECT company, period, recipient FROM report_snapshots WHERE sent_at=0", params![],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<String>(2)?))))
    };
    let waiting = match waiting {
        Ok(list) => list,
        Err(e) => return eprintln!("quarterly reports: {e:?}"),
    };
    let Some(base) = app.config.workspaces.iter().find(|w| !w.hosts.is_empty()).map(|w| app.config.address(w)) else { return };
    for (company, period, recipient) in waiting {
        // Only the hash is stored, so every attempt gets a new link.
        let token = random_token();
        let stored = app.db.lock().unwrap().execute("UPDATE report_snapshots SET token_hash=$3, expires=$4 WHERE company=$1 AND period=$2",
            params![company, period, hash(&token), now() + LINK_DAYS * 86_400]);
        if stored.is_err() {
            continue;
        }
        let body = format!("Your {period} report is ready:\n\n{base}/r/{token}\n\nAnyone with this link can view it. It expires in {LINK_DAYS} days.");
        match app.mailer.send(None, &recipient, &format!("Mailroom {period} report"), &body) {
            Ok(_) => {
                let _ = app.db.lock().unwrap().execute("UPDATE report_snapshots SET sent_at=$3 WHERE company=$1 AND period=$2", params![company, period, now()]);
            }
            Err(e) => eprintln!("[{company}] report not sent: {e}"),
        }
    }
}

/// The frozen figures inside the chosen template. `<` is escaped so data can't close the script tag.
pub fn render(template: &str, data: &str) -> String {
    PAGE.replace("__TEMPLATE__", template).replace("__DATA__", &data.replace('<', "\\u003c"))
}

pub async fn view(State(app): Shared, Path(token): Path<String>) -> Response {
    let found = app.db.lock().unwrap().find("SELECT template, data FROM report_snapshots WHERE token_hash=$1 AND expires>$2",
        params![hash(&token), now()], |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?)));
    let private = [("cache-control", "no-store"), ("referrer-policy", "no-referrer"), ("x-robots-tag", "noindex")];
    match found {
        Ok(Some((template, data))) => (private, Html(render(&template, &data))).into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, "This report link has expired or isn't valid.").into_response(),
        Err(e) => broken(e).into_response(),
    }
}
