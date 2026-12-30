-- Keep the ledger principal in USD. The external tender is a frozen quote.
CREATE TABLE external_checkouts (
    order_id bigint PRIMARY KEY REFERENCES orders,
    instance_id bigint NOT NULL REFERENCES simulated_instances,
    merchant text NOT NULL, revision bigint NOT NULL CHECK(revision>0),
    currency currency_code NOT NULL, minor bigint NOT NULL CHECK(minor>0),
    remote text, sealed_action bytea,
    transaction_ref text, UNIQUE(instance_id,merchant,transaction_ref)
);
ALTER TABLE refunds ADD COLUMN dispatched_at timestamptz;
CREATE TABLE external_refund_results (
    action_id bigint PRIMARY KEY REFERENCES refunds(action_id),
    returned boolean NOT NULL,
    observed_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TRIGGER external_refund_observed AFTER INSERT ON external_refund_results
    FOR EACH ROW EXECUTE FUNCTION refund_due();
CREATE VIEW refund_results AS
    SELECT * FROM simulated_refund_results UNION ALL SELECT * FROM external_refund_results;
