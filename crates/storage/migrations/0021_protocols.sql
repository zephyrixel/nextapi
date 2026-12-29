INSERT INTO platforms VALUES (2,'compatible');
ALTER TABLE channels DROP CONSTRAINT channels_platform_check;
ALTER TABLE accounts ADD COLUMN platform text NOT NULL DEFAULT 'simulated' REFERENCES platforms(name);

-- Group membership is the routing boundary for both the catalog and B.
CREATE FUNCTION match_platform() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (SELECT FROM accounts a JOIN channels c ON a.platform=c.platform
        WHERE a.id=NEW.account_id AND c.group_id=NEW.group_id) THEN
        RAISE EXCEPTION 'incompatible platform' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER check_platform BEFORE INSERT OR UPDATE ON account_groups
    FOR EACH ROW EXECUTE FUNCTION match_platform();

-- Claim the client turn in A. No request body, credentials or tool arguments
-- are persisted. A repeated or changed payload under the same id is rejected.
CREATE TABLE socket_turns (
    grant_id bigint REFERENCES grants, turn_digest bytea CHECK(octet_length(turn_digest)=32),
    call_id bigint NOT NULL UNIQUE REFERENCES calls, PRIMARY KEY(grant_id,turn_digest)
);
