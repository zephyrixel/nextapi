CREATE TABLE refunds (
    id bigint PRIMARY KEY, order_id bigint NOT NULL REFERENCES orders, minor_units bigint NOT NULL CHECK(minor_units>0),
    reason text NOT NULL, requested_at timestamptz NOT NULL DEFAULT now(), approved_at timestamptz,
    approver_id bigint REFERENCES users, settlement_id bigint UNIQUE REFERENCES settlements,
    CHECK ((approved_at IS NULL)=(settlement_id IS NULL))
);
CREATE INDEX order_refunds ON refunds(order_id,id);
