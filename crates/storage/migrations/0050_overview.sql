CREATE INDEX calls_recent ON calls(created_at);
CREATE INDEX attempts_recent ON attempts(started_at);
CREATE INDEX orders_paid ON orders(paid_at) WHERE paid_at IS NOT NULL;
CREATE INDEX refunds_paid ON refunds(approved_at) WHERE approved_at IS NOT NULL;
CREATE INDEX membership_users ON memberships(group_id,user_id);

-- Overrides must not erase the configured membership limit.
ALTER TABLE memberships ADD COLUMN rpm_override integer CHECK (rpm_override BETWEEN 0 AND 1000000);
