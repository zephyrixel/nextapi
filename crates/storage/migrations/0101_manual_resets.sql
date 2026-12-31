-- Claim before egress. An interrupted exchange remains indeterminate.
CREATE TABLE manual_resets (
    id bigint PRIMARY KEY,
    account_id bigint NOT NULL REFERENCES accounts,
    ticket text NOT NULL UNIQUE,
    outcome text NOT NULL DEFAULT 'review' CHECK(outcome IN
        ('review','reset','already_used','not_limited','cooldown','ineligible')),
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX manual_reset_pending ON manual_resets(account_id) WHERE outcome='review';
