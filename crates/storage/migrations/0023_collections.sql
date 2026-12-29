-- Only loopback simulation is available. The rail's transaction is durable
-- before notification or merchant reconciliation can observe it.
CREATE TABLE simulated_instances (
    id bigint PRIMARY KEY, method text NOT NULL UNIQUE
);
INSERT INTO simulated_instances VALUES (1,'simulated'),(2,'easypay'),(3,'alipay'),
    (4,'wxpay_native'),(5,'wxpay_jsapi'),(6,'stripe'),(7,'airwallex');
ALTER TABLE orders ADD FOREIGN KEY(instance_id) REFERENCES simulated_instances;
ALTER TABLE orders ADD COLUMN cancelled_at timestamptz;
CREATE TABLE simulated_captures (
    order_id bigint PRIMARY KEY REFERENCES orders,
    instance_id bigint NOT NULL REFERENCES simulated_instances,
    transaction_id bigint NOT NULL DEFAULT nextval('entity_id'),
    minor_units bigint NOT NULL CHECK(minor_units>0),
    currency currency_code NOT NULL CHECK(currency='USD'),
    captured_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE(instance_id,transaction_id)
);
INSERT INTO simulated_captures(order_id,instance_id,transaction_id,minor_units,currency,captured_at)
    SELECT order_id,instance_id,transaction_id,minor_units,'USD',received_at FROM receipts;
CREATE UNIQUE INDEX one_receipt ON receipts(order_id);
