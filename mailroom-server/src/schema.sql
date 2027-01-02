-- Mailroom on Supabase Postgres. Everything lives in its own schema; safe to run again.
CREATE SCHEMA IF NOT EXISTS mailroom;
SET search_path = mailroom;

-- Tables carried over from the SQLite server.
CREATE TABLE IF NOT EXISTS codes(workspace text, email text, hash text, expires bigint, tries bigint, sent bigint, PRIMARY KEY(workspace,email));
CREATE TABLE IF NOT EXISTS sessions(hash text PRIMARY KEY, workspace text, email text, expires bigint);
CREATE TABLE IF NOT EXISTS events(workspace text, email text, kind text, at bigint);
CREATE TABLE IF NOT EXISTS invites(workspace text, email text, role text, PRIMARY KEY(workspace,email));
CREATE TABLE IF NOT EXISTS threads(id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, workspace text NOT NULL, sender text NOT NULL,
  company text NOT NULL, subject text NOT NULL, body text NOT NULL, sent_at text NOT NULL, unread bigint NOT NULL DEFAULT 1,
  verified bigint NOT NULL DEFAULT 0, recipient text NOT NULL DEFAULT '', message_id text, UNIQUE(workspace,message_id));
CREATE TABLE IF NOT EXISTS mailboxes(workspace text, email text, handle text, PRIMARY KEY(workspace,email), UNIQUE(workspace,handle));
CREATE TABLE IF NOT EXISTS sent(id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, workspace text, owner text, recipient text, subject text, body text, at bigint);
CREATE TABLE IF NOT EXISTS chat_groups(id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, workspace text, name text, broadcast bigint);
CREATE TABLE IF NOT EXISTS chat_members(group_id bigint, mailbox text, admin bigint, PRIMARY KEY(group_id,mailbox));
CREATE TABLE IF NOT EXISTS chat_posts(id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, group_id bigint, sender text, body text, sent_at text);
ALTER TABLE chat_posts ADD COLUMN IF NOT EXISTS edited bigint;
ALTER TABLE chat_posts ADD COLUMN IF NOT EXISTS deleted bigint;
CREATE INDEX IF NOT EXISTS chat_posts_group ON chat_posts(group_id, id);
CREATE TABLE IF NOT EXISTS chat_reactions(post_id bigint, mailbox text, emoji text, PRIMARY KEY(post_id,mailbox,emoji));
CREATE TABLE IF NOT EXISTS presence(group_id bigint, mailbox text, seen bigint, typing bigint, status text, PRIMARY KEY(group_id,mailbox));
CREATE TABLE IF NOT EXISTS folder_items(id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, group_id bigint, parent bigint, name text, link text, added_by text, added_at text);

-- Companies, policies, rosters, projects. `slug` matches the workspace column above.
CREATE TABLE IF NOT EXISTS companies(slug text PRIMARY KEY, name text NOT NULL);
CREATE TABLE IF NOT EXISTS policies(company text REFERENCES companies, version int,
  rosters text NOT NULL CHECK (rosters IN ('exclusive','allowed','approval')),
  sign_in text NOT NULL CHECK (sign_in IN ('gmail','company_email')),
  project_managers text NOT NULL CHECK (project_managers IN ('admins','heads')),
  dismissers text NOT NULL CHECK (dismissers IN ('owner','hr','both')),
  clause text NOT NULL DEFAULT '', PRIMARY KEY(company,version));
CREATE TABLE IF NOT EXISTS memberships(company text REFERENCES companies, email text CHECK (email = lower(email)),
  role text NOT NULL CHECK (role IN ('owner','admin','hr','head','member')), department text,
  status text NOT NULL DEFAULT 'invited' CHECK (status IN ('invited','active','ended')),
  policy_version int, accepted_at timestamptz, ended_at timestamptz, ended_by text, PRIMARY KEY(company,email));
CREATE TABLE IF NOT EXISTS roster_approvals(company text REFERENCES companies, email text, approved_by text NOT NULL, PRIMARY KEY(company,email));
CREATE TABLE IF NOT EXISTS projects(id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, owner text NOT NULL REFERENCES companies,
  name text NOT NULL, open boolean NOT NULL DEFAULT true);
CREATE TABLE IF NOT EXISTS project_companies(project bigint REFERENCES projects ON DELETE CASCADE, company text REFERENCES companies,
  approved_by text, PRIMARY KEY(project,company));
