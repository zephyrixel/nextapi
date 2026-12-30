INSERT INTO platforms(id,name) VALUES (3,'openai'),(4,'claude'),(5,'gemini');

CREATE TABLE authorization_flows (
    state_digest bytea PRIMARY KEY,
    browser_digest bytea NOT NULL,
    provider text NOT NULL,
    verifier bytea NOT NULL,
    session_digest bytea REFERENCES sessions(digest) ON DELETE CASCADE,
    account_id bigint REFERENCES accounts,
    register boolean NOT NULL,
    expires_at timestamptz NOT NULL DEFAULT now()+interval '10 minutes',
    CHECK (account_id IS NULL OR session_digest IS NOT NULL),
    CHECK (NOT register OR session_digest IS NULL)
);
CREATE INDEX flow_expiry ON authorization_flows(expires_at);

CREATE TABLE external_identities (
    issuer text NOT NULL, subject text NOT NULL,
    user_id bigint NOT NULL REFERENCES users,
    PRIMARY KEY(issuer,subject), UNIQUE(user_id,issuer)
);

CREATE TABLE account_authorizations (
    account_id bigint PRIMARY KEY REFERENCES accounts,
    provider text NOT NULL, sealed bytea NOT NULL,
    expires_at timestamptz NOT NULL,
    generation bigint NOT NULL DEFAULT 1,
    leased_until timestamptz,
    checked_at timestamptz, health text NOT NULL DEFAULT 'unknown',
    next_check timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX authorization_due ON account_authorizations(next_check);
