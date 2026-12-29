CREATE TABLE quotes (
 id bigint PRIMARY KEY, price_id bigint NOT NULL REFERENCES prices, reserved ledger_amount NOT NULL CHECK(reserved>0),
 route_id bigint NOT NULL REFERENCES routes, revision bigint NOT NULL, excluded bigint[] NOT NULL,
 created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE calls (
 id bigint PRIMARY KEY REFERENCES quotes, user_id bigint NOT NULL REFERENCES users, grant_id bigint NOT NULL REFERENCES grants,
 group_id bigint NOT NULL REFERENCES groups, model text NOT NULL, stream boolean NOT NULL,
 state text NOT NULL CHECK(state IN ('running','waiting','review','settled','released')),
 generation bigint NOT NULL, expires_at timestamptz NOT NULL,
 output_attempt bigint, ended boolean NOT NULL DEFAULT false, created_at timestamptz NOT NULL DEFAULT now(),
 amount ledger_amount, units bigint, CHECK ((state='settled')=(amount IS NOT NULL AND units IS NOT NULL))
);
CREATE INDEX usage_owner ON calls(user_id,created_at DESC,id DESC);
CREATE INDEX recovery ON calls(expires_at,id) WHERE state IN ('running','waiting');
CREATE TABLE attempts (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'), call_id bigint NOT NULL REFERENCES calls,
 ordinal bigint NOT NULL, account_id bigint NOT NULL REFERENCES accounts, multiplier ledger_amount NOT NULL,
 acceptance text NOT NULL CHECK(acceptance IN ('intent','unknown','rejected','accepted')),
 cause text, cost ledger_amount, started_at timestamptz NOT NULL DEFAULT now(), finished_at timestamptz,
 UNIQUE(call_id,ordinal), UNIQUE(call_id,id)
);
CREATE UNIQUE INDEX one_intent ON attempts(call_id) WHERE acceptance='intent';
ALTER TABLE calls ADD FOREIGN KEY(id,output_attempt) REFERENCES attempts(call_id,id);
CREATE TABLE observations (
 attempt_id bigint REFERENCES attempts, dimension text, evidence_no bigint, units bigint NOT NULL CHECK(units>=0),
 source text NOT NULL, PRIMARY KEY(attempt_id,dimension,evidence_no)
);
CREATE TABLE slot (
 kind text, resource_id bigint, holder bigint, generation bigint NOT NULL, expires_at timestamptz NOT NULL,
 hold_until_confirmed boolean NOT NULL DEFAULT false, PRIMARY KEY(kind,resource_id,holder),
 FOREIGN KEY(kind,resource_id) REFERENCES capacity
);
CREATE INDEX occupied ON slot(kind,resource_id,expires_at);
CREATE TABLE rpm_buckets (
 scope_kind text, scope_id bigint, minute_start timestamptz, used integer NOT NULL CHECK(used>=0),
 PRIMARY KEY(scope_kind,scope_id,minute_start)
);
CREATE TABLE holds (
 id bigint PRIMARY KEY REFERENCES calls, active boolean NOT NULL DEFAULT true,
 release_by timestamptz NOT NULL DEFAULT now()+interval '24 hours'
);
CREATE INDEX hold_due ON holds(release_by,id) WHERE active;
CREATE TABLE hold_lines (
 hold_id bigint REFERENCES holds, line_no integer, owner_id bigint NOT NULL REFERENCES wallets,
 amount ledger_amount NOT NULL CHECK(amount>0), PRIMARY KEY(hold_id,line_no)
);
CREATE TABLE reviews (
 call_id bigint PRIMARY KEY REFERENCES calls, reason text NOT NULL, created_at timestamptz NOT NULL DEFAULT now(),
 resolved_at timestamptz, reviewer bigint REFERENCES users, evidence text, decision text
);
CREATE INDEX open_reviews ON reviews(created_at,call_id) WHERE resolved_at IS NULL;
