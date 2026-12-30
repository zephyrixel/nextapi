ALTER TABLE users
    ADD COLUMN display_name text,
    ADD COLUMN verified_email text UNIQUE,
    ADD COLUMN password_generation bigint NOT NULL DEFAULT 1;
CREATE INDEX registration_domains ON users (split_part(verified_email,'@',2))
    WHERE verified_email IS NOT NULL;

-- One active challenge per mailbox and purpose. The delivery envelope is
-- erased after successful handoff. The verifier itself is never recoverable.
CREATE TABLE email_challenges (
    id bigint PRIMARY KEY DEFAULT nextval('entity_id'),
    purpose text NOT NULL CHECK (purpose IN ('register','reset','login')),
    address text NOT NULL,
    subject bigint REFERENCES users,
    generation bigint,
    digest bytea UNIQUE NOT NULL,
    sealed bytea,
    issued_at timestamptz NOT NULL DEFAULT now(),
    due_at timestamptz NOT NULL DEFAULT now(),
    attempts integer NOT NULL DEFAULT 0,
    UNIQUE(address,purpose),
    CHECK ((purpose='register') = (subject IS NULL)),
    CHECK ((subject IS NULL) = (generation IS NULL))
);
CREATE INDEX email_expiry ON email_challenges(issued_at);
CREATE INDEX email_delivery ON email_challenges(due_at) WHERE sealed IS NOT NULL;
