-- Preserve the fixture invariant without relying on PostgreSQL's generated
-- constraint suffixes from earlier ALTER TABLE statements.
DO $$
DECLARE rule_name text;
BEGIN
    SELECT conname INTO STRICT rule_name FROM pg_constraint
      WHERE conrelid='image_jobs'::regclass AND contype='c'
        AND pg_get_constraintdef(oid) LIKE '%platform%openai%';
    EXECUTE format('ALTER TABLE image_jobs DROP CONSTRAINT %I',rule_name);
END $$;
ALTER TABLE image_jobs ADD CONSTRAINT image_jobs_provider_origin
    CHECK ((provider IS NOT NULL)=(platform IN ('openai','grok')));

CREATE TABLE grok_access(
    account_id bigint PRIMARY KEY REFERENCES account_authorizations ON DELETE CASCADE,
    authorization_generation bigint NOT NULL,
    media boolean NOT NULL DEFAULT false,
    team bytea, free_calls integer CHECK(free_calls>=0),
    reset_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX grok_team ON grok_access(team) WHERE team IS NOT NULL;
CREATE TABLE grok_usage(
    call_id bigint REFERENCES calls, account_id bigint REFERENCES accounts,
    started_at timestamptz NOT NULL DEFAULT clock_timestamp(), PRIMARY KEY(call_id,account_id)
);
CREATE INDEX grok_window ON grok_usage(account_id,started_at);
