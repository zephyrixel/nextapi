CREATE TABLE passkey_users(
 user_id bigint PRIMARY KEY REFERENCES users, handle bytea NOT NULL UNIQUE CHECK(octet_length(handle)=16)
);
CREATE TABLE passkeys(
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'), user_id bigint NOT NULL REFERENCES passkey_users,
 credential_id bytea UNIQUE NOT NULL, public_data jsonb NOT NULL, rp text NOT NULL,
 name text NOT NULL, used_at timestamptz, revision bigint NOT NULL DEFAULT 1
);
CREATE INDEX passkey_owner ON passkeys(user_id,rp);
CREATE TABLE passkey_ceremonies(
 digest bytea PRIMARY KEY, user_id bigint NOT NULL REFERENCES users,
 generation bigint NOT NULL, revision bigint NOT NULL, origin text NOT NULL,
 registration_session bytea REFERENCES sessions(digest) ON DELETE CASCADE,
 state jsonb NOT NULL, expires_at timestamptz NOT NULL DEFAULT now()+interval '3 minutes'
);
CREATE INDEX ceremony_expiry ON passkey_ceremonies(expires_at);

ALTER TABLE email_challenges DROP CONSTRAINT email_challenges_purpose_check,
 ADD CHECK(purpose IN ('register','login','reset','bind','notify'));
CREATE TABLE notification_addresses(
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'),user_id bigint NOT NULL REFERENCES users,
 address text NOT NULL, enabled boolean NOT NULL DEFAULT true,
 verified_at timestamptz NOT NULL DEFAULT now(), unsubscribed_at timestamptz,
 UNIQUE(user_id,address),CHECK(NOT enabled OR unsubscribed_at IS NULL)
);
CREATE TABLE notification_deliveries(
 inbox_id bigint REFERENCES inbox ON DELETE CASCADE,
 destination bigint REFERENCES notification_addresses ON DELETE CASCADE,
 due_at timestamptz NOT NULL DEFAULT now(), attempts integer NOT NULL DEFAULT 0,
 PRIMARY KEY(inbox_id,destination)
);
CREATE INDEX delivery_due ON notification_deliveries(due_at);
CREATE FUNCTION notify_mailboxes() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 INSERT INTO notification_deliveries(inbox_id,destination)
 SELECT NEW.id,id FROM notification_addresses WHERE user_id=NEW.owner_id AND enabled;
 RETURN NULL;
END $$;
CREATE TRIGGER inbox_delivery AFTER INSERT ON inbox FOR EACH ROW EXECUTE FUNCTION notify_mailboxes();

CREATE TABLE organization_identities(
 issuer text NOT NULL, subject text NOT NULL, organization text NOT NULL,
 attributes jsonb NOT NULL, synced_at timestamptz NOT NULL DEFAULT now(),
 PRIMARY KEY(issuer,subject), FOREIGN KEY(issuer,subject) REFERENCES external_identities ON DELETE CASCADE
);
