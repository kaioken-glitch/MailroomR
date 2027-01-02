use super::*;

/// A fresh schema for each test, on the server named by TEST_DATABASE_URL.
fn test_db() -> Connection {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let url = std::env::var("TEST_DATABASE_URL").expect("set TEST_DATABASE_URL to a throwaway Postgres database");
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Connection::open(&url, &format!("test_{}_{n}", std::process::id())).unwrap()
}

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
    let db = test_db();
    let acme = "acme.mail.example:443";
    assert_eq!(check(&c, &db, acme, "amina@acme.co.ke"), Some("Owner"));
    assert_eq!(check(&c, &db, acme, "new@acme.co.ke"), Some("Member"));
    assert_eq!(check(&c, &db, acme, "contractor@partner.example"), Some("Member"));
    assert_eq!(check(&c, &db, acme, "priya.shah@harborline.example"), None);
    assert_eq!(check(&c, &db, acme, "x@evil-acme.co.ke"), None);
    assert_eq!(check(&c, &db, acme, "x@acme.co.ke.evil.example"), None);
    assert_eq!(check(&c, &db, "beta.mail.example", "new@acme.co.ke"), None);
    // An invite applies to one workspace only, and never makes an outsider an admin.
    db.execute("INSERT INTO invites VALUES ('acme','priya.shah@harborline.example','Admin')", params![]).unwrap();
    assert_eq!(check(&c, &db, acme, "priya.shah@harborline.example"), Some("Member"));
    assert_eq!(check(&c, &db, "beta.mail.example", "priya.shah@harborline.example"), None);
    // A leftover invite does not get a free address past the block.
    db.execute("INSERT INTO invites VALUES ('acme','a@gmail.com','Member')", params![]).unwrap();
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
fn wait(db: &Connection) { db.execute("UPDATE codes SET sent=0", params![]).unwrap(); }

#[test]
fn daily_limits() {
    let c = Config::parse(TOML).unwrap();
    let w = c.by_host("acme.mail.example").unwrap();
    let db = test_db();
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
    db.execute("UPDATE events SET at=at-86401", params![]).unwrap();
    let code = issue(&db, w, victim).unwrap();
    redeem(&db, w, victim, &code).unwrap();
    assert!(redeem(&db, w, victim, &code).is_err(), "a code works once");
}

