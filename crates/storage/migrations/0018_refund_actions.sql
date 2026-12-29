-- One action at a time per order. Previously settled requests have no
-- action_id and remain final. Minor units are USD cents for this product.
ALTER TABLE refunds
    ADD COLUMN action_id bigint UNIQUE,
    ADD COLUMN approval_reason text,
    ADD COLUMN declined_at timestamptz,
    ADD CONSTRAINT refund_decision CHECK (declined_at IS NULL OR
        (settlement_id IS NULL AND action_id IS NOT NULL)),
    ADD CONSTRAINT refund_approval CHECK (action_id IS NULL OR
        (approver_id IS NOT NULL AND approval_reason IS NOT NULL));
CREATE UNIQUE INDEX refund_pending ON refunds(order_id)
    WHERE action_id IS NOT NULL AND settlement_id IS NULL AND declined_at IS NULL;

-- An accepted action is not evidence of a refund. The simulator records
-- a separate observation. No row means unknown, never a reason to resend.
CREATE TABLE simulated_refund_results (
    action_id bigint PRIMARY KEY REFERENCES refunds(action_id),
    returned boolean NOT NULL,
    observed_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE FUNCTION refund_due() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('nextapi_due','0');
    RETURN NEW;
END $$;
CREATE TRIGGER refund_expected AFTER INSERT ON work FOR EACH ROW
    WHEN (NEW.action_kind='refund') EXECUTE FUNCTION refund_due();
CREATE TRIGGER refund_observed AFTER INSERT ON simulated_refund_results
    FOR EACH ROW EXECUTE FUNCTION refund_due();

CREATE OR REPLACE VIEW wallet_reconciliation AS
    SELECT w.owner_id,w.booked,w.held,coalesce(e.net,0) expected_booked,coalesce(h.locked,0) expected_held
    FROM wallets w
    LEFT JOIN (SELECT owner_id,sum(change) net FROM entries GROUP BY owner_id) e USING(owner_id)
    LEFT JOIN (SELECT owner_id,sum(amount) locked FROM (
        SELECT owner_id,amount FROM holds JOIN hold_lines ON id=hold_id
            WHERE active AND owner_id IS NOT NULL
        UNION ALL
        SELECT o.owner_id,r.minor_units/100::numeric FROM refunds r JOIN orders o ON o.id=r.order_id
            WHERE r.action_id IS NOT NULL AND r.settlement_id IS NULL AND r.declined_at IS NULL
    ) active_holds GROUP BY owner_id) h USING(owner_id);
