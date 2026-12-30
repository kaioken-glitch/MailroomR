//! Link extraction and classification. Pure functions: this crate NEVER makes a
//! network request, so it cannot consume one-time tokens or be used for SSRF.
use std::collections::HashSet;
use url::{Host, Url};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk { Low, Caution, Danger, Blocked }

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub label: String,
    /// Exactly what gets opened. Query and fragment tokens are never stripped.
    /// Empty when blocked, so the client has nothing to open.
    pub url: String,
    pub domain: String,
    pub is_setup_link: bool,
    /// The link host is on our list. Says nothing about who sent the email.
    pub trusted_domain: bool,
    pub risk_level: Risk,
    pub reasons: Vec<String>,
}

const SETUP: &[&str] = &["verify", "verification", "confirm", "activate", "magic", "reset",
    "invite", "set up", "setup", "set-password", "sign in", "sign-in", "signin", "log in"];

fn under(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// A host named in the visible text, e.g. "paypal.com" or "https://paypal.com/x".
fn shown_host(label: &str) -> Option<String> {
    label.split_whitespace().find_map(|w| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric() && c != '/');
        if !w.contains('.') || w.contains('@') { return None; }
        let full = if w.contains("://") { w.to_string() } else { format!("https://{w}") };
        let host = Url::parse(&full).ok()?.host_str()?.to_string();
        let tld = host.rsplit('.').next()?;
        (tld.len() >= 2 && (tld.chars().all(|c| c.is_ascii_alphabetic()) || tld.starts_with("xn--")))
            .then_some(host)
    })
}

pub fn classify(href: &str, label: &str, trusted: &[&str]) -> Option<Link> {
    let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut link = Link { label, url: String::new(), domain: String::new(),
        is_setup_link: false, trusted_domain: false, risk_level: Risk::Low, reasons: vec![] };
    // Relative URLs and fragments fail to parse: an email has no safe base URL.
    let url = Url::parse(href.trim()).ok()?;
    match url.scheme() {
        "http" | "https" => {}
        "mailto" => { link.url = url.into(); return Some(link); }
        s => {
            link.risk_level = Risk::Blocked;
            link.reasons.push(format!("blocked scheme: {s}"));
            return Some(link);
        }
    }
    let host = url.host()?;
    let domain = url.host_str()?.trim_end_matches('.').to_string();
    let mut flag = |risk: Risk, why: &str| {
        link.risk_level = link.risk_level.max(risk);
        link.reasons.push(why.into());
    };
    if !matches!(host, Host::Domain(_)) { flag(Risk::Danger, "raw IP address"); }
    if !url.username().is_empty() || url.password().is_some() {
        flag(Risk::Danger, "username hidden in URL");
    }
    if domain.split('.').any(|p| p.starts_with("xn--")) {
        flag(Risk::Danger, "international characters (possible lookalike)");
    }
    if let Some(shown) = shown_host(&link.label) {
        if !under(&domain, shown.trim_start_matches("www.")) {
            flag(Risk::Danger, "visible text names a different domain");
        }
    }
    if url.scheme() == "http" { flag(Risk::Caution, "not encrypted (http)"); }
    link.trusted_domain = trusted.iter().any(|d| under(&domain, d));
    if !link.trusted_domain { flag(Risk::Caution, "external domain"); }

    let hay = format!("{} {}", link.label, url.path()).to_lowercase();
    link.is_setup_link = !hay.contains("unsubscribe") && SETUP.iter().any(|k| hay.contains(k));
    link.domain = domain;
    link.url = url.into();
    Some(link)
}

