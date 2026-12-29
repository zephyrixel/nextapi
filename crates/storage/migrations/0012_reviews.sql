-- Notifications are local to the simulation. A retry or a second replica
-- cannot insert the same transition twice.
CREATE TABLE notices (
    id bigint PRIMARY KEY DEFAULT nextval('entity_id'),
    owner_id bigint NOT NULL REFERENCES users,
    call_id bigint NOT NULL REFERENCES calls,
    kind text NOT NULL CHECK (kind IN ('review','released','settled','hold_expired')),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (call_id,kind)
);
CREATE INDEX notices_owner ON notices(owner_id,id DESC);
-- Review creation precedes the call update, so the call is the event source.
CREATE FUNCTION review_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO notices(owner_id,call_id,kind) VALUES(NEW.user_id,NEW.id,NEW.state)
        ON CONFLICT DO NOTHING;
    RETURN NEW;
END $$;
CREATE TRIGGER review_change AFTER UPDATE OF state ON calls FOR EACH ROW
    WHEN (OLD.state IS DISTINCT FROM NEW.state AND (OLD.state='review' OR NEW.state='review'))
    EXECUTE FUNCTION review_change();

CREATE TABLE window_repairs (
    id bigint PRIMARY KEY, window_id bigint NOT NULL REFERENCES quota_windows,
    old_used ledger_amount NOT NULL, old_held ledger_amount NOT NULL,
    new_used ledger_amount NOT NULL, new_held ledger_amount NOT NULL
);
ALTER TABLE work ADD COLUMN status text NOT NULL DEFAULT 'ready'
    CHECK(status IN ('ready','uncertain','review'));
CREATE INDEX work_due ON work(action_kind,available_at,id) WHERE status='ready';
