-- An explicit opt-in is an authorization to spend, not evidence of spend.
-- Only a provider-reported cumulative amount may populate consumed.
CREATE TABLE ai_credit_permissions(
    attempt_id bigint PRIMARY KEY REFERENCES attempts,
    credit_type text NOT NULL CHECK(credit_type='GOOGLE_ONE_AI'),
    consumed numeric CHECK(consumed>=0),
    recorded_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