#[test]
fn failed_send_is_refunded_but_still_waits() {
    let c = Config::parse(TOML).unwrap();
    let w = c.by_host("acme.mail.example").unwrap();
    let db = test_db();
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

#[test]
fn smtp_settings_fail_closed() {
    use mail::Mailer;
    let try_it = |host: &str, port: &str, pass: &str| {
        Mailer::smtp(host, port, "u".into(), pass.into(), Some("a@mail.example".into()))
    };
    assert!(try_it("smtp.example.com", "", "p").is_ok());
    assert!(try_it("smtp.example.com", "465", "p").is_ok());
    assert!(try_it("", "587", "p").is_err());
    assert!(try_it("smtp.example.com", "abc", "p").is_err());
    assert!(try_it("smtp.example.com", "587", "").is_err());
}

#[test]
fn inbound_mail_is_private_and_skips_sign_in_codes() {
    let c = Config::parse(TOML).unwrap();
    let w = c.by_host("acme.mail.example").unwrap();
    let db = test_db();
    let mail = |id: &str, from: &str, to: &str| inbound::Mail {
        message_id: id.into(),
        from_full: inbound::Address { email: from.into(), name: String::new() },
        original_recipient: to.into(),
        html_body: "<style>x{}</style><p>Hi &amp; bye</p>".into(),
        ..Default::default()
    };
    let save = |m| inbound::store(&db, w, Some("signin@mail.example"), &m).unwrap();
    assert!(save(mail("1", "x@other.com", "Boss+tag@acme.co.ke")));
    assert!(save(mail("1", "x@other.com", "boss@acme.co.ke")));
    assert!(!save(mail("2", "SignIn@mail.example", "boss@acme.co.ke")));
    assert!(!save(mail("3", "x@other.com", "boss@elsewhere.com")));
    let (count, to, body): (i64, String, String) = db
        .find("SELECT COUNT(*) OVER (), recipient, body FROM threads", params![], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(Option::unwrap)
        .unwrap();
    assert_eq!((count, to.as_str(), body.as_str()), (1, "boss@acme.co.ke", "Hi & bye"));
    let me = |email: &str| Me { workspace: w.slug.clone(), email: email.into(), role: "Member", external: false, mailbox: email.into(), personal: false, pending: false, mail: true, name: String::new() };
    assert!(visible(w, &me("boss@acme.co.ke"), &to));
    assert!(!visible(w, &me("a@acme.co.ke"), &to));
}

#[test]
fn only_postmarks_own_verdict_counts() {
    let h = |name: &str, value: &str| inbound::Header { name: name.into(), value: value.into() };
    let spf = h("Received-SPF", "Pass (ok) envelope-from=\"a@other.com\";");
    assert!(inbound::verified(std::slice::from_ref(&spf), "x@other.com"));
    assert!(!inbound::verified(std::slice::from_ref(&spf), "x@bank.com"));
    assert!(inbound::verified(&[h("X-Spam-Tests", "A,DKIM_VALID_AU")], "x@bank.com"));
    // A line the sender wrote into their own message sits below its Received trail.
    assert!(!inbound::verified(&[h("Received", "from evil by mx"), h("X-Spam-Tests", "DKIM_VALID_AU")], "x@bank.com"));
}

#[test]
fn personal_mode_gives_private_addresses_and_delivers_locally() {
    let c = Config::parse(&TOML.replace("[[workspace]]", "[[workspace]]\npersonal = true\nopen_signup = true")).unwrap();
    let w = c.by_host("acme.mail.example").unwrap();
    let db = test_db();
    let account = |email: &str| {
        let mailbox = personal::mailbox(&db, w, email).unwrap();
        Me { workspace: w.slug.clone(), email: email.into(), role: "Member", external: true, mailbox, personal: true, pending: false, mail: true, name: String::new() }
    };
    let ann = account("ann@gmail.com");
    let other = account("ann@yahoo.com");
    assert_eq!((ann.mailbox.as_str(), other.mailbox.as_str()), ("ann@acme.co.ke", "ann2@acme.co.ke"));
    assert_ne!(account("support@gmail.com").mailbox, "support@acme.co.ke");
    assert!(role(&db, w, "new@gmail.com").unwrap().is_some());
    assert!(role(&db, w, "intruder@acme.co.ke").unwrap().is_none());
    let message = |to: &str| personal::Outgoing { to: to.into(), subject: "Hi".into(), body: "Hello".into() };
    assert!(!personal::prepare(&db, w, &ann, message("ann2@acme.co.ke")).unwrap().1);
    assert!(personal::prepare(&db, w, &ann, message("x@elsewhere.com")).unwrap().1);
    assert!(personal::prepare(&db, w, &ann, message("nobody@acme.co.ke")).is_err());
    let to: String = db.find("SELECT recipient FROM threads", params![], |r| r.get(0)).unwrap().unwrap();
    assert!(visible(w, &other, &to) && !visible(w, &ann, &to));
}

#[test]
fn chats_are_members_only_and_broadcasts_admin_only() {
    let c = Config::parse(&TOML.replace("[[workspace]]", "[[workspace]]\npersonal = true\nopen_signup = true")).unwrap();
    let w = c.by_host("acme.mail.example").unwrap();
    let db = test_db();
    let account = |email: &str| {
        let mailbox = personal::mailbox(&db, w, email).unwrap();
        Me { workspace: w.slug.clone(), email: email.into(), role: "Member", external: true, mailbox, personal: true, pending: false, mail: true, name: String::new() }
    };
    let (ann, bob, eve) = (account("ann@gmail.com"), account("bob@gmail.com"), account("eve@gmail.com"));
    let group = |broadcast, member: &str| chat::NewGroup { name: "Ops".into(), members: vec![member.into()], broadcast };
    assert!(chat::create(&db, w, &ann, group(false, "ghost@acme.co.ke")).is_err());
    let open_chat = chat::create(&db, w, &ann, group(false, "bob@acme.co.ke")).unwrap();
    let news = chat::create(&db, w, &ann, group(true, "bob@acme.co.ke")).unwrap();
    assert!(chat::post(&db, w, &bob, open_chat, "hi").is_ok());
    assert_eq!(chat::post(&db, w, &bob, news, "hi").unwrap_err().0, StatusCode::FORBIDDEN);
    assert_eq!(chat::post(&db, w, &eve, open_chat, "hi").unwrap_err().0, StatusCode::NOT_FOUND);
    assert!(chat::post(&db, w, &ann, news, "release is out").is_ok());
    assert!(chat::list(&db, w, &eve).unwrap().is_empty());
    let seen = chat::list(&db, w, &bob).unwrap();
    assert_eq!((seen.len(), seen[0].id, seen[0].admin, seen[0].posts.len()), (2, news, false, 1));
}

#[test]
fn presence_and_folders_are_members_only() {
    let c = Config::parse(&TOML.replace("[[workspace]]", "[[workspace]]\npersonal = true\nopen_signup = true")).unwrap();
    let w = c.by_host("acme.mail.example").unwrap();
    let db = test_db();
    let account = |email: &str| {
        let mailbox = personal::mailbox(&db, w, email).unwrap();
        Me { workspace: w.slug.clone(), email: email.into(), role: "Member", external: true, mailbox, personal: true, pending: false, mail: true, name: String::new() }
    };
    let (ann, bob, eve) = (account("ann@gmail.com"), account("bob@gmail.com"), account("eve@gmail.com"));
    let g = chat::create(&db, w, &ann, chat::NewGroup { name: "Ops".into(), members: vec!["bob@acme.co.ke".into()], broadcast: false }).unwrap();
    let beat = |typing| team::Beat { here: true, status: "busy".into(), typing };
    let seen = team::beat(&db, w, &ann, g, beat(false)).unwrap();
    assert_eq!((seen[0].state.as_str(), seen[1].state.as_str()), ("busy", "offline"));
    assert_eq!(team::beat(&db, w, &bob, g, beat(true)).unwrap()[1].state, "typing");
    assert!(team::beat(&db, w, &eve, g, beat(false)).is_err());
    let item = |parent, link: &str| team::NewItem { parent, name: "Plan".into(), link: link.into() };
    let folder = team::add(&db, w, &ann, g, item(0, "")).unwrap();
    assert!(team::add(&db, w, &bob, g, item(folder, "https://example.com/a")).is_ok());
    assert!(team::add(&db, w, &bob, g, item(folder, "file:///c:/x.exe")).is_err());
    assert!(team::add(&db, w, &eve, g, item(0, "")).is_err());
    assert!(team::remove(&db, w, &bob, g, folder).is_err());
    assert_eq!(team::remove(&db, w, &ann, g, folder).unwrap_err().0, StatusCode::CONFLICT);
}

#[test]
fn invited_people_join_only_after_accepting() {
    let c = Config::parse(&TOML.replace("slug = \"acme\"", "slug = \"acme\"\nname = \"Acme\"")).unwrap();
    let db = test_db();
    onboarding::setup(&db, &c).unwrap();
    onboarding::setup(&db, &c).unwrap();
    let w = c.by_host("acme.mail.example").unwrap();
    let new = "wanjiru@acme.co.ke";
    assert_eq!(role(&db, w, "amina@acme.co.ke").unwrap(), Some("Owner"));
    assert_eq!(role(&db, w, new).unwrap(), None);
    db.execute("INSERT INTO invites VALUES ($1,$2,'Member')", params![w.slug, new]).unwrap();
    assert!(onboarding::add(&db, w, "amina@acme.co.ke", new, "Member").unwrap());

    let token = start_session(&db, w, new).unwrap();
    let mut h = HeaderMap::new();
    h.insert("authorization", format!("Bearer {token}").parse().unwrap());
    assert!(identify(&db, w, &h).unwrap().pending);
    assert!(session(&db, w, &h).is_err());

    let info = onboarding::details(&db, w, new).unwrap();
    assert_eq!((info.company.as_str(), info.invited_by.as_str(), info.version), ("Acme", "amina@acme.co.ke", 1));
    assert!(onboarding::accept(&db, w, new, 0).is_err());
    onboarding::accept(&db, w, new, 1).unwrap();
    assert!(session(&db, w, &h).is_ok());
    assert!(!onboarding::add(&db, w, "amina@acme.co.ke", new, "Member").unwrap());

    onboarding::remove(&db, w, new).unwrap();
    assert!(onboarding::details(&db, w, new).is_err());
}

#[test]
fn invitation_email_escapes_names() {
    let (subject, text, html) = onboarding::email("A<b>", "o@x.co", "n@x.co", "Member", "https://m.x.co");
    assert!(subject.contains("A<b>") && text.contains("n@x.co"));
    assert!(html.contains("A&lt;b&gt;") && !html.contains("A<b>"));
}

#[test]
fn a_gmail_business_is_owner_and_invite_only() {
    let toml = "[[workspace]]\nslug = \"biz\"\nname = \"Biz\"\nsign_in = \"gmail\"\nhosts = [\"127.0.0.1\"]\nowners = [\"boss@gmail.com\"]\n";
    let c = Config::parse(toml).unwrap();
    let db = test_db();
    onboarding::setup(&db, &c).unwrap();
    let w = c.by_host("127.0.0.1").unwrap();
    assert_eq!(role(&db, w, "boss@gmail.com").unwrap(), Some("Owner"));
    assert_eq!(role(&db, w, "stranger@gmail.com").unwrap(), None);
    db.execute("INSERT INTO invites VALUES ($1,'mate@gmail.com','Admin')", params![w.slug]).unwrap();
    onboarding::add(&db, w, "boss@gmail.com", "mate@gmail.com", "Admin").unwrap();
    assert_eq!(role(&db, w, "mate@gmail.com").unwrap(), Some("Admin"));
    assert_eq!(onboarding::waiting(&db, &c, "mate@gmail.com").unwrap(), ["Biz"]);
    onboarding::accept(&db, w, "mate@gmail.com", 1).unwrap();
    assert!(onboarding::waiting(&db, &c, "mate@gmail.com").unwrap().is_empty());
}

#[test]
fn a_gmail_business_can_chat() {
    let c = Config::parse("[[workspace]]\nslug = \"g\"\nname = \"G\"\nsign_in = \"gmail\"\nhosts = [\"h.x\"]\nowners = [\"boss@gmail.com\"]\n").unwrap();
    assert!(c.workspaces[0].is_company("mate@gmail.com"));
}

#[test]
fn only_joined_colleagues_can_be_picked() {
    let toml = "[[workspace]]\nslug = \"biz\"\nname = \"Biz\"\nsign_in = \"gmail\"\nhosts = [\"127.0.0.1\"]\nowners = [\"boss@gmail.com\"]\n";
    let c = Config::parse(toml).unwrap();
    let db = test_db();
    onboarding::setup(&db, &c).unwrap();
    let w = c.by_host("127.0.0.1").unwrap();
    onboarding::add(&db, w, "boss@gmail.com", "mate@gmail.com", "Member").unwrap();
    let me = Me { workspace: "biz".into(), email: "boss@gmail.com".into(), role: "Owner", external: false,
        mailbox: "boss@gmail.com".into(), personal: false, pending: false, mail: false, name: String::new() };
    assert_eq!(chat::people(&db, w, &me).unwrap(), ["boss@gmail.com"]);
    db.execute("INSERT INTO invites VALUES ($1,'mate@gmail.com','Member')", params![w.slug]).unwrap();
    onboarding::accept(&db, w, "mate@gmail.com", 1).unwrap();
    assert_eq!(chat::people(&db, w, &me).unwrap(), ["boss@gmail.com", "mate@gmail.com"]);
    onboarding::remove(&db, w, "mate@gmail.com").unwrap();
    assert_eq!(chat::people(&db, w, &me).unwrap(), ["boss@gmail.com"]);
}

#[test]
fn a_company_without_a_host_is_reached_by_name_beside_the_personal_inbox() {
    let config = Config::parse(r#"
[[workspace]]
slug = "home"
hosts = ["mail.example"]
domain = "in.mail.example"
owners = ["boss@in.mail.example"]
personal = true

[[workspace]]
slug = "team"
name = "Team"
sign_in = "gmail"
hosts = []
owners = ["boss@gmail.com"]
"#).unwrap();
    let mut h = HeaderMap::new();
    h.insert(HOST, "mail.example".parse().unwrap());
    assert_eq!(workspace(&config, &h).unwrap().slug, "home");
    h.insert(COMPANY, "team".parse().unwrap());
    assert_eq!(workspace(&config, &h).unwrap().slug, "team");
    // The personal workspace and unknown names can't be picked this way.
    for bad in ["home", "other"] {
        h.insert(COMPANY, bad.parse().unwrap());
        assert!(workspace(&config, &h).is_err());
    }
    assert_eq!(config.address(&config.workspaces[1]), "https://mail.example/w/team");
}

#[test]
fn memberships_choose_the_companies_and_keep_them_apart() {
    let config = Config::parse(r#"
[[workspace]]
slug = "one"
name = "One"
sign_in = "gmail"
hosts = []
owners = ["a@gmail.com"]

[[workspace]]
slug = "two"
name = "Two"
sign_in = "gmail"
hosts = []
owners = ["b@gmail.com"]
"#).unwrap();
    let db = test_db();
    onboarding::setup(&db, &config).unwrap();
    let (one, two) = (&config.workspaces[0], &config.workspaces[1]);
    let expires = now() + 60;

    let mine = open_companies(&db, &config, "a@gmail.com", expires).unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!((mine[0].name.as_str(), mine[0].me.workspace.as_str()), ("One", "one"));
    let mut h = HeaderMap::new();
    h.insert("authorization", format!("Bearer {}", mine[0].token).parse().unwrap());
    assert!(session(&db, one, &h).is_ok());
    assert!(session(&db, two, &h).is_err());
    assert!(open_companies(&db, &config, "stranger@gmail.com", expires).unwrap().is_empty());

    // An invitation shows up as pending; removing the person takes it away.
    db.execute("INSERT INTO invites VALUES ('two','a@gmail.com','Member')", params![]).unwrap();
    onboarding::add(&db, two, "b@gmail.com", "a@gmail.com", "Member").unwrap();
    let both = open_companies(&db, &config, "a@gmail.com", expires).unwrap();
    assert_eq!(both.iter().map(|o| (o.me.workspace.as_str(), o.me.pending)).collect::<Vec<_>>(), [("one", false), ("two", true)]);
    onboarding::remove(&db, two, "a@gmail.com").unwrap();
    assert_eq!(open_companies(&db, &config, "a@gmail.com", expires).unwrap().len(), 1);
}

#[test]
fn a_gmail_business_delivers_to_joined_members_only() {
    let toml = "[[workspace]]\nslug = \"biz\"\nname = \"Biz\"\nsign_in = \"gmail\"\nhosts = [\"127.0.0.1\"]\nowners = [\"boss@gmail.com\"]\n";
    let c = Config::parse(toml).unwrap();
    let db = test_db();
    onboarding::setup(&db, &c).unwrap();
    let w = c.by_host("127.0.0.1").unwrap();
    onboarding::add(&db, w, "boss@gmail.com", "mate@gmail.com", "Member").unwrap();
    db.execute("INSERT INTO invites VALUES ($1,'mate@gmail.com','Member')", params![w.slug]).unwrap();
    let me = describe(&db, w, "boss@gmail.com".into()).unwrap().unwrap();
    assert_eq!((me.name.as_str(), me.mail), ("Biz", true));
    let mail = |to: &str| personal::Outgoing { to: to.into(), subject: "Hi".into(), body: "One\nTwo".into() };
    // Invited is not yet joined, and outsiders are refused.
    for to in ["mate@gmail.com", "else@example.com"] {
        assert_eq!(personal::prepare(&db, w, &me, mail(to)).err().unwrap().0, StatusCode::UNPROCESSABLE_ENTITY);
    }
    onboarding::accept(&db, w, "mate@gmail.com", 1).unwrap();
    let (_, outside) = personal::prepare(&db, w, &me, mail("mate@gmail.com")).unwrap();
    assert!(!outside);
    let to: String = db.find("SELECT recipient FROM threads WHERE workspace=$1", params![w.slug], |r| r.get(0)).unwrap().unwrap();
    assert_eq!(to, "mate@gmail.com");
}

#[test]
fn a_contract_is_stamped_delivered_and_its_record_cannot_change() {
    use lopdf::{dictionary, Document};
    let mut doc = Document::with_version("1.5");
    let pages = doc.new_object_id();
    let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages });
    doc.objects.insert(pages, dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()] }.into());
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", root);
    let mut pdf = Vec::new();
    doc.save_to(&mut pdf).unwrap();

    let toml = "[[workspace]]\nslug = \"biz\"\nname = \"Biz\"\nsign_in = \"gmail\"\nhosts = [\"127.0.0.1\"]\nowners = [\"boss@gmail.com\"]\n";
    let c = Config::parse(toml).unwrap();
    let db = test_db();
    onboarding::setup(&db, &c).unwrap();
    let w = c.by_host("127.0.0.1").unwrap();
    let me = describe(&db, w, "boss@gmail.com".into()).unwrap().unwrap();
    let sealed = contracts::seal(w, &me, "Director", "2026-12-29 10:00:00 UTC", &pdf).unwrap();
    assert_ne!(sealed.before, sealed.after);
    assert!(Document::load_mem(&sealed.pdf).is_ok());
    let meta = contracts::Meta { to: "boss@gmail.com".into(), subject: "Supply agreement".into(), body: String::new(), signer_role: "Director".into(), consent: true };
    let id = contracts::record(&db, w, &me, meta, sealed).unwrap();
    assert!(contracts::open(&db, w, &me, &id).unwrap().starts_with(b"%PDF-"));
    assert!(db.execute("UPDATE contract_audit SET actor='x'", params![]).is_err());
    assert!(db.execute("DELETE FROM contract_audit", params![]).is_err());
}

