CREATE TABLE authenticators(
 user_id bigint PRIMARY KEY REFERENCES users,
 sealed bytea NOT NULL,
 generation bigint NOT NULL DEFAULT nextval('entity_id'),
 pending_until timestamptz DEFAULT now()+interval '10 minutes',
 last_step bigint
);
CREATE TABLE login_factors(
 digest bytea PRIMARY KEY,user_id bigint NOT NULL REFERENCES users,
 generation bigint NOT NULL,expires_at timestamptz NOT NULL DEFAULT now()+interval '5 minutes'
);
CREATE INDEX second_step_expiry ON login_factors(expires_at);
CREATE TABLE login_consents(
 user_id bigint NOT NULL REFERENCES users, revision text NOT NULL,
 accepted_at timestamptz NOT NULL DEFAULT clock_timestamp(),
 PRIMARY KEY(user_id,revision)
);
CREATE TABLE first_identity_grants(
 user_id bigint PRIMARY KEY REFERENCES users, group_id bigint NOT NULL REFERENCES groups
);
