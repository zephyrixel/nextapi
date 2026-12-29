-- Simulation has one fixed-size product. Text prices never match an image.
ALTER TABLE prices ADD COLUMN dimension text NOT NULL DEFAULT 'total_tokens'
    CHECK(dimension IN ('total_tokens','images'));
ALTER TABLE calls ADD COLUMN dimension text NOT NULL DEFAULT 'total_tokens'
    CHECK(dimension IN ('total_tokens','images'));
CREATE TABLE image_jobs (
    call_id bigint PRIMARY KEY REFERENCES calls, owner_id bigint NOT NULL REFERENCES users,
    grant_id bigint NOT NULL REFERENCES grants, group_id bigint NOT NULL REFERENCES groups,
    account_id bigint NOT NULL REFERENCES accounts, expires_at timestamptz NOT NULL,
    retain_until timestamptz NOT NULL, state text NOT NULL DEFAULT 'queued'
        CHECK(state IN ('queued','completed','cancelled','deleted')),
    output bytea, CHECK((state='completed')=(output IS NOT NULL)),
    CHECK(retain_until>expires_at AND octet_length(output)<=65536)
);
CREATE INDEX queued_owner ON image_jobs(owner_id) WHERE state='queued';
CREATE INDEX queued_account ON image_jobs(account_id) WHERE state='queued';
CREATE TRIGGER image_due AFTER INSERT ON image_jobs FOR EACH ROW EXECUTE FUNCTION announce_due();