#[test]
fn resend_signature_matches_the_published_example() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let secret = STANDARD.decode("MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw").unwrap();
    let (id, time, body) = ("msg_p5jXN8AQM9LWM0D4loKWxJek", "1614265330", br#"{"test": 2432232314}"#);
    let sig = "v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=";
    assert!(resend::signed(&secret, id, time, body, sig, 1614265330));
    assert!(!resend::signed(&secret, id, time, b"{}", sig, 1614265330));
    assert!(!resend::signed(&secret, id, time, body, sig, 1614269999));
}

#[test]
fn resend_mail_is_split_by_our_recipients() {
    let email = serde_json::json!({
        "id": "e1", "message_id": "<m@x>", "from": "jane@example.com",
        "headers": { "from": "\"Jane Doe\" <jane@example.com>" },
        "to": ["Ann <ann@mailroom.com.de>", "someone@else.com"], "cc": ["ann@mailroom.com.de"],
        "subject": "Hi", "text": "code 1", "html": null
    });
    let copies = resend::copies(&email, &["mailroom.com.de".to_string()]);
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].original_recipient, "ann@mailroom.com.de");
    assert_eq!((copies[0].from_full.email.as_str(), copies[0].from_full.name.as_str()), ("jane@example.com", "Jane Doe"));
}

