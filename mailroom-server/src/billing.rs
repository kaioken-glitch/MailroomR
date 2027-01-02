//! Prepaid company billing through Paystack. M-PESA can't recur, so a company buys
//! one month or one year at a time. Only Paystack's signed webhook marks a payment paid.
use super::{broken, now, onboarding, random_token, session, workspace, App, Fail, Reply, Shared};
use crate::{config::Workspace, db::Connection, params};
use axum::{body::Bytes, extract::State, http::{HeaderMap, StatusCode}, Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha512};

pub struct Paystack { secret: String, price_kes: i64 }

impl Paystack {
    /// On only when both the secret key and the price are set.
    pub fn from_env() -> Result<Option<Self>, String> {
        let var = |name| std::env::var(name).unwrap_or_default().trim().to_string();
        let (secret, price) = (var("PAYSTACK_SECRET_KEY"), var("PAYSTACK_PRICE_KES"));
        if secret.is_empty() || price.is_empty() {
            return Ok(None);
        }
        let price_kes = price.parse().ok().filter(|p| (1..=100_000).contains(p)).ok_or("PAYSTACK_PRICE_KES must be a whole number of shillings")?;
        Ok(Some(Self { secret, price_kes }))
    }
}

const NOT_SET_UP: Fail = (StatusCode::SERVICE_UNAVAILABLE, "Billing is not set up on this server");
const FAILED: Fail = (StatusCode::BAD_GATEWAY, "Couldn't reach the payment provider. Try again shortly.");

#[derive(Serialize)]
pub struct Status { pub price_kes: i64, pub members: i64, pub paid_until: i64 }

#[derive(Deserialize)]
pub struct Buy { months: i64 }

fn members(db: &Connection, company: &str) -> Reply<i64> {
    db.one("SELECT COUNT(*) FROM memberships WHERE company=$1 AND status='active'", params![company]).map_err(broken)
}

pub(crate) fn owner(db: &Connection, w: &Workspace, h: &HeaderMap) -> Reply<String> {
    let me = session(db, w, h)?;
    if me.role != "Owner" || onboarding::company(db, w)?.is_none() {
        return Err((StatusCode::FORBIDDEN, "Only a company owner manages billing"));
    }
    Ok(me.email)
}

pub async fn get_status(State(app): Shared, h: HeaderMap) -> Reply<Json<Status>> {
    let w = workspace(&app.config, &h)?;
    let pay = app.paystack.as_ref().ok_or(NOT_SET_UP)?;
    let db = app.db.lock().unwrap();
    owner(&db, w, &h)?;
    let paid_until = db.find("SELECT paid_until FROM billing WHERE company=$1", params![w.slug], |r| r.get(0)).map_err(broken)?.unwrap_or(0);
    Ok(Json(Status { price_kes: pay.price_kes, members: members(&db, &w.slug)?, paid_until }))
}

/// Records what is being bought, then returns Paystack's checkout page.
pub async fn post_checkout(State(app): Shared, h: HeaderMap, Json(buy): Json<Buy>) -> Reply<String> {
    let w = workspace(&app.config, &h)?;
    let pay = app.paystack.as_ref().ok_or(NOT_SET_UP)?;
    if buy.months != 1 && buy.months != 12 {
        return Err((StatusCode::BAD_REQUEST, "Buy 1 or 12 months"));
    }
    let reference = format!("mr-{}", random_token());
    // The amount is in cents and is fixed here, never taken from the app.
    let (email, amount) = {
        let db = app.db.lock().unwrap();
        let email = owner(&db, w, &h)?;
        let amount = pay.price_kes * 100 * members(&db, &w.slug)?.max(1) * buy.months;
        db.execute("INSERT INTO payments(reference, company, months, amount, created) VALUES ($1,$2,$3,$4,$5)",
                   params![reference, w.slug, buy.months, amount, now()]).map_err(broken)?;
        (email, amount)
    };
    let res = reqwest::Client::new()
        .post("https://api.paystack.co/transaction/initialize")
        .bearer_auth(&pay.secret)
        .timeout(std::time::Duration::from_secs(15))
        .json(&json!({ "email": email, "amount": amount, "currency": "KES", "reference": reference }))
        .send().await.map_err(|_| FAILED)?;
    let body: Value = res.json().await.map_err(|_| FAILED)?;
    match body["data"]["authorization_url"].as_str() {
        Some(url) if url.starts_with("https://") => Ok(url.to_string()),
        _ => {
            eprintln!("[{}] Paystack refused the checkout: {}", w.slug, body["message"]);
            Err(FAILED)
        }
    }
}

fn hmac(key: &[u8], message: &[u8]) -> Vec<u8> {
    let mut block = [0u8; 128];
    if key.len() > 128 {
        block[..64].copy_from_slice(&Sha512::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |byte: u8| block.map(|b| b ^ byte);
    let inner = Sha512::new().chain_update(pad(0x36)).chain_update(message).finalize();
    Sha512::new().chain_update(pad(0x5c)).chain_update(inner).finalize().to_vec()
}

/// Paystack signs the raw body with the secret key.
pub fn signed(secret: &str, body: &[u8], signature: &str) -> bool {
    let expected: String = hmac(secret.as_bytes(), body).iter().map(|b| format!("{b:02x}")).collect();
    // Comparing digests keeps timing from revealing the signature.
    Sha512::digest(expected) == Sha512::digest(signature)
}

/// Extends the company's paid time once per payment, and only for the exact amount asked.
pub fn apply(db: &Connection, event: &Value, at: i64) -> Reply<bool> {
    let data = &event["data"];
    if event["event"] != "charge.success" || data["status"] != "success" || data["currency"] != "KES" {
        return Ok(false);
    }
    let (Some(reference), Some(amount)) = (data["reference"].as_str(), data["amount"].as_i64()) else { return Ok(false) };
    let changed = db.execute(
        "WITH paid AS (UPDATE payments SET status='paid', paid_at=$3::bigint WHERE reference=$1 AND amount=$2 AND status='pending' RETURNING company, months)
         INSERT INTO billing(company, paid_until)
         SELECT company, $3::bigint + CASE WHEN months=12 THEN 31536000 ELSE 2592000 END FROM paid
         ON CONFLICT(company) DO UPDATE SET paid_until = GREATEST(billing.paid_until, $3::bigint) + (excluded.paid_until - $3::bigint)",
        params![reference, amount, at]).map_err(broken)?;
    Ok(changed > 0)
}

pub async fn webhook(State(app): Shared, h: HeaderMap, body: Bytes) -> Reply<&'static str> {
    let pay = app.paystack.as_ref().ok_or(NOT_SET_UP)?;
    let signature = h.get("x-paystack-signature").and_then(|v| v.to_str().ok()).unwrap_or("");
    if !signed(&pay.secret, &body, signature) {
        return Err((StatusCode::UNAUTHORIZED, "Bad signature"));
    }
    let event: Value = serde_json::from_slice(&body).map_err(|_| (StatusCode::BAD_REQUEST, "Bad request"))?;
    apply(&app.db.lock().unwrap(), &event, now())?;
    Ok("ok")
}
