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
fn mail_settings_fail_closed() {
    let from = || Some("signin@mail.example".to_string());
    assert!(mail::Mailer::choose("", String::new(), from()).is_err());
    assert!(mail::Mailer::choose("", "t".into(), None).is_err());
    assert!(mail::Mailer::choose("yes please", "t".into(), from()).is_err());
    assert!(matches!(mail::Mailer::choose("true", String::new(), None), Ok(mail::Mailer::DryRun)));
}

#[test]
fn postmark_request_and_errors() {
    use std::io::{Read, Write};
    for (status, ok) in [("200 OK", true), ("422 Unprocessable Entity", false)] {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/email", server.local_addr().unwrap());
        let got = std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            let (mut all, mut buf) = (Vec::new(), [0; 4096]);
            while !String::from_utf8_lossy(&all).contains("TrackLinks") || !all.ends_with(b"}") {
                let n = s.read(&mut buf).unwrap();
                if n == 0 { break; }
                all.extend_from_slice(&buf[..n]);
            }
            write!(s, "HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").unwrap();
            String::from_utf8(all).unwrap()
        });
        let m = mail::Mailer::Postmark { url, token: "secret-token".into(), from: "signin@mail.example".into() };
        let result = m.send_code("acme", "a@acme.co.ke", "123456");
        assert_eq!(result.is_ok(), ok);
        if let Err(e) = result { assert!(!e.contains("secret-token") && !e.contains("123456")); }
        let request = got.join().unwrap();
        for part in ["X-Postmark-Server-Token: secret-token", "a@acme.co.ke", "123456", "outbound"] {
            assert!(request.contains(part), "{part}");
        }
    }
}
