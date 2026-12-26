use super::*;

const TOML: &str = r#"
[[workspace]]
slug = "acme"
hosts = ["acme.mail.example"]
domain = "acme.co.ke"
owners = ["amina@acme.co.ke"]
external = ["contractor@partner.example"]

[[workspace]]
slug = "beta"
hosts = ["beta.mail.example"]
domain = "beta.co.ke"
owners = ["bo@beta.co.ke"]
"#;

fn check(config: &Config, db: &Connection, slug_host: &str, email: &str) -> Option<&'static str> {
    role(db, config.by_host(slug_host).unwrap(), email).unwrap()
}

#[test]
fn access_rules() {
    let c = Config::parse(TOML).unwrap();
    let db = open(":memory:").unwrap();
    let acme = "acme.mail.example:443";
    assert_eq!(check(&c, &db, acme, "amina@acme.co.ke"), Some("Owner"));
    assert_eq!(check(&c, &db, acme, "new@acme.co.ke"), Some("Member"));
    assert_eq!(check(&c, &db, acme, "contractor@partner.example"), Some("Member"));
    assert_eq!(check(&c, &db, acme, "priya.shah@harborline.example"), None);
    assert_eq!(check(&c, &db, acme, "x@evil-acme.co.ke"), None);
    assert_eq!(check(&c, &db, acme, "x@acme.co.ke.evil.example"), None);
    assert_eq!(check(&c, &db, "beta.mail.example", "new@acme.co.ke"), None);
    // An invite applies to one workspace only, and never makes an outsider an admin.
    db.execute("INSERT INTO invites VALUES ('acme','priya.shah@harborline.example','Admin')", []).unwrap();
    assert_eq!(check(&c, &db, acme, "priya.shah@harborline.example"), Some("Member"));
    assert_eq!(check(&c, &db, "beta.mail.example", "priya.shah@harborline.example"), None);
    // A leftover invite does not get a free address past the block.
    db.execute("INSERT INTO invites VALUES ('acme','a@gmail.com','Member')", []).unwrap();
    assert_eq!(check(&c, &db, acme, "a@gmail.com"), None);
}

#[test]
fn bad_config_and_input_are_refused() {
    assert!(Config::parse(&TOML.replace("beta.co.ke\"\nowners", "gmail.com\"\nowners")).is_err());
    assert!(Config::parse(&TOML.replace("contractor@partner.example", "c@gmail.com")).is_err());
    assert!(Config::parse(&TOML.replace("beta.mail.example", "acme.mail.example")).is_err());
    assert!(Config::parse(TOML).unwrap().by_host("other.mail.example").is_none());
    for bad in ["a@b@c.com", "a b@c.com", "@c.com", "a@localhost", "a@c.com."] {
        assert!(normalize(bad).is_none(), "{bad}");
    }
}

/// Ends the one-minute wait, as if time had passed.
fn wait(db: &Connection) { db.execute("UPDATE codes SET sent=0", []).unwrap(); }

#[test]
fn daily_limits() {
    let c = Config::parse(TOML).unwrap();
    let w = c.by_host("acme.mail.example").unwrap();
    let db = open(":memory:").unwrap();
    for _ in 0..CODES_PER_DAY { issue(&db, w, "a@acme.co.ke").unwrap(); wait(&db); }
    assert_eq!(issue(&db, w, "a@acme.co.ke").unwrap_err(), TOO_MANY);

    let victim = "b@acme.co.ke";
    let mut wrong = 0;
    'days: loop {
        let code = issue(&db, w, victim).unwrap();
        wait(&db);
        let guess = if code == "000000" { "111111" } else { "000000" };
        for _ in 0..5 {
            redeem(&db, w, victim, guess).unwrap_err();
            wrong += 1;
            if wrong == FAILS_PER_DAY { break 'days; }
        }
    }
    assert_eq!(issue(&db, w, victim).unwrap_err(), TOO_MANY);
    assert_eq!(redeem(&db, w, victim, "000000").unwrap_err(), TOO_MANY);
    // A day later the address works again.
    db.execute("UPDATE events SET at=at-86401", []).unwrap();
    let code = issue(&db, w, victim).unwrap();
    redeem(&db, w, victim, &code).unwrap();
    assert!(redeem(&db, w, victim, &code).is_err(), "a code works once");
}