fn find_otp(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines.iter().enumerate().find_map(|(i, line)| {
        let context = format!("{} {line}", if i > 0 { lines[i - 1] } else { "" }).to_lowercase();
        if !["code", "otp", "passcode"].iter().any(|k| context.contains(k)) { return None; }
        line.split_whitespace()
            .map(|w| w.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
            .find(|w| (4..=8).contains(&w.len()) && w.chars().all(|c| c.is_ascii_digit())
                && !(w.len() == 4 && w.starts_with("20"))) // skip years
            .map(String::from)
    })
}

/// Images and open-tracking pixels are not links a reader would follow.
fn is_asset(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp", "/wf/open"].iter().any(|end| path.ends_with(end))
}

fn is_web(word: &str) -> bool {
    word.starts_with("http://") || word.starts_with("https://")
}

/// Splits a stored body into readable text (no URLs) and its links.
pub fn from_body(body: &str, trusted: &[&str]) -> (String, Vec<Link>) {
    let (mut shown, mut kept, mut bare): (Vec<String>, Vec<Link>, Vec<Link>) = (vec![], vec![], vec![]);
    for line in body.lines() {
        // "Label <url>" is how the server keeps HTML links.
        let html = line.trim().strip_suffix('>').and_then(|l| l.rsplit_once('<')).filter(|(_, u)| is_web(u));
        if let Some((label, url)) = html {
            if !is_asset(url) {
                kept.extend(classify(url, label, trusted));
            }
            continue;
        }
        let (mut words, mut urls) = (vec![], vec![]);
        for word in line.split_whitespace() {
            if !word.contains("http://") && !word.contains("https://") {
                words.push(word);
                continue;
            }
            // Plain-text mail writes "[image-url]link-url" with no space between.
            for part in word.split(['<', '>', '(', ')', '[', ']', '"']) {
                let part = part.trim_end_matches(['.', ',']);
                if is_web(part) && !is_asset(part) {
                    urls.push(part);
                }
            }
        }
        let had_url = line.contains("http://") || line.contains("https://");
        let rest = words.join(" ");
        // Name a bare link after the words beside it, or the short line above it.
        let near = if rest.is_empty() { shown.iter().rev().find(|l| !l.is_empty()).cloned().unwrap_or_default() } else { rest.clone() };
        for url in urls {
            if let Some(mut link) = classify(url, "", trusted) {
                if near.chars().count() <= 40 {
                    let low = near.to_lowercase();
                    link.is_setup_link |= !low.contains("unsubscribe") && SETUP.iter().any(|k| low.contains(k));
                    link.label = near.clone();
                }
                bare.push(link);
            }
        }
        let blank_again = rest.is_empty() && shown.last().is_none_or(|l| l.is_empty());
        if !(had_url && rest.is_empty()) && !blank_again {
            shown.push(if had_url { rest } else { line.to_string() });
        }
    }
    // HTML links first, so a URL keeps its real label and any mismatch warning.
    kept.append(&mut bare);
    let mut seen = HashSet::new();
    kept.retain(|l| seen.insert(l.url.clone()));
    (shown.join("\n").trim().to_string(), kept)
}

pub fn otp(body: &str) -> Option<String> { find_otp(body) }

#[cfg(test)]
mod tests {
    use super::*;
    const OURS: &[&str] = &["mailroom.com.de"];
    fn one(href: &str, label: &str) -> Link { classify(href, label, OURS).unwrap() }

    #[test]
    fn keeps_token_and_flags_setup() {
        let u = "https://mailroom.com.de/verify?token=a%2Bb&x=1#f";
        let l = one(u, "Verify account");
        assert_eq!((l.url.as_str(), l.is_setup_link, l.risk_level), (u, true, Risk::Low));
    }
    #[test]
    fn catches_tricks() {
        assert_eq!(one("javascript:alert(1)", "x").risk_level, Risk::Blocked);
        assert_eq!(one("data:text/html,hi", "x").url, "");
        for (h, label) in [("https://evil.example/", "mailroom.com.de"),
            ("https://mailroom.com.de@evil.example/", "Open"),
            ("https://m\u{430}ilroom.com.de/", "Open"), ("http://127.1/", "Open")] {
            assert_eq!(one(h, label).risk_level, Risk::Danger, "{h}");
        }
        assert!(!one("https://evilmailroom.com.de/", "Open").trusted_domain);
    }
    #[test]
    fn reads_stored_body() {
        let (text, links) = from_body("Your code is\n482913\nhttps://mailroom.com.de/a?t=1\nActivate <https://mailroom.com.de/a?t=1>", OURS);
        assert_eq!((links.len(), links[0].label.as_str()), (1, "Activate"));
        assert!(!text.contains("Activate"));
        assert_eq!(otp(&text).as_deref(), Some("482913"));
    }
    #[test]
    fn hides_urls_and_images() {
        let body = "Sign in\n[https://x.example/a.png]https://x.example/click?u=1\n\n\nBye\n[https://x.example/wf/open?u=2]";
        let (text, links) = from_body(body, OURS);
        assert_eq!(text, "Sign in\n\nBye");
        assert_eq!(links.len(), 1);
        assert!(links[0].is_setup_link);
    }
}
