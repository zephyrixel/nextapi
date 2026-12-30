-- Referral codes identify a sponsor. They never satisfy invitation-only registration.
ALTER TABLE users DROP CONSTRAINT users_scopes_check,
 ADD CONSTRAINT users_scopes_check CHECK (
 scopes <@ ARRAY['read_orders','approve_refund','reconcile','read_settings','settings','batch','read_reviews','review',
 'affiliates','payout','profiles','moderation','purge_events','operations','analytics']
 AND ('review'<>ALL(scopes) OR 'read_reviews'=ANY(scopes)));
CREATE TABLE affiliates (
 owner_id bigint PRIMARY KEY REFERENCES users,
 code text UNIQUE CHECK(code ~ '^[A-Z0-9_-]{4,32}$'),
 basis_points integer NOT NULL CHECK(basis_points BETWEEN 0 AND 10000),
 freeze_hours integer NOT NULL CHECK(freeze_hours BETWEEN 0 AND 8760),
 revision bigint NOT NULL DEFAULT 1
);
CREATE TABLE affiliate_changes (
 owner_id bigint REFERENCES affiliates, revision bigint, actor bigint NOT NULL REFERENCES users,
 reason text NOT NULL, code text, basis_points integer NOT NULL, freeze_hours integer NOT NULL,
 changed_at timestamptz NOT NULL DEFAULT now(), PRIMARY KEY(owner_id,revision)
);
CREATE TABLE referrals (
 member_id bigint PRIMARY KEY REFERENCES users, owner_id bigint NOT NULL REFERENCES affiliates,
 joined_at timestamptz NOT NULL DEFAULT now(), CHECK(member_id<>owner_id)
);
CREATE INDEX referrals_owner ON referrals(owner_id);
-- Net entitlement is derived from signed facts. A refund after withdrawal creates
-- a recoverable negative entitlement, never a second debit to the wallet.
CREATE TABLE affiliate_entries (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'),
 owner_id bigint NOT NULL REFERENCES affiliates,
 kind text NOT NULL CHECK(kind IN ('reward','refund','wallet','offline')),
 source_id bigint NOT NULL, amount ledger_amount NOT NULL,
 order_id bigint REFERENCES orders, basis_points integer,
 available_at timestamptz NOT NULL, created_at timestamptz NOT NULL DEFAULT now(),
 settlement_id bigint UNIQUE REFERENCES settlements, receipt bytea UNIQUE,
 UNIQUE(kind,source_id),
 CHECK((kind='reward' AND amount>0) OR (kind<>'reward' AND amount<0)),
 CHECK((kind='wallet')=(settlement_id IS NOT NULL)),
 CHECK((kind='offline')=(receipt IS NOT NULL)),
 CHECK((kind IN ('reward','refund'))=(order_id IS NOT NULL AND basis_points IS NOT NULL))
);
CREATE INDEX affiliate_history ON affiliate_entries(owner_id,id DESC);
CREATE VIEW affiliate_summary AS
 SELECT u.id::text user_id,u.name,a.code,coalesce(a.basis_points,0) basis_points,
 coalesce(a.freeze_hours,0) freeze_hours,coalesce(a.revision,0)::text revision,
 (SELECT count(*) FROM referrals WHERE owner_id=u.id) invited,
 coalesce(t.available,0)::text available,coalesce(t.frozen,0)::text frozen,
 coalesce(t.earnings,0)::text earnings
 FROM users u LEFT JOIN affiliates a ON u.id=a.owner_id
 LEFT JOIN LATERAL (SELECT sum(amount) FILTER (WHERE available_at<=now()) available,
 sum(amount) FILTER (WHERE available_at>now()) frozen,
 sum(amount) FILTER (WHERE kind IN ('reward','refund')) earnings
 FROM affiliate_entries WHERE owner_id=u.id) t ON true;
