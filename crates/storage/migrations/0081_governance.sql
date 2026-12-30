-- Rules are published as one version of a group. A rewrite only names
-- a deployment model, never another group or another rule.
ALTER TABLE groups ADD route_rules jsonb NOT NULL DEFAULT '[]';
CREATE TABLE routing_defaults (
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
 group_id bigint REFERENCES groups, fallback_model text,
 revision bigint NOT NULL DEFAULT 1,
 FOREIGN KEY(group_id,fallback_model) REFERENCES routes(group_id,model),
 CHECK(group_id IS NOT NULL OR fallback_model IS NULL)
);
INSERT INTO routing_defaults DEFAULT VALUES;
CREATE TABLE provisioning_sources (
 source text NOT NULL, external_id text NOT NULL, account_id bigint UNIQUE NOT NULL REFERENCES accounts,
 PRIMARY KEY(source,external_id)
);
CREATE TABLE transfer_previews (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'), actor bigint NOT NULL REFERENCES users,
 fingerprint bytea NOT NULL, expires_at timestamptz NOT NULL DEFAULT now()+interval '10 minutes'
);
CREATE INDEX transfer_expiry ON transfer_previews(expires_at);
CREATE TABLE cost_policies (
 account_id bigint PRIMARY KEY REFERENCES accounts, enabled boolean NOT NULL,
 daily_samples integer NOT NULL CHECK (daily_samples BETWEEN 1 AND 1000),
 upstream_rate ledger_amount NOT NULL CHECK(upstream_rate>=0 AND upstream_rate<=100)
);
CREATE TABLE cost_samples (
 account_id bigint REFERENCES accounts, call_id bigint REFERENCES calls,
 observed_at timestamptz NOT NULL DEFAULT now(), estimated ledger_amount NOT NULL,
 paid ledger_amount CHECK(paid>=0), PRIMARY KEY(account_id,call_id)
);
CREATE INDEX sample_budget ON cost_samples(account_id,observed_at);
CREATE INDEX account_calls ON attempts(account_id,started_at DESC);
