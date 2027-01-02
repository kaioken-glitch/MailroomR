//! Staying signed in, and the optional PIN lock.
//! Session tokens and the PIN's salted hash live in the operating system's credential store, never in a file.
//! The PIN only hides the window. It does not encrypt anything.
use crate::{accounts, api, App, Message, Screen};
use iced::Task;
use sha2::{Digest, Sha256};
use std::time::{Duration, SystemTime};

const IDLE: Duration = Duration::from_secs(10 * 60);
const TRIES: u32 = 5;
/// Long enough for a sleeping free server to wake.
const PATIENCE: Duration = Duration::from_secs(60);

fn retry_soon() -> Task<Message> {
    let (done, wait) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        let _ = done.send(());
    });
    Task::perform(wait, |_| Message::Retry)
}

#[cfg(not(test))]
mod vault {
    fn entry(name: &str) -> Option<keyring::Entry> {
        keyring::Entry::new("Mailroom", name).ok()
    }
    pub fn get(name: &str) -> Option<String> {
        entry(name)?.get_password().ok()
    }
    /// An empty value removes the entry.
    pub fn set(name: &str, value: &str) -> bool {
        let Some(e) = entry(name) else { return false };
        let done = if value.is_empty() {
            match e.delete_credential() {
                Err(keyring::Error::NoEntry) => Ok(()),
                other => other,
            }
        } else {
            e.set_password(value)
        };
        done.map_err(|e| eprintln!("could not update the credential store: {e}")).is_ok()
    }
}

/// Tests never touch the real credential store.
#[cfg(test)]
mod vault {
    use std::{cell::RefCell, collections::HashMap};
    thread_local!(static STORE: RefCell<HashMap<String, String>> = Default::default());
    pub fn get(name: &str) -> Option<String> {
        STORE.with(|s| s.borrow().get(name).cloned())
    }
    pub fn set(name: &str, value: &str) -> bool {
        STORE.with(|s| match value {
            "" => s.borrow_mut().remove(name),
            v => s.borrow_mut().insert(name.into(), v.into()),
        });
        true
    }
}

pub type Saved = Vec<(String, String)>;
pub type Reply = Vec<(String, String, Result<api::Me, String>)>;

pub struct Lock {
    /// `salt$hash$wrong tries`, or empty when no PIN is set.
    pin: String,
    pub locked: bool,
    pub input: String,
    pub note: String,
    /// True from launch until the server first answers about the saved sign-ins.
    pub starting: bool,
    pub since: std::time::Instant,
    active: SystemTime,
    /// Saved sessions the server has not answered for yet.
    unreached: Saved,
    restoring: bool,
    /// What the credential store holds now.
    stored: String,
}

impl Default for Lock {
    fn default() -> Self {
        Self { pin: String::new(), locked: false, input: String::new(), note: String::new(), starting: false, since: std::time::Instant::now(), active: SystemTime::now(), unreached: Vec::new(), restoring: false, stored: String::new() }
    }
}

impl Lock {
    pub fn enabled(&self) -> bool {
        !self.pin.is_empty()
    }
}

/// Slow enough to make guessing from a copied hash tedious; a short PIN is still guessable.
fn hash(salt: &str, pin: &str) -> String {
    let mut h = Sha256::digest(format!("{salt}:{pin}"));
    for _ in 0..100_000 {
        h = Sha256::digest(h);
    }
    h.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn valid(pin: &str) -> bool {
    (4..=8).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit())
}

fn parse(text: &str) -> Saved {
    text.lines().filter_map(|l| l.split_once('\t')).map(|(s, t)| (s.into(), t.into())).collect()
}

impl App {
    /// Starts the app with whatever was saved on this PC.
    pub fn boot() -> (Self, Task<Message>) {
        let mut app = Self::new();
        let task = app.load_saved();
        (app, task)
    }

    fn load_saved(&mut self) -> Task<Message> {
        self.lock.stored = vault::get("sessions").unwrap_or_default();
        self.lock.unreached = parse(&self.lock.stored);
        if self.lock.unreached.is_empty() {
            return Task::none();
        }
        self.lock.pin = vault::get("pin").unwrap_or_default();
        self.lock.locked = self.lock.enabled();
        self.note_auth = "Signing you back in...".into();
        self.polling = true;
        self.lock.starting = true;
        Task::batch([self.restore(), accounts::wait()])
    }

    fn restore(&mut self) -> Task<Message> {
        if self.lock.restoring || self.lock.unreached.is_empty() {
            return Task::none();
        }
        self.lock.restoring = true;
        Task::perform(api::restore(self.lock.unreached.clone()), Message::Restored)
    }

