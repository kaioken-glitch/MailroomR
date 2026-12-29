//! Several signed-in accounts at once. The open one lives in `App`; the others are parked here.
//! Sessions are kept in memory only, so closing the app signs every account out.
use crate::{api, domain, App, Message, Screen};
use iced::widget::text_editor;
use std::collections::HashSet;
use std::mem::swap;
use std::time::Duration;

/// How often every account is checked for new mail.
const POLL: Duration = Duration::from_secs(20);

#[derive(Default)]
pub struct Account {
    pub token: Option<String>,
    pub mailbox: String,
    pub server: String,
    pub mail: Vec<domain::Mail>,
    /// Messages opened on this PC.
    pub read: HashSet<i64>,
    pub resolved: Vec<i64>,
    email: String,
    workspace: String,
    my_role: String,
    personal: bool,
    folder: &'static str,
    selected: usize,
    mine: Vec<i64>,
    snoozed: Vec<i64>,
    notes: Vec<(i64, String)>,
    to: String,
    subject: String,
    body: text_editor::Content,
    reply: String,
    pub outbox: Vec<api::Thread>,
    chat: crate::chat::State,
    sent_open: Option<crate::Key>,
    marks: std::collections::HashMap<crate::Key, crate::Mark>,
    mail_on: bool,
    pending: Vec<api::Invite>,
    joining: Option<crate::ui::screens::onboarding::Join>,
}

impl Account {
    pub fn unread(&self) -> usize {
        self.mail.iter().filter(|m| m.unread && !self.resolved.contains(&m.id)).count()
    }

    /// A message was sent from this account while it was parked.
    pub fn sent_while_away(&mut self, reply: bool) {
        if reply {
            self.reply.clear();
        } else {
            self.to.clear();
            self.subject.clear();
            self.body = text_editor::Content::new();
        }
    }
}

pub fn messages(list: Vec<api::Thread>, read: &HashSet<i64>) -> Vec<domain::Mail> {
    list.into_iter()
        .map(|t| domain::Mail {
            unread: t.unread && !read.contains(&t.id),
            id: t.id,
            from: t.from,
            company: t.company,
            subject: t.subject,
            body: t.body,
            time: t.time,
            verified: t.verified,
        })
        .collect()
}

pub fn fetch(server: &str, token: &str) -> iced::Task<Message> {
    let key = token.to_string();
    iced::Task::perform(api::threads(server.to_string(), key.clone()), move |r| Message::Threads(key.clone(), r))
}

/// Received and sent mail, which together make the conversations.
pub fn both(server: &str, token: &str) -> iced::Task<Message> {
    let key = token.to_string();
    let sent = iced::Task::perform(api::sent(server.to_string(), key.clone()), move |r| Message::Outbox(key.clone(), r));
    iced::Task::batch([fetch(server, token), sent])
}

/// Waits off the UI threads, then asks for another check.
pub fn wait() -> iced::Task<Message> {
    let (done, wait) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        std::thread::sleep(POLL);
        let _ = done.send(());
    });
    iced::Task::perform(wait, |_| Message::Poll)
}

impl App {
    /// Trades the open account's state with a parked one.
    fn exchange(&mut self, a: &mut Account) {
        swap(&mut self.token, &mut a.token);
        swap(&mut self.mailbox, &mut a.mailbox);
        swap(&mut self.server, &mut a.server);
        swap(&mut self.mail, &mut a.mail);
        swap(&mut self.read, &mut a.read);
        swap(&mut self.resolved, &mut a.resolved);
        swap(&mut self.email, &mut a.email);
        swap(&mut self.workspace, &mut a.workspace);
        swap(&mut self.my_role, &mut a.my_role);
        swap(&mut self.personal, &mut a.personal);
        swap(&mut self.folder, &mut a.folder);
        swap(&mut self.selected, &mut a.selected);
        swap(&mut self.mine, &mut a.mine);
        swap(&mut self.snoozed, &mut a.snoozed);
        swap(&mut self.notes, &mut a.notes);
        swap(&mut self.to, &mut a.to);
        swap(&mut self.subject, &mut a.subject);
        swap(&mut self.body, &mut a.body);
        swap(&mut self.reply, &mut a.reply);
        swap(&mut self.outbox, &mut a.outbox);
        swap(&mut self.sent_open, &mut a.sent_open);
        swap(&mut self.marks, &mut a.marks);
        swap(&mut self.mail_on, &mut a.mail_on);
        swap(&mut self.pending, &mut a.pending);
        swap(&mut self.chat, &mut a.chat);
        swap(&mut self.joining, &mut a.joining);
    }

    fn clear_status(&mut self) {
        self.menu = false;
        self.sending = false;
        self.send_note.clear();
        self.load_error.clear();
        self.invite_note.clear();
        self.note_auth.clear();
        self.code.clear();
        self.search.clear();
        self.invite.clear();
    }

    /// Opens parked account `i` and parks the current one, if it is signed in.
    pub fn switch_to(&mut self, i: usize) -> iced::Task<Message> {
        if i >= self.accounts.len() {
            return iced::Task::none();
        }
        let mut other = self.accounts.remove(i);
        self.exchange(&mut other);
        if other.token.is_some() {
            self.accounts.push(other);
        }
        self.clear_status();
        self.screen = Screen::Support;
        // A reply may have been dropped while this account was parked.
        if let Some(join) = &mut self.joining {
            join.busy = false;
            return self.load_invitation();
        }
        match &self.token {
            Some(t) => both(&self.server, t),
            None => iced::Task::none(),
        }
    }

    /// Parks the current account and shows the sign-in page.
    pub fn add_account(&mut self) {
        if self.token.is_none() {
            return;
        }
        let server = self.server.clone();
        let mut parked = Account { folder: "Inbox", ..Default::default() };
        self.exchange(&mut parked);
        self.accounts.push(parked);
        self.server = server;
        self.clear_status();
        self.screen = Screen::SignIn;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_never_share_state() {
        let mut app = App::new();
        app.token = Some("a".into());
        app.mailbox = "a@x.de".into();
        app.reply = "from a".into();
        app.resolved = vec![1];
        app.sent_open = Some((true, 7));
        app.mail_on = false;
        app.add_account();
        assert!(app.token.is_none() && app.reply.is_empty() && app.resolved.is_empty());
        app.token = Some("b".into());
        app.mailbox = "b@x.de".into();
        let _ = app.switch_to(0);
        assert_eq!((app.mailbox.as_str(), app.reply.as_str(), app.resolved.len()), ("a@x.de", "from a", 1));
        assert_eq!((app.sent_open, app.mail_on), (Some((true, 7)), false));
        assert_eq!(app.accounts.len(), 1);
        assert_eq!(app.accounts[0].mailbox, "b@x.de");
    }
}
