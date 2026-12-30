-- The notice stays in deployment configuration. Keep only a content digest
-- and the confirming administrator, with one audit event per acknowledgement.
CREATE TABLE compliance_confirmations (
    id bigint PRIMARY KEY DEFAULT nextval('entity_id'),
    actor bigint NOT NULL REFERENCES users,
    notice_digest bytea NOT NULL CHECK(octet_length(notice_digest)=32),
    confirmed_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE(actor,notice_digest)
);