#[test]
fn resend_mail_is_verified_only_by_a_dmarc_pass_for_the_shown_sender() {
    let passed = |dmarc: serde_json::Value, shown: &str| {
        let email = serde_json::json!({
            "id": "e1", "from": "jane@example.com", "headers": { "from": shown },
            "to": ["ann@mailroom.com.de"], "authentication": { "dmarc": dmarc }
        });
        resend::copies(&email, &["mailroom.com.de".to_string()])[0].passed
    };
    assert!(passed("pass".into(), "Jane <Jane@example.com>"));
    assert!(!passed("fail".into(), "jane@example.com"));
    assert!(!passed(serde_json::Value::Null, "jane@example.com"));
    assert!(!passed("pass".into(), "Boss <boss@bank.com>"));
}

#[test]
fn messages_change_only_as_allowed() {
    let c = Config::parse(&TOML.replace("[[workspace]]", "[[workspace]]\npersonal = true\nopen_signup = true")).unwrap();
    let w = c.by_host("acme.mail.example").unwrap();
    let db = test_db();
    let account = |email: &str| {
        let mailbox = personal::mailbox(&db, w, email).unwrap();
        Me { workspace: w.slug.clone(), email: email.into(), role: "Member", external: true, mailbox, personal: true, pending: false, mail: true, name: String::new() }
    };
    let (ann, bob, eve) = (account("ann@gmail.com"), account("bob@gmail.com"), account("eve@gmail.com"));
    let id = chat::create(&db, w, &ann, chat::NewGroup { name: String::new(), members: vec![bob.mailbox.clone()], broadcast: false }).unwrap();
    chat::post(&db, w, &ann, id, "hello").unwrap();
    let post = chat::list(&db, w, &ann).unwrap()[0].posts[0].id;
    assert!(chat::edit(&db, w, &bob, id, post, "no").is_err());
    assert!(chat::unsend(&db, w, &bob, id, post).is_err());
    assert!(chat::react(&db, w, &eve, id, post, "👍").is_err());
    chat::edit(&db, w, &ann, id, post, "hi").unwrap();
    chat::react(&db, w, &bob, id, post, "👍").unwrap();
    let seen = &chat::list(&db, w, &bob).unwrap()[0].posts[0];
    assert!(seen.edited && seen.body == "hi" && seen.reactions[0].mine && seen.reactions[0].count == 1);
    chat::unsend(&db, w, &ann, id, post).unwrap();
    // Members: a direct chat takes nobody new, and only the admin manages a group.
    assert!(chat::add_member(&db, w, &ann, id, &eve.mailbox).is_err());
    let team = chat::create(&db, w, &ann, chat::NewGroup { name: "Team".into(), members: vec![bob.mailbox.clone()], broadcast: false }).unwrap();
    assert!(chat::add_member(&db, w, &bob, team, &eve.mailbox).is_err());
    chat::add_member(&db, w, &ann, team, &eve.mailbox).unwrap();
    assert!(chat::remove_member(&db, w, &bob, team, &eve.mailbox).is_err());
    assert!(chat::disband(&db, w, &bob, team).is_err());
    chat::remove_member(&db, w, &ann, team, &ann.mailbox).unwrap();
    let heir = if bob.mailbox < eve.mailbox { &bob } else { &eve };
    chat::disband(&db, w, heir, team).unwrap();
    assert!(chat::list(&db, w, &bob).unwrap()[0].posts.is_empty());
}