CREATE TABLE IF NOT EXISTS project_members(project bigint, company text, email text, PRIMARY KEY(project,email),
  FOREIGN KEY(project,company) REFERENCES project_companies ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS audit(at timestamptz NOT NULL DEFAULT now(), company text, actor text, action text, subject text);

CREATE OR REPLACE FUNCTION current_policy(c text) RETURNS policies LANGUAGE sql STABLE SET search_path = mailroom AS
$$ SELECT * FROM policies WHERE company = c ORDER BY version DESC LIMIT 1 $$;

-- Join a company. Needs an invite and the latest policy; the stricter roster rule wins.
CREATE OR REPLACE FUNCTION accept_invite(c text, who text, version int) RETURNS void LANGUAGE plpgsql SET search_path = mailroom AS $$
DECLARE p policies; other record;
BEGIN
  PERFORM pg_advisory_xact_lock(hashtext(who));
  PERFORM 1 FROM memberships WHERE company = c AND email = who AND status = 'invited';
  IF NOT FOUND THEN RAISE EXCEPTION 'not_invited'; END IF;
  p := current_policy(c);
  IF p.version IS DISTINCT FROM version THEN RAISE EXCEPTION 'policy_changed'; END IF;
  IF p.sign_in = 'company_email' AND who LIKE '%@gmail.com' THEN RAISE EXCEPTION 'company_email_required'; END IF;
  FOR other IN SELECT company FROM memberships WHERE email = who AND status = 'active' AND company <> c LOOP
    IF p.rosters = 'exclusive' OR (current_policy(other.company)).rosters = 'exclusive' THEN
      RAISE EXCEPTION 'roster_blocked';
    END IF;
    IF (p.rosters = 'approval' AND NOT EXISTS (SELECT 1 FROM roster_approvals a WHERE a.company = c AND a.email = who))
       OR ((current_policy(other.company)).rosters = 'approval'
           AND NOT EXISTS (SELECT 1 FROM roster_approvals a WHERE a.company = other.company AND a.email = who)) THEN
      RAISE EXCEPTION 'roster_needs_approval';
    END IF;
  END LOOP;
  UPDATE memberships SET status = 'active', policy_version = version, accepted_at = now() WHERE company = c AND email = who;
  INSERT INTO audit(company, actor, action, subject) VALUES (c, who, 'accepted_policy_' || version, who);
END $$;

-- Dismiss someone: roster, projects, approvals and sessions go in one step. Records stay.
CREATE OR REPLACE FUNCTION dismiss(c text, actor text, who text) RETURNS void LANGUAGE plpgsql SET search_path = mailroom AS $$
DECLARE actor_role text; target_role text; rule text := (current_policy(c)).dismissers;
BEGIN
  SELECT role INTO actor_role FROM memberships WHERE company = c AND email = actor AND status = 'active';
  SELECT role INTO target_role FROM memberships WHERE company = c AND email = who AND status <> 'ended';
  IF target_role IS NULL THEN RAISE EXCEPTION 'not_on_roster'; END IF;
  IF NOT coalesce((actor_role = 'owner' AND rule IN ('owner','both')) OR (actor_role = 'hr' AND rule IN ('hr','both')), false)
     OR target_role = 'owner' THEN RAISE EXCEPTION 'not_allowed'; END IF;
  UPDATE memberships SET status = 'ended', ended_at = now(), ended_by = actor WHERE company = c AND email = who;
  DELETE FROM project_members WHERE company = c AND email = who;
  DELETE FROM roster_approvals WHERE company = c AND email = who;
  DELETE FROM invites WHERE workspace = c AND email = who;
  DELETE FROM codes WHERE workspace = c AND email = who;
  DELETE FROM sessions WHERE workspace = c AND email = who;
  INSERT INTO audit(company, actor, action, subject) VALUES (c, actor, 'dismissed', who);
END $$;

-- The single question the server asks before showing anything belonging to a project.
CREATE OR REPLACE FUNCTION can_access(who text, project_id bigint) RETURNS boolean LANGUAGE sql STABLE SET search_path = mailroom AS $$
  SELECT EXISTS (SELECT 1 FROM project_members m
    JOIN projects p ON p.id = m.project AND p.open
    JOIN project_companies pc ON pc.project = m.project AND pc.company = m.company AND pc.approved_by IS NOT NULL
    JOIN memberships r ON r.company = m.company AND r.email = m.email AND r.status = 'active'
    WHERE m.project = project_id AND m.email = who)
$$;

-- Supabase's public API roles get nothing; only the Mailroom server connects.
DO $$ DECLARE t record; BEGIN
  FOR t IN SELECT tablename FROM pg_tables WHERE schemaname = 'mailroom' LOOP
    EXECUTE format('ALTER TABLE mailroom.%I ENABLE ROW LEVEL SECURITY', t.tablename);
  END LOOP;
END $$;
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA mailroom FROM PUBLIC;

-- Contracts: the sealed PDF is stored once; sender and recipient each reach it through the server.
ALTER TABLE threads ADD COLUMN IF NOT EXISTS contract_id text;
ALTER TABLE sent ADD COLUMN IF NOT EXISTS contract_id text;
CREATE TABLE IF NOT EXISTS contracts(id text PRIMARY KEY, workspace text NOT NULL, sender text NOT NULL, recipient text NOT NULL,
  signer_role text NOT NULL, sha256_before text NOT NULL, sha256_sealed text NOT NULL, sha256_after text NOT NULL,
  sealed_at text NOT NULL, pdf bytea NOT NULL);
CREATE TABLE IF NOT EXISTS contract_audit(at timestamptz NOT NULL DEFAULT now(), contract_id text NOT NULL, workspace text NOT NULL,
  actor text NOT NULL, action text NOT NULL, sha256_before text NOT NULL, sha256_after text NOT NULL);
CREATE OR REPLACE FUNCTION refuse_change() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'append_only'; END $$;
DROP TRIGGER IF EXISTS contract_audit_append_only ON contract_audit;
CREATE TRIGGER contract_audit_append_only BEFORE UPDATE OR DELETE ON contract_audit FOR EACH ROW EXECUTE FUNCTION refuse_change();

-- Two-party contracts. `original` is the upload; `final` is that plus the Certificate of Completion.
CREATE TABLE IF NOT EXISTS agreements(workspace text NOT NULL, id text NOT NULL, seq bigint NOT NULL, name text NOT NULL,
  initiator text NOT NULL, cosigner text NOT NULL, status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','completed','declined')),
  reason text NOT NULL DEFAULT '', created bigint NOT NULL, completed bigint NOT NULL DEFAULT 0,
  i_name text NOT NULL, i_title text NOT NULL, i_at bigint NOT NULL,
  c_name text NOT NULL DEFAULT '', c_title text NOT NULL DEFAULT '', c_at bigint NOT NULL DEFAULT 0,
  sha_original text NOT NULL, sha_final text NOT NULL DEFAULT '', original bytea NOT NULL, final bytea,
  pages bigint NOT NULL, PRIMARY KEY(workspace,id), UNIQUE(workspace,seq));
ALTER TABLE mailroom.agreements ENABLE ROW LEVEL SECURITY;

-- Outside-signer links. Only the token's SHA-256 is stored, never the token.
CREATE TABLE IF NOT EXISTS signing_links(token_hash text PRIMARY KEY, workspace text NOT NULL, agreement_id text NOT NULL,
  email text NOT NULL, expires bigint NOT NULL, used_at bigint NOT NULL DEFAULT 0,
  UNIQUE(workspace, agreement_id), FOREIGN KEY(workspace, agreement_id) REFERENCES agreements(workspace, id));
ALTER TABLE mailroom.signing_links ENABLE ROW LEVEL SECURITY;
ALTER TABLE agreements ADD COLUMN IF NOT EXISTS c_method text NOT NULL DEFAULT 'google';

-- Release-news signups from the download page.
CREATE TABLE IF NOT EXISTS subscribers(email text PRIMARY KEY, at bigint NOT NULL);
ALTER TABLE mailroom.subscribers ENABLE ROW LEVEL SECURITY;

-- Prepaid billing. A payment is pending until Paystack's signed webhook confirms the exact amount.
CREATE TABLE IF NOT EXISTS payments(reference text PRIMARY KEY, company text NOT NULL, months bigint NOT NULL, amount bigint NOT NULL,
  status text NOT NULL DEFAULT 'pending', created bigint NOT NULL, paid_at bigint NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS billing(company text PRIMARY KEY, paid_until bigint NOT NULL);
ALTER TABLE mailroom.payments ENABLE ROW LEVEL SECURITY;
ALTER TABLE mailroom.billing ENABLE ROW LEVEL SECURITY;

-- Quarterly reports: one choice per company per quarter.
CREATE TABLE IF NOT EXISTS report_schedules(company text NOT NULL, period text NOT NULL, closes_at bigint NOT NULL,
  template text NOT NULL, metrics text NOT NULL, recipient text NOT NULL, updated_by text NOT NULL, updated bigint NOT NULL,
  PRIMARY KEY(company,period));
ALTER TABLE mailroom.report_schedules ENABLE ROW LEVEL SECURITY;

-- Figures frozen at quarter close. Only the link token's hash is stored.
CREATE TABLE IF NOT EXISTS report_snapshots(company text NOT NULL, period text NOT NULL, template text NOT NULL, recipient text NOT NULL,
  data text NOT NULL, token_hash text, expires bigint NOT NULL DEFAULT 0, sent_at bigint NOT NULL DEFAULT 0, PRIMARY KEY(company,period));
ALTER TABLE mailroom.report_snapshots ENABLE ROW LEVEL SECURITY;
