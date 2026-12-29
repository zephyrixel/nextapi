-- A platform quota is an absolute cache snapshot, never an increment.
-- Bind the independently supplied Redis cut to the immutable run manifest.
ALTER TABLE migration_runs ADD COLUMN quota_watermark text
    CHECK (quota_watermark ~ '^[0-9]+-[0-9]+$');

CREATE TABLE migration_quota_flush (
    run_id bigint REFERENCES migration_runs,
    source_id text NOT NULL CHECK (source_id ~ '^platform/[0-9]+$'),
    watermark text NOT NULL,
    user_id bigint NOT NULL,
    platform text NOT NULL,
    daily_window_start timestamptz, weekly_window_start timestamptz, monthly_window_start timestamptz,
    daily_usage_usd numeric NOT NULL CHECK (daily_usage_usd>=0),
    weekly_usage_usd numeric NOT NULL CHECK (weekly_usage_usd>=0),
    monthly_usage_usd numeric NOT NULL CHECK (monthly_usage_usd>=0),
    PRIMARY KEY (run_id,source_id), UNIQUE (run_id,user_id,platform)
);
CREATE TRIGGER guard_quota_flush BEFORE INSERT OR UPDATE OR DELETE ON migration_quota_flush
    FOR EACH ROW EXECUTE FUNCTION guard_snapshot();

-- shadow_transfer already holds the partition FOR UPDATE. Compare typed
-- facts in both directions before sealing. Equal counts cannot hide swaps.
CREATE FUNCTION check_quota_flush() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    cut text;
BEGIN
    SELECT quota_watermark INTO STRICT cut FROM migration_runs WHERE id=NEW.run_id;
    IF EXISTS (
        WITH captured AS (
            SELECT * FROM migration_quota_flush WHERE run_id=NEW.run_id
        ), written AS (
            SELECT s.source_id, s.facts, q.* FROM migration_source s
            CROSS JOIN LATERAL jsonb_to_record(s.facts) AS q(
                id bigint, user_id bigint, platform text,
                daily_window_start timestamptz, weekly_window_start timestamptz, monthly_window_start timestamptz,
                daily_usage_usd numeric, weekly_usage_usd numeric, monthly_usage_usd numeric)
            WHERE s.run_id=NEW.run_id AND s.kind='limits' AND s.source_id LIKE 'platform/%'
        )
        SELECT FROM captured c FULL JOIN written w USING (source_id)
        WHERE c.source_id IS NULL OR w.source_id IS NULL OR c.watermark IS DISTINCT FROM cut
           OR NOT w.facts ?& ARRAY['daily_window_start','weekly_window_start','monthly_window_start']
           OR w.source_id IS DISTINCT FROM 'platform/' || w.id
           OR (c.user_id,c.platform,c.daily_window_start,c.weekly_window_start,c.monthly_window_start,
               c.daily_usage_usd,c.weekly_usage_usd,c.monthly_usage_usd)
              IS DISTINCT FROM
              (w.user_id,w.platform,w.daily_window_start,w.weekly_window_start,w.monthly_window_start,
               w.daily_usage_usd,w.weekly_usage_usd,w.monthly_usage_usd)
    ) OR (cut IS NOT NULL AND NOT EXISTS (SELECT FROM migration_quota_flush WHERE run_id=NEW.run_id))
    THEN RAISE EXCEPTION 'unconfirmed platform quota flush' USING ERRCODE='P1003'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER check_quota_flush BEFORE INSERT ON migration_handover
    -- Also check a frozen run that predates this migration before release.
    FOR EACH ROW WHEN (NEW.previous_writer='legacy' OR NEW.next_writer='nextapi')
    EXECUTE FUNCTION check_quota_flush();