    fn restored(&mut self, reply: Reply) -> Task<Message> {
        self.lock.restoring = false;
        let mut failed = false;
        for (server, token, result) in reply {
            // Dropped while the server was answering, for example by "Forgot PIN".
            let Some(i) = self.lock.unreached.iter().position(|s| s.1 == token) else { continue };
            match result {
                Ok(me) => {
                    self.lock.unreached.remove(i);
                    self.park(server, token, me);
                }
                Err(e) if e == "Signed out" => {
                    self.lock.unreached.remove(i);
                }
                Err(_) => failed = true,
            }
        }
        // Stay on the startup screen while the server wakes up.
        if failed && self.lock.starting && self.token.is_none() && self.accounts.is_empty() && self.lock.since.elapsed() < PATIENCE {
            return retry_soon();
        }
        self.lock.starting = false;
        if self.token.is_some() {
            return Task::none();
        }
        if !self.accounts.is_empty() {
            self.note_auth.clear();
            let i = self.accounts.iter().position(|a| a.personal).unwrap_or(0);
            let open = self.switch_to(i);
            return Task::batch([open, self.check_invitations()]);
        }
        self.note_auth = if failed { "Can't reach the server yet. Trying again...".into() } else { "Your session ended. Sign in again.".into() };
        Task::none()
    }

    /// Saves the sessions whenever they change.
    pub fn persist(&mut self) {
        let open = self.token.iter().map(|t| (self.server.clone(), t.clone()));
        let parked = self.accounts.iter().filter_map(|a| a.token.clone().map(|t| (a.server.clone(), t)));
        let lines: String = open.chain(parked).chain(self.lock.unreached.iter().cloned()).map(|(s, t)| format!("{s}\t{t}\n")).collect();
        // Switching accounts only reorders them.
        let sorted = |text: &str| {
            let mut all = parse(text);
            all.sort();
            all
        };
        if sorted(&lines) == sorted(&self.lock.stored) {
            return;
        }
        if vault::set("sessions", &lines) {
            self.lock.stored = lines;
        }
        // With nobody signed in there is nothing left to lock.
        if self.lock.stored.is_empty() {
            self.set_stored_pin(String::new());
            self.lock.locked = false;
        }
    }

    fn set_stored_pin(&mut self, value: String) {
        if vault::set("pin", &value) {
            self.lock.pin = value;
        } else {
            self.lock.note = "Could not save to the credential store".into();
        }
    }

    /// Locks if nothing has been pressed or moved for a while. Also run before input, which covers sleep.
    pub fn check_idle(&mut self) {
        let signed = self.token.is_some() || !self.accounts.is_empty();
        if signed && self.lock.enabled() && !self.lock.locked && self.lock.active.elapsed().is_ok_and(|t| t >= IDLE) {
            self.lock.locked = true;
            self.lock.input.clear();
            self.lock.note.clear();
            self.menu = false;
        }
    }

