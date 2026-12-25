pub struct Mail {
    pub company: &'static str,
    pub verified: bool,
    pub from: &'static str,
    pub subject: &'static str,
    pub body: &'static str,
    pub time: &'static str,
    pub unread: bool,
}

pub const EVENTS: [&str; 5] = [
    "Mentions",
    "Replies",
    "Direct messages",
    "Assigned to you",
    "Due tomorrow",
];

pub const CHANNELS: [&str; 4] = ["Email", "Push", "Slack", "In-app"];