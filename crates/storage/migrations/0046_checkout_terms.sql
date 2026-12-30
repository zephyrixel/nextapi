-- Preserve the original fixed product for checkouts issued before this change.
ALTER TABLE external_checkouts
    ADD COLUMN product_id text NOT NULL DEFAULT 'balance',
    ADD COLUMN product_revision text NOT NULL DEFAULT '1',
    ADD COLUMN title text NOT NULL DEFAULT 'NextAPI',
    ADD COLUMN principal_minor bigint NOT NULL DEFAULT 10000 CHECK (principal_minor>0),
    ADD COLUMN bonus_minor bigint NOT NULL DEFAULT 0 CHECK (bonus_minor BETWEEN 0 AND principal_minor),
    ADD COLUMN rate_ppm bigint NOT NULL DEFAULT 0 CHECK (rate_ppm>=0),
    ADD COLUMN fee_bps integer NOT NULL DEFAULT 0 CHECK (fee_bps BETWEEN 0 AND 10000),
    ADD COLUMN timeout_minutes integer NOT NULL DEFAULT 30 CHECK (timeout_minutes BETWEEN 1 AND 1440),
    ADD COLUMN issued_on date;
UPDATE external_checkouts e SET issued_on=(o.created_at AT TIME ZONE 'UTC')::date,
    product_revision=e.revision::text FROM orders o WHERE o.id=e.order_id;
ALTER TABLE external_checkouts ALTER COLUMN issued_on SET NOT NULL;
CREATE INDEX checkout_load ON external_checkouts(instance_id,issued_on,revision) INCLUDE (minor);
