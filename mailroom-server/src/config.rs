//! Server configuration: which hosts belong to which workspace, and who may enter it.
use serde::Deserialize;

const FREE_MAIL: &[&str] = &["gmail.com", "googlemail.com", "yahoo.com", "yahoo.co.uk", "yahoo.co.ke", "ymail.com",
    "outlook.com", "hotmail.com", "live.com", "msn.com", "icloud.com", "me.com", "aol.com", "proton.me",
    "protonmail.com", "gmx.com", "zoho.com"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "default_bind")]
    pub bind: String,
    #[serde(default = "default_database")]
    pub database: String,
    /// Allows a non-loopback bind without a TLS proxy in front. Testing only.
    #[serde(default)]
    pub allow_plain_http: bool,
    /// Sender of sign-in codes. Must be verified with the mail provider.
    #[serde(default)]
    pub mail_from: Option<String>,
    #[serde(rename = "workspace")]
    pub workspaces: Vec<Workspace>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    pub slug: String,
    /// The company's name. Setting it turns on invitations, onboarding and policy acceptance.
    #[serde(default)]
    pub name: Option<String>,
    /// Host names clients use for this workspace, without port.
    pub hosts: Vec<String>,
    #[serde(default)]
    pub domain: String,
    /// "gmail" makes a business of Google accounts: people join by invitation only. With a `domain`,
    /// each member also gets an address on it.
    #[serde(default)]
    pub sign_in: String,
    pub owners: Vec<String>,
    /// Outside addresses allowed from config. Owners and admins can add more in the app.
    #[serde(default)]
    pub external: Vec<String>,
    /// Lets this workspace invite (never auto-admit) free mail addresses.
    #[serde(default)]
    pub allow_free_mail: bool,
    /// Addresses whose mail everyone on the company domain can read, e.g. support@.
    #[serde(default)]
    pub shared: Vec<String>,
    /// Works like a public mail service: every account gets a private address on `domain`.
    #[serde(default)]
    pub personal: bool,
    /// With `personal`, lets anyone sign up. Otherwise only `external` and invited addresses.
    #[serde(default)]
    pub open_signup: bool,
}

fn env_bind_override() -> Option<String> {
    if let Ok(bind) = std::env::var("MAILROOM_BIND") {
        let bind = bind.trim();
        if !bind.is_empty() {
            return Some(bind.to_string());
        }
    }
    if let Ok(port) = std::env::var("PORT") {
        let port = port.trim();
        if !port.is_empty() {
            return Some(format!("0.0.0.0:{port}"));
        }
    }
    None
}

