-- A replay key remains unique after archiving. Cold rows are excluded from
-- the hot actor index, never removed from the uniqueness domain.
ALTER TABLE operations ADD COLUMN completed_at timestamptz NOT NULL DEFAULT now();
ALTER TABLE operations ADD COLUMN archived_at timestamptz;
CREATE INDEX live_operations ON operations(principal_id,completed_at) WHERE archived_at IS NULL;
CREATE TABLE projection_repairs (
    id bigint PRIMARY KEY, owner_id bigint NOT NULL REFERENCES wallets,
    old_booked ledger_amount NOT NULL, old_held ledger_amount NOT NULL,
    new_booked ledger_amount NOT NULL, new_held ledger_amount NOT NULL
);
CREATE VIEW quota_reconciliation AS
    SELECT w.id, w.used,w.held,coalesce(e.net,0) expected_used,coalesce(h.locked,0) expected_held
    FROM quota_windows w
    LEFT JOIN (SELECT window_id,sum(charge) net FROM window_entries GROUP BY window_id) e ON e.window_id=w.id
    LEFT JOIN (SELECT window_id,sum(amount) locked FROM holds JOIN hold_lines ON id=hold_id
               WHERE active AND window_id IS NOT NULL GROUP BY window_id) h ON h.window_id=w.id;
