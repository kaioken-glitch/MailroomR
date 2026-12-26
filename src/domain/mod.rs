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
}

pub const EVENTS: [&str; 5] = [
    "Mentions",
    "Replies",
    "Direct messages",
    "Assigned to you",
    "Due tomorrow",
];

pub const CHANNELS: [&str; 4] = ["Email", "Push", "Slack", "In-app"];