#[test]
fn chat_management_follows_workspace_rank() {
    let toml = "[[workspace]]\nslug = \"biz\"\nname = \"Biz\"\nsign_in = \"gmail\"\nhosts = [\"127.0.0.1\"]\nowners = [\"boss@gmail.com\"]\n";
    let c = Config::parse(toml).unwrap();
    let w = c.by_host("127.0.0.1").unwrap();
    let db = test_db();
    let person = |email: &str, role: &'static str| Me { workspace: w.slug.clone(), email: email.into(), role, external: false, mailbox: email.into(), personal: false, pending: false, mail: true, name: String::new() };
    let (boss, ann) = (person("boss@gmail.com", "Owner"), person("ann@gmail.com", "Member"));
    let id = chat::create(&db, w, &ann, chat::NewGroup { name: "Staff".into(), members: vec![boss.mailbox.clone()], broadcast: false }).unwrap();
    // The creator can add, but cannot remove the owner or delete a group the owner is in.
    assert!(chat::remove_member(&db, w, &ann, id, &boss.mailbox).is_err());
    assert!(chat::disband(&db, w, &ann, id).is_err());
    chat::add_member(&db, w, &ann, id, "cat@gmail.com").unwrap();
    // The owner manages a group someone else created.
    let may = chat::access(&db, w, &boss, id).unwrap();
    assert!(may.add && may.delete && may.removable.contains(&ann.mailbox));
    chat::disband(&db, w, &boss, id).unwrap();
}

