-- All holders, attempts and business roots use one namespace.
CREATE SEQUENCE entity_id AS bigint;
CREATE TABLE users (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'), name text NOT NULL UNIQUE,
 verifier text NOT NULL, admin boolean NOT NULL DEFAULT false, enabled boolean NOT NULL DEFAULT true,
 revision bigint NOT NULL DEFAULT 1, created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE installation (
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
 administrator bigint NOT NULL REFERENCES users, rail_material bytea NOT NULL
);
CREATE TABLE sessions (
 digest bytea PRIMARY KEY, user_id bigint NOT NULL REFERENCES users,
 revision bigint NOT NULL, expires_at timestamptz NOT NULL
);
CREATE INDEX session_expiry ON sessions(expires_at);
CREATE TABLE groups (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'), name text UNIQUE NOT NULL,
 revision bigint NOT NULL DEFAULT 1, created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE memberships (
 user_id bigint REFERENCES users, group_id bigint REFERENCES groups,
 id bigint NOT NULL UNIQUE DEFAULT nextval('entity_id'), rpm integer NOT NULL DEFAULT 60 CHECK(rpm>=0),
 PRIMARY KEY(user_id,group_id)
);
CREATE TABLE grants (
 id bigint PRIMARY KEY, user_id bigint NOT NULL, group_id bigint NOT NULL,
 FOREIGN KEY(user_id,group_id) REFERENCES memberships, digest bytea UNIQUE NOT NULL,
 label text NOT NULL, active boolean NOT NULL DEFAULT true, revoked boolean NOT NULL DEFAULT false,
 expires_at timestamptz, revision bigint NOT NULL DEFAULT 1, created_at timestamptz NOT NULL DEFAULT now(),
 CHECK(NOT (active AND revoked))
);
CREATE INDEX grants_owner ON grants(user_id,created_at DESC,id DESC);
CREATE TABLE channels (
 group_id bigint PRIMARY KEY REFERENCES groups, platform text NOT NULL CHECK(platform='simulated')
);
CREATE TABLE routes (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'), group_id bigint NOT NULL REFERENCES channels,
 model text NOT NULL, UNIQUE(group_id,model)
);
CREATE TABLE capacity (
 kind text NOT NULL CHECK(kind IN ('user','account')), resource_id bigint NOT NULL,
 ceiling integer NOT NULL CHECK(ceiling>=0), rpm integer NOT NULL CHECK(rpm>0),
 PRIMARY KEY(kind,resource_id)
);
CREATE TABLE accounts (
 id bigint PRIMARY KEY, name text UNIQUE NOT NULL, enabled boolean NOT NULL,
 cost_multiplier ledger_amount NOT NULL CHECK(cost_multiplier BETWEEN 0 AND 1),
 revision bigint NOT NULL DEFAULT 1, created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE account_groups (
 account_id bigint REFERENCES accounts, group_id bigint REFERENCES groups, PRIMARY KEY(account_id,group_id)
);
CREATE INDEX group_accounts ON account_groups(group_id,account_id);
CREATE TABLE prices (
 id bigint PRIMARY KEY, group_id bigint NOT NULL, model text NOT NULL,
 FOREIGN KEY(group_id,model) REFERENCES routes(group_id,model),
 unit_price ledger_amount NOT NULL CHECK(unit_price>0), starts_at timestamptz NOT NULL,
 ends_at timestamptz NOT NULL CHECK(ends_at>starts_at)
);
CREATE INDEX effective_price ON prices(group_id,model,id DESC);
CREATE TABLE operations (
 principal_id bigint REFERENCES users, operation text NOT NULL, operation_id text NOT NULL,
 fingerprint bytea NOT NULL, result_id bigint NOT NULL DEFAULT nextval('entity_id'),
 PRIMARY KEY(principal_id,operation,operation_id)
);
CREATE TABLE audit (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'), actor bigint REFERENCES users,
 action text NOT NULL, subject bigint NOT NULL, created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX audit_actor ON audit(actor,created_at,id);
CREATE TABLE outbox (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'), source bigint NOT NULL,
 kind text NOT NULL, created_at timestamptz NOT NULL DEFAULT now(), UNIQUE(source,kind)
);
