//! Release-news signups from the download page. Addresses are only stored; nothing is sent.
use axum::{extract::State, http::StatusCode, Json};

use crate::{config::normalize, db::Connection, params, Reply, Shared};

/// The endpoint is public, so new addresses are capped over any 24 hours.
pub const PER_DAY: i64 = 200;

#[derive(serde::Deserialize)]
pub struct Signup {
    email: String,
}

/// Saving an address twice is not an error, so the reply never says who has signed up.
pub fn add(db: &Connection, email: &str) -> Reply<()> {
    let email = normalize(email).ok_or((StatusCode::BAD_REQUEST, "Enter a valid email address"))?;
    let today = db.one("SELECT COUNT(*) FROM subscribers WHERE at>$1", params![crate::now() - 86_400]).map_err(crate::broken)?;
    if today >= PER_DAY {
        return Err((StatusCode::TOO_MANY_REQUESTS, "Too many signups today. Try again tomorrow."));
    }
    db.execute("INSERT INTO subscribers VALUES ($1,$2) ON CONFLICT(email) DO NOTHING", params![email, crate::now()])
        .map_err(crate::broken)?;
    Ok(())
}

pub async fn post(State(app): Shared, Json(signup): Json<Signup>) -> Reply<StatusCode> {
    add(&app.db.lock().unwrap(), &signup.email)?;
    Ok(StatusCode::NO_CONTENT)
}
