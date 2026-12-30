ALTER TABLE accounts ADD COLUMN proxy_name text,
    ADD COLUMN probe_seconds integer CHECK (probe_seconds BETWEEN 60 AND 600),
    ADD COLUMN paused_until timestamptz;
ALTER TABLE account_authorizations ADD COLUMN proposed_models text[],
    ADD COLUMN sampled_models_at timestamptz,
    ADD COLUMN enabled_models text[];

CREATE TABLE probe_samples (
    id bigint PRIMARY KEY DEFAULT nextval('entity_id'),
    account_id bigint NOT NULL REFERENCES account_authorizations ON DELETE CASCADE,
    sampled_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    origin text NOT NULL CHECK(origin IN ('scheduled','manual','refresh')),
    status text NOT NULL, duration_ms integer NOT NULL CHECK(duration_ms>=0),
    proxy_name text, directory_status text NOT NULL,
    quota_source text, remaining integer CHECK(remaining BETWEEN 0 AND 100),
    resets_at timestamptz
);
CREATE INDEX probe_history ON probe_samples(account_id,id DESC);
CREATE INDEX probe_age ON probe_samples(sampled_at);

CREATE OR REPLACE VIEW inference_routes AS
SELECT a.*,r.model
FROM inference_accounts a JOIN routes r ON r.group_id=a.group_id
JOIN accounts owner ON owner.id=a.id
LEFT JOIN account_authorizations auth ON auth.account_id=a.id
WHERE (owner.paused_until IS NULL OR owner.paused_until<=now())
 AND (auth.enabled_models IS NULL OR r.model=ANY(auth.enabled_models))
 AND NOT EXISTS (
    SELECT FROM model_pauses p WHERE p.account_id=a.id AND p.model=r.model
        AND (p.retry_at IS NULL OR p.retry_at>now())
);
