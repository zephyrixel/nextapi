ALTER TABLE refunds ADD COLUMN checked_at timestamptz;
CREATE INDEX pending_refund_checks ON refunds(checked_at NULLS FIRST, action_id)
    WHERE action_id IS NOT NULL AND settlement_id IS NULL AND declined_at IS NULL;
