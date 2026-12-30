ALTER TABLE credit_vouchers
 ADD COLUMN concurrency integer CHECK(concurrency BETWEEN 1 AND 1000),
 ADD COLUMN group_id bigint REFERENCES groups,
 ADD COLUMN days integer CHECK(days BETWEEN 1 AND 366),
 ADD COLUMN subscription_id bigint REFERENCES subscriptions,
 ADD CHECK ((group_id IS NULL)=(days IS NULL)),
 ADD CHECK (num_nonnulls(group_id,concurrency)<=1 AND (NOT registration_only OR num_nonnulls(group_id,concurrency)=0)),
 ADD CHECK (concurrency IS NULL OR value=concurrency);

-- Replace the original cash-only redemption invariant, keeping immutable settlements.
DO $$
DECLARE old_check name;
BEGIN
 SELECT conname INTO STRICT old_check FROM pg_constraint
 WHERE conrelid='credit_vouchers'::regclass AND contype='c'
 AND pg_get_constraintdef(oid) LIKE '%settlement_id IS NULL%';
 EXECUTE format('ALTER TABLE credit_vouchers DROP CONSTRAINT %I',old_check);
END $$;
ALTER TABLE credit_vouchers
 ADD CHECK ((settlement_id IS NOT NULL)=(redeemed_by IS NOT NULL AND concurrency IS NULL AND group_id IS NULL)),
 ADD CHECK ((subscription_id IS NOT NULL)=(redeemed_by IS NOT NULL AND group_id IS NOT NULL));
