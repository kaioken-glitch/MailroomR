pub struct Mail {
    pub company: &'static str,
    pub verified: bool,
    pub from: &'static str,
    pub subject: &'static str,
    pub body: &'static str,
    pub time: &'static str,
    pub unread: bool,
}

/// Placeholder data.
pub fn sample() -> Vec<Mail> {
    let m = |from, company, verified, subject, body, time, unread| Mail { company, verified, from, subject, body, time, unread };
    vec![
        m("Emma Collins", "Brightwave", true, "CSV export times out on large projects", "Our CSV export stops at 80% with “Something went wrong”. The project has 62,000 highlights.\n\nCan we get the file before our 3 PM presentation?", "4m", false),
        m("Marcus Johnson", "Northwind", true, "Charged twice for November", "I see two charges for November.", "12m", true),
        m("Olivia Bennett", "Harborline", true, "SAML login loops back to the sign in page", "SAML login loops back to the sign in page.", "26m", true),
        m("Ryan Sullivan", "Halden", true, "Adding 12 seats mid-cycle", "Can we add 12 seats mid-cycle?", "48m", false),
        m("Chloe Nguyen", "Fieldwork", false, "iOS app keeps signing me out", "The iOS app keeps signing me out.", "1h", true),
        m("Ava Mitchell", "Northwind", true, "Shared tag libraries across projects", "Can tag libraries be shared across projects?", "2h", false),
        m("Daniel Kim", "Fieldwork", false, "Webhook signature mismatch after key rotation", "Signatures fail since we rotated the key.", "2h", true),
        m("Liam Carter", "Halden", true, "Invoice copy for October", "Invoice copy for October.", "3h", false),
        m("Grace Wanjiru", "Harborline", true, "Audit log export", "Audit log export.", "4h", false),
        m("Noah Patel", "Brightwave", true, "Changing our billing contact", "Changing our billing contact.", "5h", false),
        m("Zara Ahmed", "Northwind", true, "New teammate cannot accept invite", "New teammate cannot accept invite.", "1d", false),
        m("Kevin Otieno", "Halden", true, "Dark mode on shared reports", "Dark mode on shared reports.", "1d", false),
    ]
}

pub const EVENTS: [&str; 5] = ["Mentions", "Replies", "Direct messages", "Assigned to you", "Due tomorrow"];
pub const CHANNELS: [&str; 4] = ["Email", "Push", "Slack", "In-app"];
pub const MEMBERS: [(&str, &str); 3] = [("Amina Otieno", "Owner"), ("Brian Mwangi", "Admin"), ("Cynthia Njeri", "Member")];
