-- Disposable comparison only. The live service uses ordered locking.
-- The fixture has fixed, sufficient capacity and does not exercise resizing.
CREATE TABLE physical_slot (
    account_id bigint NOT NULL, position integer NOT NULL,
    holder bigint, PRIMARY KEY(account_id,position)
);
INSERT INTO physical_slot(account_id,position)
    SELECT resource_id,n FROM capacity CROSS JOIN LATERAL generate_series(1,ceiling) n
    WHERE kind='account';
CREATE UNIQUE INDEX physical_holder ON physical_slot(holder) WHERE holder IS NOT NULL;

CREATE FUNCTION physical_claim() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE selected integer;
BEGIN
    IF NEW.kind='account' THEN
        SELECT position INTO selected FROM physical_slot
            WHERE account_id=NEW.resource_id AND holder IS NULL
            ORDER BY position LIMIT 1 FOR UPDATE SKIP LOCKED;
        IF selected IS NULL THEN RAISE EXCEPTION 'inconclusive claim'; END IF;
        UPDATE physical_slot SET holder=NEW.holder
            WHERE account_id=NEW.resource_id AND position=selected;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER physical_claim AFTER INSERT ON slot FOR EACH ROW EXECUTE FUNCTION physical_claim();

CREATE FUNCTION physical_release() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.kind='account' THEN
        UPDATE physical_slot SET holder=NULL WHERE holder=OLD.holder AND account_id=OLD.resource_id;
    END IF;
    RETURN OLD;
END $$;
CREATE TRIGGER physical_release AFTER DELETE ON slot FOR EACH ROW EXECUTE FUNCTION physical_release();
