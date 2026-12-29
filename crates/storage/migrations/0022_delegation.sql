ALTER TABLE users ADD COLUMN scopes text[] NOT NULL DEFAULT '{}'
    CHECK (scopes <@ ARRAY['read_orders','approve_refund','reconcile','read_settings','settings','batch']);
CREATE TABLE authority_changes (
    subject bigint REFERENCES users, revision bigint, actor bigint NOT NULL REFERENCES users,
    previous text[] NOT NULL, granted text[] NOT NULL, changed_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY(subject,revision)
);