#[test]
fn a_mailroom_address_invites_the_google_account_behind_it() {
    let toml = "[[workspace]]\nslug = \"home\"\nhosts = [\"127.0.0.1\"]\ndomain = \"mailroom.com.de\"\nowners = [\"a@mailroom.com.de\"]\npersonal = true\nopen_signup = true\nallow_free_mail = true\n[[workspace]]\nslug = \"biz\"\nname = \"Biz\"\nsign_in = \"gmail\"\nhosts = []\nowners = [\"boss@gmail.com\"]\n";
    let c = Config::parse(toml).unwrap();
    let db = test_db();
    let home = c.by_host("127.0.0.1").unwrap();
    let biz = c.workspaces.iter().find(|w| w.slug == "biz").unwrap();
    let mailbox = personal::mailbox(&db, home, "hero@gmail.com").unwrap();
    assert_eq!(onboarding::sign_in_address(&db, &c, biz, mailbox).unwrap(), "hero@gmail.com");
    assert!(onboarding::sign_in_address(&db, &c, biz, "nobody@mailroom.com.de".into()).is_err());
    assert_eq!(onboarding::sign_in_address(&db, &c, biz, "x@gmail.com".into()).unwrap(), "x@gmail.com");
}

fn one_page_pdf() -> Vec<u8> {
    use lopdf::{dictionary, Document};
    let mut doc = Document::with_version("1.5");
    let pages = doc.new_object_id();
    let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages });
    doc.objects.insert(pages, dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()] }.into());
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", root);
    let mut pdf = Vec::new();
    doc.save_to(&mut pdf).unwrap();
    pdf
}

