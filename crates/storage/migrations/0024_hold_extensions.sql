-- Record accepted increases only. The quote remains immutable. Corrections,
-- releases and replays must not manufacture another reservation.
CREATE TABLE hold_extensions (
    hold_id bigint REFERENCES holds,
    previous_amount ledger_amount NOT NULL,
    new_amount ledger_amount NOT NULL CHECK(new_amount > previous_amount),
    recorded_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (hold_id, new_amount)
);

CREATE FUNCTION record_hold_extension() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO hold_extensions(hold_id,previous_amount,new_amount)
        VALUES(NEW.id,coalesce(OLD.extended_to,(SELECT reserved FROM quotes WHERE id=NEW.id)),NEW.extended_to);
    RETURN NEW;
END $$;

CREATE TRIGGER record_hold_extension AFTER UPDATE OF extended_to ON holds
    FOR EACH ROW WHEN (OLD.extended_to IS DISTINCT FROM NEW.extended_to)
    EXECUTE FUNCTION record_hold_extension();
