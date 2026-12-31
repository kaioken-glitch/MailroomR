pub struct Mail {
    /// The server's ID. Marks are kept by ID so that new mail can't shift them.
    pub id: i64,
    pub company: String,
    pub verified: bool,
    pub from: String,
    pub subject: String,
    pub body: String,
    pub time: String,
    pub unread: bool,
    pub contract: String,
}

/// The name to show for a sender. Outside mail usually carries one; company mail only has
/// the address, so the name is made from the part before the @.
pub fn person(from: &str) -> String {
    let Some((local, _)) = from.split_once('@') else { return from.to_string() };
    let words = local.split(['.', '_', '-']).filter(|w| !w.is_empty()).map(|w| {
        let mut c = w.chars();
        c.next().map(|first| first.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
    });
    let name = words.collect::<Vec<_>>().join(" ");
    if name.is_empty() { from.to_string() } else { name }
}

/// Whether the address is on the same company domain as the signed-in mailbox.
pub fn internal(address: &str, mailbox: &str) -> bool {
    // Anyone can get an address at these, so sharing one says nothing about the company.
    const PUBLIC: [&str; 6] = ["gmail.com", "googlemail.com", "yahoo.com", "outlook.com", "hotmail.com", "icloud.com"];
    match (address.rsplit_once('@'), mailbox.rsplit_once('@')) {
        (Some((_, a)), Some((_, b))) => a.eq_ignore_ascii_case(b) && !PUBLIC.iter().any(|p| a.eq_ignore_ascii_case(p)),
        _ => false,
    }
}

/// "2026-12-27 18:10 UTC" as "27 Dec 18:10", for narrow lists.
pub fn short_time(time: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = time.get(5..7).and_then(|m| m.parse::<usize>().ok()).and_then(|m| MONTHS.get(m.checked_sub(1)?));
    match (month, time.get(8..10), time.get(11..16)) {
        (Some(month), Some(day), Some(clock)) => format!("{} {month} {clock}", day.trim_start_matches('0')),
        _ => time.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn senders_are_named_and_company_mail_is_internal() {
        assert_eq!(person("jane.doe@acme.co.ke"), "Jane Doe");
        assert_eq!(person("Emma Collins"), "Emma Collins");
        assert!(internal("a@x.de", "b@X.de") && !internal("a@y.de", "b@x.de") && !internal("a@x.de", ""));
        assert!(!internal("a@gmail.com", "b@Gmail.com"));
        assert_eq!(short_time("2026-12-07 18:10 UTC"), "7 Dec 18:10");
    }
}

pub const EVENTS: [&str; 5] = [
    "Mentions",
    "Replies",
    "Direct messages",
    "Assigned to you",
    "Due tomorrow",
];

pub const CHANNELS: [&str; 4] = ["Email", "Push", "Slack", "In-app"];