#[test]
fn two_party_contracts_are_signed_declined_sealed_and_checked() {
    let toml = "[[workspace]]\nslug = \"biz\"\nname = \"Biz\"\nsign_in = \"gmail\"\nhosts = [\"127.0.0.1\"]\nowners = [\"boss@gmail.com\"]\n";
    let c = Config::parse(toml).unwrap();
    let db = test_db();
    onboarding::setup(&db, &c).unwrap();
    let w = c.by_host("127.0.0.1").unwrap();
    for who in ["jane@gmail.com", "other@gmail.com"] {
        db.execute("INSERT INTO invites VALUES ('biz',$1,'Member')", params![who]).unwrap();
        db.execute("INSERT INTO memberships(company,email,role,status) VALUES ('biz',$1,'member','active')", params![who]).unwrap();
    }
    let person = |e: &str| describe(&db, w, e.into()).unwrap().unwrap();
    let (boss, jane, other) = (person("boss@gmail.com"), person("jane@gmail.com"), person("other@gmail.com"));
    let sig = |n: &str| agreements::Signature { full_name: n.into(), title: "Director".into(), consent: true };
    let pdf = one_page_pdf();
    let unticked = agreements::Signature { consent: false, ..sig("Boss") };
    assert!(agreements::create(&db, w, &boss, "jane@gmail.com", "NDA.pdf", unticked, &pdf).is_err());
    assert!(agreements::create(&db, w, &boss, "boss@gmail.com", "NDA.pdf", sig("Boss"), &pdf).is_err());
    assert!(agreements::create(&db, w, &boss, "stranger@gmail.com", "NDA.pdf", sig("Boss"), &pdf).is_err());
    let id = agreements::create(&db, w, &boss, "jane@gmail.com", "NDA.pdf", sig("Boss Owner"), &pdf).unwrap();
    assert!(id.starts_with("MR-") && id.ends_with("-0001"), "{id}");

    // Only the two parties, and only the co-signer signs.
    assert!(agreements::file(&db, w, &other, &id).is_err());
    assert!(agreements::sign(&db, w, &boss, &id, sig("Boss")).is_err());
    assert!(agreements::list(&db, w, &other).unwrap().is_empty());
    assert_eq!(agreements::file(&db, w, &jane, &id).unwrap(), pdf);
    agreements::file(&db, w, &jane, &id).unwrap();
    agreements::sign(&db, w, &jane, &id, sig("Jane Wanjirũ")).unwrap();
    assert!(agreements::sign(&db, w, &jane, &id, sig("Jane")).is_err());
    assert!(agreements::decline(&db, w, &jane, &id, "late").is_err());

    let (a, b) = (agreements::file(&db, w, &boss, &id).unwrap(), agreements::file(&db, w, &jane, &id).unwrap());
    assert_eq!(a, b);
    assert!(lopdf::Document::load_mem(&a).unwrap().get_pages().len() >= 2);
    if let Ok(path) = std::env::var("KEEP_PDF") {
        std::fs::write(path, &a).unwrap();
    }
    // The mail attachment route serves the same bytes.
    assert_eq!(contracts::open(&db, w, &jane, &id).unwrap(), a);
    let listed = &agreements::list(&db, w, &boss).unwrap()[0];
    let actions: Vec<_> = listed.audit.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(actions, ["created", "signed", "sent", "viewed", "signed", "sealed"]);

    let sha = |d: &[u8]| Sha256::digest(d).iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(agreements::check(&db, w, &boss, &sha(&a)).unwrap().result, "sealed");
    assert_eq!(agreements::check(&db, w, &boss, &sha(&pdf)).unwrap().result, "original");
    let mut tampered = a.clone();
    tampered.push(b' ');
    assert_eq!(agreements::check(&db, w, &boss, &sha(&tampered)).unwrap().result, "none");

    let second = agreements::create(&db, w, &boss, "jane@gmail.com", "SOW.pdf", sig("Boss"), &pdf).unwrap();
    assert!(agreements::decline(&db, w, &jane, &second, "   ").is_err());
    agreements::decline(&db, w, &jane, &second, "Wrong rate").unwrap();
    assert!(agreements::sign(&db, w, &jane, &second, sig("Jane")).is_err());
    let told = db.one("SELECT COUNT(*) FROM threads WHERE recipient='boss@gmail.com' AND body LIKE '%Wrong rate%'", params![]).unwrap();
    assert_eq!(told, 1);

    // The certificate names the check each signer really passed.
    let third = agreements::create(&db, w, &boss, "jane@gmail.com", "Offer.pdf", sig("Boss"), &pdf).unwrap();
    db.execute("UPDATE agreements SET c_method='email_code' WHERE workspace='biz' AND id=$1", params![third]).unwrap();
    agreements::sign(&db, w, &jane, &third, sig("Jane")).unwrap();
    let sealed = agreements::file(&db, w, &boss, &third).unwrap();
    let has = |d: &[u8], t: &str| d.windows(t.len()).any(|x| x == t.as_bytes());
    assert!(has(&sealed, "Email code: access to this address confirmed"));
    assert!(has(&sealed, "Google OAuth: account confirmed"));
    assert!(!has(&a, "Email code:"));

    // An outside signer gets a link. Only its hash is stored, and a new one replaces it.
    let server = "https://example.test/w/biz";
    let out = |to: &str| agreements::create_outside(&db, w, &boss, to, "Reservation.pdf", sig("Boss"), &pdf, server);
    assert!(out("jane@gmail.com").is_err());
    assert!(out("boss@gmail.com").is_err());
    assert!(out("not an address").is_err());
    let token = |body: &str| body.split("/s/").nth(1).unwrap().split_whitespace().next().unwrap().to_string();
    let mail = out("Client@Gmail.com").unwrap();
    assert_eq!(mail.to, "client@gmail.com");
    let first = token(&mail.body);
    assert!(agreements::link_is_open(&db, &first).unwrap());
    assert_eq!(db.one("SELECT COUNT(*) FROM signing_links WHERE token_hash=$1", params![first]).unwrap(), 0);
    assert!(agreements::link(&db, w, &jane, &mail.id, server).is_err());
    let second = token(&agreements::link(&db, w, &boss, &mail.id, server).unwrap().body);
    assert!(!agreements::link_is_open(&db, &first).unwrap());
    assert!(agreements::link_is_open(&db, &second).unwrap());
    db.execute("UPDATE signing_links SET expires=0 WHERE agreement_id=$1", params![mail.id]).unwrap();
    assert!(!agreements::link_is_open(&db, &second).unwrap());
    let listed = agreements::list(&db, w, &boss).unwrap();
    assert_eq!(listed[0].cosigner.role, "Outside signer");
    assert!(agreements::link(&db, w, &boss, &third, server).is_err());
    // Even if the client later joins, an outside signature can't be given from the app.
    db.execute("INSERT INTO invites VALUES ('biz','client@gmail.com','Member')", params![]).unwrap();
    db.execute("INSERT INTO memberships(company,email,role,status) VALUES ('biz','client@gmail.com','member','active')", params![]).unwrap();
    assert!(agreements::member_may_sign(&db, w, &person("client@gmail.com"), &mail.id).is_err());
}

