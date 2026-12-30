-- Keep every schedule and record the exact revision and effective price on A.
CREATE TABLE tariffs (
 group_id bigint REFERENCES groups, revision bigint, usage_only boolean NOT NULL,
 enforce_grant_window boolean NOT NULL, effective_at timestamptz NOT NULL DEFAULT clock_timestamp(),
 PRIMARY KEY(group_id,revision), CHECK(usage_only OR enforce_grant_window)
);
CREATE TABLE tariff_periods (
 group_id bigint, revision bigint, layer text CHECK(layer IN ('group','channel')),
 zone text NOT NULL, weekdays boolean NOT NULL,
 start_minute integer CHECK(start_minute BETWEEN 0 AND 1439),
 end_minute integer NOT NULL CHECK(end_minute BETWEEN 0 AND 1440),
 factor ledger_amount NOT NULL CHECK(factor BETWEEN 0.01 AND 100),
 PRIMARY KEY(group_id,revision,layer,start_minute),
 FOREIGN KEY(group_id,revision) REFERENCES tariffs,
 CHECK(start_minute<>end_minute)
);
ALTER TABLE quotes ADD COLUMN usage_only boolean NOT NULL DEFAULT false,
 ADD COLUMN tariff_revision bigint, ADD COLUMN enforce_grant_window boolean NOT NULL DEFAULT true;

CREATE FUNCTION tariff_at(gid bigint, at_time timestamptz)
RETURNS TABLE(revision bigint,usage_only boolean,enforce_grant_window boolean,factor numeric)
LANGUAGE sql STABLE AS $$
 WITH current_plan AS (SELECT * FROM tariffs WHERE group_id=gid AND effective_at<=at_time ORDER BY revision DESC LIMIT 1),
 local_periods AS (
   SELECT p.*,at_time AT TIME ZONE p.zone local_time FROM tariff_periods p JOIN current_plan USING(group_id,revision)
 ), applied AS (
   SELECT * FROM local_periods CROSS JOIN LATERAL
    (SELECT extract(hour FROM local_time)*60+extract(minute FROM local_time) m) t
   WHERE (NOT weekdays OR extract(isodow FROM
       CASE WHEN end_minute<start_minute AND m<end_minute THEN local_time-interval '1 day' ELSE local_time END)<6)
   AND CASE WHEN start_minute<end_minute THEN m>=start_minute AND m<end_minute
     ELSE m>=start_minute OR m<end_minute END
 )
 SELECT c.revision,coalesce(c.usage_only,false),coalesce(c.enforce_grant_window,true),
   coalesce((SELECT factor FROM applied WHERE layer='group'),1)*
   coalesce((SELECT factor FROM applied WHERE layer='channel'),1)
 FROM (VALUES(1)) singleton(x) LEFT JOIN current_plan c ON true
$$;

-- Always preserve hard platform/account limits. A site may additionally
-- meter the grant's budget. No subscription or wallet is selected here.
CREATE FUNCTION reserve_usage(p_window bigint, amount numeric, p_grant bigint,p_group bigint,p_account bigint)
RETURNS TABLE(subscription bigint,windows bigint[]) LANGUAGE plpgsql AS $$
DECLARE affected integer; at_time timestamptz;
BEGIN
 windows := hard_windows(CASE WHEN (SELECT enforce_grant_window FROM tariff_at(p_group,now())) THEN p_grant END,p_group,p_account);
 IF p_window IS NOT NULL THEN windows := array_append(windows,p_window); END IF;
 IF cardinality(windows)>0 THEN
   PERFORM id FROM quota_windows WHERE id=ANY(windows) ORDER BY id FOR UPDATE;
   at_time:=clock_timestamp();
   UPDATE quota_windows SET held=held+amount WHERE id=ANY(windows)
     AND used+held+amount<=ceiling AND starts_at<=at_time AND (ends_at IS NULL OR at_time<ends_at);
   GET DIAGNOSTICS affected=ROW_COUNT;
   IF affected<>cardinality(windows) THEN RETURN; END IF;
 END IF;
 RETURN NEXT;
END $$;
