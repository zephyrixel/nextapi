-- Per-account serialization avoids sequence/commit ordering inversions.
CREATE TABLE candidate_versions (
    account_id bigint PRIMARY KEY REFERENCES accounts,
    revision bigint NOT NULL DEFAULT 1
);
CREATE TABLE candidate_events (
    account_id bigint REFERENCES accounts, revision bigint,
    emitted_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY(account_id,revision)
);
CREATE TABLE candidate_snapshots (
    account_id bigint PRIMARY KEY REFERENCES accounts, revision bigint NOT NULL,
    rebuilt_at timestamptz NOT NULL,
    groups bigint[] NOT NULL, enabled boolean NOT NULL, ceiling integer NOT NULL,
    models text[], generation bigint, health text, cost ledger_amount NOT NULL
);
CREATE FUNCTION candidate_changed() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE target bigint;
BEGIN
    IF TG_TABLE_NAME='accounts' THEN target:=NEW.id;
    ELSIF TG_TABLE_NAME='capacity' THEN
        IF NEW.kind<>'account' THEN RETURN NULL; END IF;
        target:=NEW.resource_id;
    ELSIF TG_OP='DELETE' THEN target:=OLD.account_id;
    ELSE target:=NEW.account_id;
    END IF;
    WITH changed AS (
        INSERT INTO candidate_versions(account_id) VALUES(target)
        ON CONFLICT(account_id) DO UPDATE SET revision=candidate_versions.revision+1
        RETURNING account_id,revision
    ) INSERT INTO candidate_events(account_id,revision) SELECT * FROM changed;
    RETURN NULL;
END $$;
CREATE TRIGGER candidate_edit AFTER INSERT OR UPDATE ON accounts FOR EACH ROW EXECUTE FUNCTION candidate_changed();
CREATE TRIGGER candidate_link AFTER INSERT OR DELETE ON account_groups FOR EACH ROW EXECUTE FUNCTION candidate_changed();
CREATE TRIGGER candidate_capacity AFTER INSERT OR UPDATE ON capacity FOR EACH ROW EXECUTE FUNCTION candidate_changed();
CREATE TRIGGER candidate_auth AFTER INSERT OR UPDATE OR DELETE ON account_authorizations FOR EACH ROW EXECUTE FUNCTION candidate_changed();
CREATE TRIGGER candidate_pause AFTER INSERT OR UPDATE OR DELETE ON model_pauses FOR EACH ROW EXECUTE FUNCTION candidate_changed();
INSERT INTO candidate_versions(account_id) SELECT id FROM accounts;
INSERT INTO candidate_events(account_id,revision) SELECT account_id,revision FROM candidate_versions;
CREATE INDEX candidate_due ON candidate_events(emitted_at);

-- Events carry invalidations only. Rebuild from one committed snapshot. A
-- lagging worker can neither overwrite a newer revision nor consume its event.
CREATE FUNCTION refresh_candidates(full_scan boolean) RETURNS bigint LANGUAGE sql AS $$
WITH due AS MATERIALIZED (
    SELECT account_id,revision FROM candidate_events ORDER BY emitted_at
    LIMIT 512 FOR UPDATE SKIP LOCKED
), targets AS (
    SELECT account_id FROM due UNION SELECT id FROM accounts WHERE full_scan
), applied AS (
    INSERT INTO candidate_snapshots
    SELECT a.id,v.revision,statement_timestamp(),
        ARRAY(SELECT group_id FROM account_groups WHERE account_id=a.id ORDER BY group_id),
        a.enabled,c.ceiling,h.enabled_models,h.generation,h.health,a.cost_multiplier
    FROM targets t JOIN candidate_versions v USING(account_id)
    JOIN accounts a ON a.id=t.account_id JOIN capacity c ON c.kind='account' AND c.resource_id=a.id
    LEFT JOIN account_authorizations h ON h.account_id=a.id ORDER BY a.id
    ON CONFLICT(account_id) DO UPDATE SET revision=excluded.revision,rebuilt_at=excluded.rebuilt_at,
        groups=excluded.groups,enabled=excluded.enabled,ceiling=excluded.ceiling,
        models=excluded.models,generation=excluded.generation,health=excluded.health,cost=excluded.cost
    WHERE candidate_snapshots.revision<excluded.revision OR (full_scan AND candidate_snapshots.revision=excluded.revision)
    RETURNING 1
), consumed AS (
    DELETE FROM candidate_events e USING due d WHERE (e.account_id,e.revision)=(d.account_id,d.revision)
) SELECT count(*) FROM applied
$$;
SELECT refresh_candidates(true);

ALTER TABLE groups ADD COLUMN min_margin_bps integer NOT NULL DEFAULT 0,
    ADD COLUMN buffer_bps integer NOT NULL DEFAULT 0,
    ADD CHECK(min_margin_bps>=0 AND buffer_bps>=0 AND min_margin_bps+buffer_bps<=10000);
ALTER TABLE memberships ADD COLUMN price_factor ledger_amount CHECK(price_factor>0 AND price_factor<=100);
ALTER TABLE prices ADD COLUMN basis text NOT NULL DEFAULT 'requested' CHECK(basis IN ('requested','upstream','channel')),
    ADD COLUMN basis_name text;
ALTER TABLE quotes ADD COLUMN price_factor ledger_amount NOT NULL DEFAULT 1,
    ADD COLUMN grant_revision bigint, ADD COLUMN affinity bytea;
CREATE INDEX affinity_lookup ON quotes(affinity,created_at DESC) WHERE affinity IS NOT NULL;
ALTER TABLE attempts ADD COLUMN first_output_at timestamptz;