fn is_loopback_bind(bind: &str) -> bool {
    let host = bind.rsplit_once(':').map_or(bind, |(h, _)| h)
        .trim_start_matches('[')
        .trim_end_matches(']');
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

fn default_bind() -> String {
    env_bind_override().unwrap_or_else(|| "127.0.0.1:8787".into())
}

fn default_database() -> String { "mailroom.db".into() }

/// Lower-cased address, or None if it is not a plain `user@host.tld`.
pub fn normalize(email: &str) -> Option<String> {
    let email = email.trim().to_lowercase();
    let (user, host) = email.split_once('@')?;
    let ok = !user.is_empty() && host.contains('.') && !host.contains('@') && !host.starts_with('.') && !host.ends_with('.')
        && email.len() <= 254 && !email.chars().any(|c| c.is_whitespace() || c.is_control() || ",;<>\"".contains(c));
    ok.then_some(email)
}

pub fn domain_of(email: &str) -> &str { email.rsplit_once('@').map_or("", |(_, host)| host) }
pub fn free_mail(email: &str) -> bool { FREE_MAIL.contains(&domain_of(email)) }

impl Workspace {
    pub fn gmail(&self) -> bool { self.sign_in == "gmail" }

    /// A company whose members sign in with Google and are written to at an address on its domain.
    pub fn company_addresses(&self) -> bool { self.gmail() && !self.domain.is_empty() }

    /// Whether this server hands out the addresses on the domain.
    pub fn assigns_addresses(&self) -> bool { self.personal || self.company_addresses() }

    /// Whether an address counts as one of the company's own. A Google business knows people by
    /// accounts from anywhere, so everyone it lets in (owners and invited people) counts.
    pub fn is_company(&self, email: &str) -> bool { self.gmail() || domain_of(email) == self.domain }
}

impl Config {
    /// Parses, lower-cases and validates. A bad config stops the server.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut config: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        if let Some(bind) = env_bind_override() {
            config.bind = bind;
        }
        if let Ok(val) = std::env::var("MAILROOM_ALLOW_PLAIN_HTTP") {
            match val.trim().to_lowercase().as_str() {
                "1" | "true" | "yes" => config.allow_plain_http = true,
                "0" | "false" | "no" => config.allow_plain_http = false,
                _ => {}
            }
        } else if !is_loopback_bind(&config.bind) && std::env::var("PORT").is_ok() {
            config.allow_plain_http = true;
        }
        if config.workspaces.is_empty() { return Err("add at least one [[workspace]]".into()); }
        let (mut slugs, mut hosts, mut domains) = (Vec::new(), Vec::new(), Vec::new());
        for w in &mut config.workspaces {
            w.domain = w.domain.trim().to_lowercase();
            if !["", "gmail"].contains(&w.sign_in.as_str()) {
                return Err(format!("{}: sign_in can only be \"gmail\"", w.slug));
            }
            if w.gmail() {
                if w.name.is_none() || w.personal {
                    return Err(format!("{}: sign_in = \"gmail\" needs a name and no personal", w.slug));
                }
                w.allow_free_mail = true;
            }
            if (!w.gmail() || !w.domain.is_empty())
                && (FREE_MAIL.contains(&w.domain.as_str()) || !w.domain.contains('.') || w.domain.contains('@')) {
                return Err(format!("{}: '{}' is not a usable company domain", w.slug, w.domain));
            }
            if slugs.contains(&w.slug) { return Err(format!("duplicate workspace '{}'", w.slug)); }
            slugs.push(w.slug.clone());
            // Incoming mail is filed by domain, so two workspaces can't share one.
            if !w.domain.is_empty() {
                if domains.contains(&w.domain) { return Err(format!("domain '{}' is used by two workspaces", w.domain)); }
                domains.push(w.domain.clone());
            }
            for h in &mut w.hosts {
                *h = h.trim().to_lowercase();
                if hosts.contains(h) { return Err(format!("host '{h}' is listed twice")); }
                hosts.push(h.clone());
            }
            for e in &mut w.shared {
                *e = normalize(e)
                    .filter(|e| domain_of(e) == w.domain)
                    .ok_or_else(|| format!("{}: shared address '{e}' must be on {}", w.slug, w.domain))?;
            }
            for e in w.owners.iter_mut().chain(&mut w.external) {
                *e = normalize(e).ok_or_else(|| format!("{}: bad address '{e}'", w.slug))?;
                if free_mail(e) && !w.allow_free_mail && !w.personal {
                    return Err(format!("{}: '{e}' is a free mail address; set allow_free_mail = true to permit it", w.slug));
                }
            }
            if let Some(o) = w.owners.iter().find(|o| !w.is_company(o)) {
                return Err(format!("{}: owner '{o}' must be on {}", w.slug, w.domain));
            }
        }
        Ok(config)
    }

    /// The address people type into the app for this workspace.
    pub fn address(&self, w: &Workspace) -> String {
        // A company with no host of its own lives at /w/name on the first workspace that has one.
        if w.hosts.is_empty() {
            return match self.workspaces.iter().find(|o| !o.hosts.is_empty()) {
                Some(other) => format!("{}/w/{}", self.address(other), w.slug),
                None => String::new(),
            };
        }
        let host = w.hosts.first().map(String::as_str).unwrap_or_default();
        if ["127.0.0.1", "localhost"].contains(&host) {
            let port = self.bind.rsplit_once(':').map_or("8787", |(_, p)| p);
            format!("http://{host}:{port}")
        } else {
            format!("https://{host}")
        }
    }

    /// The workspace a request is for, from its Host header.
    pub fn by_host(&self, header: &str) -> Option<&Workspace> {
        let host = match header.strip_prefix('[') {
            Some(v6) => v6.split(']').next().unwrap_or(""),
            None => header.split(':').next().unwrap_or(""),
        };
        let host = host.trim_end_matches('.').to_lowercase();
        self.workspaces.iter().find(|w| w.hosts.contains(&host))
    }
}