    pub fn lock_update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Restored(reply) => return self.restored(reply),
            Message::Activity => self.lock.active = SystemTime::now(),
            Message::Retry => return self.restore(),
            Message::SkipStart => self.lock.starting = false,
            Message::PinInput(v) => {
                if v.len() <= 8 && v.bytes().all(|b| b.is_ascii_digit()) {
                    self.lock.input = v;
                }
            }
            Message::SetPin if valid(&self.lock.input) => {
                let salt: String = rand::Rng::sample_iter(rand::thread_rng(), &rand::distributions::Alphanumeric).take(16).map(char::from).collect();
                let value = format!("{salt}${}$0", hash(&salt, &self.lock.input));
                self.lock.input.clear();
                self.lock.note.clear();
                self.lock.active = SystemTime::now();
                self.set_stored_pin(value);
            }
            Message::Unlock | Message::RemovePin if valid(&self.lock.input) => {
                let mut parts = self.lock.pin.split('$');
                let (salt, want) = (parts.next().unwrap_or_default().to_string(), parts.next().unwrap_or_default().to_string());
                let wrong: u32 = parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
                let right = hash(&salt, &self.lock.input) == want;
                self.lock.input.clear();
                if right {
                    self.lock.note.clear();
                    self.lock.active = SystemTime::now();
                    if matches!(message, Message::RemovePin) {
                        self.set_stored_pin(String::new());
                    } else {
                        self.lock.locked = false;
                        self.set_stored_pin(format!("{salt}${want}$0"));
                    }
                } else if wrong + 1 >= TRIES {
                    return self.sign_out_everywhere("Too many wrong PINs, so you were signed out.");
                } else {
                    self.lock.note = format!("Wrong PIN. {} tries left.", TRIES - wrong - 1);
                    self.set_stored_pin(format!("{salt}${want}${}", wrong + 1));
                }
            }
            Message::ForgotPin => return self.sign_out_everywhere("Signed out. Sign in again to set a new PIN."),
            _ => {}
        }
        Task::none()
    }

    fn sign_out_everywhere(&mut self, why: &str) -> Task<Message> {
        let open = self.token.take().map(|t| (self.server.clone(), t));
        let parked: Vec<_> = self.accounts.drain(..).filter_map(|a| a.token.map(|t| (a.server, t))).collect();
        let all = open.into_iter().chain(parked).chain(std::mem::take(&mut self.lock.unreached));
        let out = Task::batch(all.map(|(s, t)| Task::perform(api::logout(s, t), |_| Message::SignedOut)));
        // Start clean, so nothing from the old accounts stays in memory.
        let (server, polling) = (std::mem::take(&mut self.server), self.polling);
        let stored = std::mem::take(&mut self.lock.stored);
        *self = Self::new();
        vault::set("pin", "");
        (self.server, self.polling, self.lock.stored) = (server, polling, stored);
        self.screen = Screen::SignIn;
        self.note_auth = why.into();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_in() -> App {
        let mut app = App::new();
        app.server = "https://x.de".into();
        app.token = Some("a".into());
        app
    }

    fn type_pin(app: &mut App, pin: &str, then: Message) {
        let _ = app.lock_update(Message::PinInput(pin.into()));
        let _ = app.lock_update(then);
    }

    #[test]
    fn sessions_are_saved_and_forgotten() {
        vault::set("sessions", "");
        let mut app = signed_in();
        app.persist();
        assert_eq!(vault::get("sessions").as_deref(), Some("https://x.de\ta\n"));
        app.token = None;
        app.persist();
        assert_eq!(vault::get("sessions"), None);
    }

    #[test]
    fn restore_keeps_what_the_server_did_not_answer() {
        vault::set("sessions", "https://x.de\ta\nhttps://x.de/w/co\tb\n");
        vault::set("pin", "");
        let (mut app, _) = App::boot();
        assert!(app.lock.starting);
        let me = api::Me { email: "a@g.com".into(), mailbox: "a@g.com".into(), personal: true, name: String::new(), workspace: String::new(), role: "Member".into(), pending: false, mail: true };
        let _ = app.restored(vec![
            ("https://x.de".into(), "a".into(), Ok(me)),
            ("https://x.de/w/co".into(), "b".into(), Err("Can't reach the server: timeout".into())),
        ]);
        assert!(!app.lock.starting);
        app.persist();
        assert_eq!(app.token.as_deref(), Some("a"));
        assert_eq!(parse(&vault::get("sessions").unwrap()).len(), 2);
        let _ = app.restored(vec![("https://x.de/w/co".into(), "b".into(), Err("Signed out".into()))]);
        app.persist();
        assert_eq!(parse(&vault::get("sessions").unwrap()).len(), 1);
    }

    #[test]
    fn startup_screen_waits_for_a_sleeping_server() {
        vault::set("sessions", "https://x.de\ta\n");
        let (mut app, _) = App::boot();
        let down = || vec![("https://x.de".into(), "a".into(), Err("Can't reach the server: timeout".into()))];
        let _ = app.restored(down());
        assert!(app.lock.starting);
        app.lock.since = std::time::Instant::now() - PATIENCE;
        let _ = app.restored(down());
        assert!(!app.lock.starting);
    }

    #[test]
    fn pin_locks_after_idle_and_five_wrong_tries_sign_out() {
        let mut app = signed_in();
        type_pin(&mut app, "2468", Message::SetPin);
        assert!(app.lock.enabled() && !app.lock.pin.contains("2468"));
        app.lock.active = SystemTime::now() - IDLE;
        app.check_idle();
        assert!(app.lock.locked);
        type_pin(&mut app, "1111", Message::Unlock);
        assert!(app.lock.locked);
        type_pin(&mut app, "2468", Message::Unlock);
        assert!(!app.lock.locked);
        for _ in 0..TRIES {
            type_pin(&mut app, "0000", Message::Unlock);
        }
        assert!(app.token.is_none() && !app.lock.enabled());
    }
}