#[test]
fn release_news_signups() {
    let db = test_db();
    subscribe::add(&db, "Jane@Example.com").unwrap();
    subscribe::add(&db, "jane@example.com").unwrap();
    assert!(subscribe::add(&db, "nonsense").is_err());
    assert_eq!(db.one("SELECT COUNT(*) FROM subscribers", params![]).unwrap(), 1);
    for i in 1..subscribe::PER_DAY {
        subscribe::add(&db, &format!("p{i}@example.com")).unwrap();
    }
    assert!(subscribe::add(&db, "late@example.com").is_err());
}

#[test]
fn paystack_pays_once_and_only_the_exact_amount() {
    let body = br#"{"event":"charge.success"}"#;
    assert!(crate::billing::signed("sk_test_x", body, "0c7751ea46d74ce3674daa4790ccf515295591b686c5fee1173520ccd76141003efd5071190fc7c1a1736cebae4220285bff18629d768fbe72775070eb2778a8"));
    assert!(!crate::billing::signed("sk_test_y", body, "0c7751ea46d74ce3674daa4790ccf515295591b686c5fee1173520ccd76141003efd5071190fc7c1a1736cebae4220285bff18629d768fbe72775070eb2778a8"));
    let db = test_db();
    db.execute("INSERT INTO payments(reference, company, months, amount, created) VALUES ('r1','acme',1,50000,0), ('r2','acme',12,600000,0)", params![]).unwrap();
    let event = |reference: &str, amount: i64| serde_json::json!({ "event": "charge.success", "data": { "status": "success", "currency": "KES", "reference": reference, "amount": amount } });
    assert!(!crate::billing::apply(&db, &event("r1", 100), 1_000).unwrap());
    assert!(!crate::billing::apply(&db, &event("unknown", 50000), 1_000).unwrap());
    assert!(crate::billing::apply(&db, &event("r1", 50000), 1_000).unwrap());
    assert!(!crate::billing::apply(&db, &event("r1", 50000), 2_000).unwrap());
    // A second purchase adds to the time already paid.
    assert!(crate::billing::apply(&db, &event("r2", 600000), 2_000).unwrap());
    assert_eq!(db.one("SELECT paid_until FROM billing WHERE company='acme'", params![]).unwrap(), 1_000 + 2_592_000 + 31_536_000);
}

#[test]
fn report_choices_are_allowlisted_and_kept_per_quarter() {
    use crate::reports::{check, load, save, Choice};
    let pick = |template: &str, metric: &str, to: &str| Choice { template: template.into(), metrics: vec![metric.into()], recipient: to.into() };
    assert!(check(&pick("video", "messages_sent", "a@b.co")).is_err());
    assert!(check(&pick("bar_race", "sessions", "a@b.co")).is_err());
    assert!(check(&pick("bar_race", "messages_sent", "a@b.co,c@d.co")).is_err());
    let good = check(&pick("bar_race", "messages_sent", " Boss@Acme.co.ke ")).ok().unwrap();
    assert_eq!(good.recipient, "boss@acme.co.ke");
    let db = test_db();
    // 31 March 2027 23:59:59 in Nairobi, then one second later.
    let last = 1_806_526_799;
    save(&db, "acme", "amina@acme.co.ke", &good, last).unwrap();
    let q1 = load(&db, "acme", last).unwrap();
    assert_eq!((q1.period.as_str(), q1.closes_at), ("2027-Q1", last + 1));
    assert!(q1.choice.is_some());
    let q2 = load(&db, "acme", last + 1).unwrap();
    assert_eq!(q2.period, "2027-Q2");
    assert!(q2.choice.is_none());
    assert!(load(&db, "beta", last).unwrap().choice.is_none());
}

#[test]
fn a_closed_quarter_is_frozen_once() {
    use crate::reports::{freeze, render, save, Choice};
    let db = test_db();
    db.execute("INSERT INTO companies VALUES ('acme','Acme </script>')", params![]).unwrap();
    let choice = Choice { template: "bar_race".into(), metrics: vec!["messages_sent".into()], recipient: "a@b.co".into() };
    let last = 1_806_526_799;
    save(&db, "acme", "a@b.co", &choice, last).unwrap();
    let send = |at: i64| { db.execute("INSERT INTO sent(workspace, owner, recipient, subject, body, at) VALUES ('acme','a','b','s','t',$1)", params![at]).unwrap(); };
    send(last);
    send(last + 1);
    freeze(&db, last).unwrap();
    assert_eq!(db.one("SELECT count(*) FROM report_snapshots", params![]).unwrap(), 0);
    freeze(&db, last + 1).unwrap();
    send(last);
    freeze(&db, last + 2).unwrap();
    let data = db.find("SELECT data FROM report_snapshots", params![], |r| r.get::<String>(0)).unwrap().unwrap();
    assert!(data.contains("[0,0,1]"), "{data}");
    assert!(!render("bar_race", &data).contains("Acme </script>"));
}
