//! Several signed-in accounts at once. The open one lives in `App`; the others are parked here.
//! `session` saves their sign-ins between launches.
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
    pub personal: bool,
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
    company_name: String,
    contract: crate::contract::Draft,
    agreements: crate::agreements::State,
    report: crate::report::State,
    billing: crate::billing::State,
    pending: Vec<api::Invite>,
    joining: Option<crate::ui::screens::onboarding::Join>,
}

fn label(personal: bool, workspace: &str, mailbox: &str) -> String {
    let place = if personal || workspace.is_empty() { "Personal" } else { workspace };
    format!("{place} \u{b7} {mailbox}")
}

impl App {
    /// The open account's line in the switcher.
    pub fn open_label(&self) -> String {
        label(self.personal, &self.workspace, &self.mailbox)
    }
}

impl Account {
    /// The line shown in the account switcher.
    pub fn label(&self) -> String {
        label(self.personal, &self.workspace, &self.mailbox)
    }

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
            contract: t.contract,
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
        swap(&mut self.company_name, &mut a.company_name);
        swap(&mut self.contract, &mut a.contract);
        swap(&mut self.agreements, &mut a.agreements);
        swap(&mut self.report, &mut a.report);
        swap(&mut self.billing, &mut a.billing);
        swap(&mut self.pending, &mut a.pending);
        swap(&mut self.chat, &mut a.chat);
        swap(&mut self.joining, &mut a.joining);
    }

    fn clear_status(&mut self) {
        self.menu = false;
        self.switching = None;
        self.agreements.close();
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
        // Cleared when the reply for this workspace arrives.
        self.switching = self.token.is_some().then(std::time::Instant::now);
        match &self.token {
            Some(t) if !self.personal && self.my_role == "Owner" => {
                iced::Task::batch([both(&self.server, t), crate::report::load(self.server.clone(), t.clone(), false)])
            }
            Some(t) => both(&self.server, t),
            None => iced::Task::none(),
        }
    }

    /// Parks a signed-in account for each company that came with the personal sign-in `key`.
    pub fn add_companies(&mut self, key: &str, list: Vec<api::Opened>) {
        let personal = if self.token.as_deref() == Some(key) {
            Some(&self.server)
        } else {
            self.accounts.iter().find(|a| a.token.as_deref() == Some(key)).map(|a| &a.server)
        };
        // Signed out before the list arrived.
        let Some(base) = personal.map(|s| api::base(s).to_string()) else { return };
        for company in list {
            let server = api::at(&base, &company.me.workspace);
            if (self.token.is_some() && self.server == server && self.mailbox == company.me.mailbox)
                || self.accounts.iter().any(|a| a.server == server && a.mailbox == company.me.mailbox)
            {
                continue;
            }
            self.push(server, company.token, company.me, company.name);
        }
    }

    /// Parks a restored sign-in, unless that account is already open.
    pub fn park(&mut self, server: String, token: String, me: api::Me) {
        if (self.token.is_some() && self.server == server && self.mailbox == me.mailbox) || self.accounts.iter().any(|a| a.server == server && a.mailbox == me.mailbox) {
            return;
        }
        let name = if me.name.is_empty() { me.workspace.clone() } else { me.name.clone() };
        self.push(server, token, me, name);
    }

    fn push(&mut self, server: String, token: String, me: api::Me, name: String) {
        self.accounts.push(Account {
            token: Some(token),
            server,
            mailbox: me.mailbox,
            email: me.email,
            workspace: if me.personal { me.workspace } else { name.clone() },
            company_name: if me.personal { me.name } else { name },
            my_role: me.role,
            personal: me.personal,
            mail_on: me.mail,
            joining: me.pending.then(Default::default),
            folder: "Inbox",
            ..Default::default()
        });
    }

    /// Asks every signed-in account whether a workspace is waiting for it.
    pub fn check_invitations(&self) -> iced::Task<Message> {
        let current = self.token.iter().map(|t| (self.server.clone(), t.clone()));
        let parked = self.accounts.iter().filter_map(|a| a.token.clone().map(|t| (a.server.clone(), t)));
        iced::Task::batch(current.chain(parked).map(|(server, token)| {
            let key = token.clone();
            iced::Task::perform(api::invitations(server, token), move |r| Message::Waiting(key.clone(), r))
        }))
    }

    /// Opens the invited workspace using the sign-in that was invited.
    pub fn join_invitation(&self) -> iced::Task<Message> {
        let Some((key, _)) = self.invited.clone() else { return iced::Task::none() };
        let server = if self.token.as_ref() == Some(&key) {
            Some(self.server.clone())
        } else {
            self.accounts.iter().find(|a| a.token.as_ref() == Some(&key)).map(|a| a.server.clone())
        };
        let Some(server) = server else { return iced::Task::none() };
        iced::Task::perform(api::workspaces(server, key.clone()), move |r| Message::Invited(key.clone(), r))
    }

    /// Shows the first workspace still waiting to be accepted.
    pub fn show_invitation(&mut self) -> iced::Task<Message> {
        match self.accounts.iter().position(|a| a.joining.is_some()) {
            Some(i) => self.switch_to(i),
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
    fn companies_join_the_switcher_once_and_only_while_signed_in() {
        let list = || vec![api::Opened {
            name: "Test Company".into(),
            token: "c".into(),
            me: api::Me { email: "a@g.com".into(), mailbox: "a@g.com".into(), personal: false, name: "Test Company".into(), workspace: "testco".into(), role: "Owner".into(), pending: false, mail: false },
        }];
        let mut app = App::new();
        app.server = "https://x.de".into();
        app.token = Some("p".into());
        app.mailbox = "a@in.x.de".into();
        app.add_companies("gone", list());
        assert!(app.accounts.is_empty());
        app.add_companies("p", list());
        app.add_companies("p", list());
        assert_eq!(app.accounts.len(), 1);
        assert_eq!(app.accounts[0].label(), "Test Company \u{b7} a@g.com");
        let _ = app.switch_to(0);
        assert_eq!((app.server.as_str(), app.token.as_deref()), ("https://x.de/w/testco", Some("c")));
        assert_eq!(app.accounts.len(), 1);
    }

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