#[test]
fn failed_send_is_refunded_but_still_waits() {
    let c = Config::parse(TOML).unwrap();
    let w = c.by_host("acme.mail.example").unwrap();
    let db = open(":memory:").unwrap();
    let email = "a@acme.co.ke";
    let code = issue(&db, w, email).unwrap();
    cancel(&db, &w.slug, email).unwrap();
    assert_eq!(recent(&db, &w.slug, Some(email), "code").unwrap(), 0);
    assert!(redeem(&db, w, email, &code).is_err());
    assert_eq!(recent(&db, &w.slug, Some(email), "fail").unwrap(), 0);
    assert_eq!(issue(&db, w, email).unwrap_err().0, StatusCode::TOO_MANY_REQUESTS);
}

#[test]
fn mail_settings_fail_closed() {
    use mail::Mailer;
    let from = || Some("signin@mail.example".to_string());
    let bad = |provider: &str, key: &str| Mailer::choose("", provider, key.into(), from()).is_err();
    assert!(bad("", ""));
    assert!(bad("postmark", "POSTMARK_API_TEST"));
    assert!(bad("resend", "not-a-resend-key"));
    assert!(bad("sendgrid", "t"));
    assert!(Mailer::choose("", "", "t".into(), None).is_err());
    assert!(Mailer::choose("yes please", "", "t".into(), from()).is_err());
    assert!(matches!(Mailer::choose("true", "", String::new(), None), Ok(Mailer::DryRun)));
    assert!(Mailer::choose("false", "resend", "re_abc".into(), from()).is_ok());
}

/// Sends one code to a fake provider. Returns the result and the raw request.
fn fake_send(provider: mail::Provider, status: &'static str, reply: &'static str) -> (Result<String, String>, String) {
    use std::io::{Read, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/email", server.local_addr().unwrap());
    let got = std::thread::spawn(move || {
        let (mut s, _) = server.accept().unwrap();
        let (mut all, mut buf) = (Vec::new(), [0; 4096]);
        while !(String::from_utf8_lossy(&all).contains("123456") && all.ends_with(b"}")) {
            let n = s.read(&mut buf).unwrap();
            if n == 0 { break; }
            all.extend_from_slice(&buf[..n]);
        }
        write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
        String::from_utf8(all).unwrap()
    });
    let m = mail::Mailer::Http { provider, url, key: "secret-key".into(), from: "signin@mail.example".into() };
    let result = m.send_code("acme", "a@acme.co.ke", "123456");
    (result, got.join().unwrap())
}

#[test]
fn provider_requests_and_replies() {
    use mail::Provider::{Postmark, Resend};
    let (result, request) = fake_send(Postmark, "200 OK", r#"{"ErrorCode":0,"MessageID":"pm-1"}"#);
    assert_eq!(result.unwrap(), "pm-1");
    for part in ["X-Postmark-Server-Token: secret-key", "a@acme.co.ke", "outbound"] {
        assert!(request.contains(part), "{part}");
    }
    let (result, request) = fake_send(Resend, "200 OK", r#"{"id":"re-1"}"#);
    assert_eq!(result.unwrap(), "re-1");
    assert!(request.contains("Authorization: Bearer secret-key"));
    // A 200 without a message ID is a failure.
    assert!(fake_send(Postmark, "200 OK", "{}").0.is_err());
    assert!(fake_send(Resend, "200 OK", "{}").0.is_err());
    let e = fake_send(Resend, "429 Too Many Requests", r#"{"name":"daily_quota_exceeded","echo":"secret-key 123456"}"#).0.unwrap_err();
    assert!(e.contains("daily_quota_exceeded") && !e.contains("secret-key") && !e.contains("123456"));
}

#[test]
fn google_claims_are_checked() {
    use serde_json::json;
    let check = |c| google::verified_email(&c, "app", 100);
    let ok = json!({"iss":"https://accounts.google.com","aud":"app","exp":200,"email":"A@gmail.com","email_verified":true});
    assert_eq!(check(ok.clone()).unwrap(), "a@gmail.com");
    for (key, value) in [("aud", json!("other")), ("exp", json!(50)), ("iss", json!("evil")),
        ("email_verified", json!(false)), ("email", json!("a@acme.co.ke"))] {
        let mut c = ok.clone();
        c[key] = value;
        assert!(check(c).is_err(), "{key}");
    }
    let mut hosted = ok.clone();
    hosted["email"] = json!("a@acme.co.ke");
    hosted["hd"] = json!("acme.co.ke");
    assert!(check(hosted).is_ok());
}
