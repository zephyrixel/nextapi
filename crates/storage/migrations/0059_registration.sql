-- An invitation is a single-use credit restricted to the signup transaction.
ALTER TABLE credit_vouchers
    ADD COLUMN registration_only boolean NOT NULL DEFAULT false,
    ADD CHECK (NOT registration_only OR beneficiary IS NULL);
CREATE TABLE registration_consents (
    user_id bigint PRIMARY KEY REFERENCES users,
    revision text NOT NULL,
    accepted_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
