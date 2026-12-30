CREATE TABLE ops_policy (
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
 revision bigint NOT NULL DEFAULT 1, passive boolean NOT NULL DEFAULT true,
 active boolean NOT NULL DEFAULT true, retention_days integer NOT NULL DEFAULT 30 CHECK(retention_days BETWEEN 30 AND 365),
 slow_ms integer NOT NULL DEFAULT 3000 CHECK(slow_ms BETWEEN 50 AND 600000),
 hidden_models text[] NOT NULL DEFAULT '{}',
 log_level text CHECK(log_level IN ('error','warn','info','debug')),
 log_until timestamptz, CHECK((log_until IS NULL)=(log_level IS NULL))
);
INSERT INTO ops_policy DEFAULT VALUES;

-- Source time is always UTC. A dirty minute is claimed before taking the
-- snapshot. Concurrent facts either join that snapshot or dirty it again.
CREATE TABLE dirty_minutes (bucket timestamptz PRIMARY KEY);
CREATE FUNCTION dirty_usage() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE stamp timestamptz;
BEGIN
 IF TG_TABLE_NAME='calls' THEN stamp:=NEW.created_at;
 ELSIF TG_TABLE_NAME='probe_samples' THEN stamp:=NEW.sampled_at;
 ELSE
   SELECT created_at INTO stamp FROM calls WHERE id=NEW.call_id;
   stamp:=coalesce(stamp,NEW.observed_at);
 END IF;
 INSERT INTO dirty_minutes VALUES(date_bin('1 min',stamp,'epoch')) ON CONFLICT DO NOTHING;
 RETURN NULL;
END $$;
CREATE TRIGGER track_usage AFTER UPDATE OF state ON calls
 FOR EACH ROW WHEN (NEW.state IN ('released','settled','review')) EXECUTE FUNCTION dirty_usage();
CREATE TRIGGER track_failure AFTER INSERT OR UPDATE OF cause ON gateway_errors FOR EACH ROW EXECUTE FUNCTION dirty_usage();
CREATE TRIGGER track_probe AFTER INSERT ON probe_samples FOR EACH ROW EXECUTE FUNCTION dirty_usage();
CREATE INDEX calls_by_time ON calls(created_at);
CREATE TABLE traffic_minutes (
 bucket timestamptz NOT NULL, source text NOT NULL, group_id bigint NOT NULL,
 user_id bigint NOT NULL, grant_id bigint NOT NULL, account_id bigint NOT NULL,
 model text NOT NULL, outcome text NOT NULL, latency integer NOT NULL,
 requests bigint NOT NULL, units bigint NOT NULL, billed ledger_amount NOT NULL, max_ms bigint NOT NULL,
 PRIMARY KEY(bucket,source,group_id,user_id,grant_id,account_id,model,outcome,latency)
) PARTITION BY RANGE(bucket);
CREATE TABLE traffic_partitions (month date PRIMARY KEY);
CREATE FUNCTION ensure_traffic_month(stamp timestamptz) RETURNS void LANGUAGE plpgsql AS $$
DECLARE start_day date:=date_trunc('month',stamp AT TIME ZONE 'UTC')::date;
BEGIN
 INSERT INTO traffic_partitions VALUES(start_day) ON CONFLICT DO NOTHING;
 IF FOUND THEN
  EXECUTE format('CREATE TABLE %I PARTITION OF traffic_minutes FOR VALUES FROM (%L) TO (%L)',
    'traffic_'||to_char(start_day,'YYYYMM'),start_day::timestamp AT TIME ZONE 'UTC',
    (start_day+interval '1 month') AT TIME ZONE 'UTC');
 END IF;
END $$;

-- Facts are joined on the call id, never on display names. Orphan errors
-- have their own branch and cannot increase the denominator twice.
CREATE FUNCTION replace_minute(b timestamptz) RETURNS void LANGUAGE plpgsql AS $$
DECLARE e timestamptz:=b+interval '1 minute';
BEGIN
 PERFORM ensure_traffic_month(b);
 DELETE FROM traffic_minutes WHERE bucket=b;
 INSERT INTO traffic_minutes
 WITH facts(source,group_id,user_id,grant_id,account_id,model,outcome,ms,units,billed) AS (
  SELECT 'passive',c.group_id,c.user_id,c.grant_id,a.account_id,c.model,
    coalesce(err.cause,CASE WHEN c.state='settled' THEN 'ok' ELSE coalesce(a.cause,c.state) END),
    greatest(0,coalesce(err.duration_ms,extract(epoch FROM (a.finished_at-c.created_at))*1000))::bigint,
    coalesce(c.units,0),coalesce(c.amount,0)
   FROM calls c JOIN attempts a ON a.call_id=c.id AND a.ordinal=c.generation LEFT JOIN gateway_errors err ON err.call_id=c.id
   WHERE c.created_at>=b AND c.created_at<e AND c.state IN ('review','settled','released')
  UNION ALL SELECT 'passive',x.group_id,x.user_id,x.grant_id,0,'',x.cause,x.duration_ms,0,0
   FROM gateway_errors x WHERE x.observed_at>=b AND x.observed_at<e AND NOT EXISTS(SELECT FROM calls WHERE id=x.call_id)
  UNION ALL SELECT 'active',0,0,0,p.account_id,'',CASE WHEN p.status='healthy' THEN 'ok' ELSE p.status END,p.duration_ms,0,0
   FROM probe_samples p WHERE p.sampled_at>=b AND p.sampled_at<e
 )
 SELECT b,source,group_id,user_id,grant_id,account_id,model,outcome,
   CASE WHEN ms<100 THEN 100 WHEN ms<500 THEN 500 WHEN ms<1000 THEN 1000 WHEN ms<3000 THEN 3000 WHEN ms<10000 THEN 10000 ELSE 0 END,
   count(*),sum(units),sum(billed),max(ms)
 FROM facts GROUP BY 2,3,4,5,6,7,8,9;
END $$;
CREATE TABLE cleanup_tasks (
 id bigint PRIMARY KEY, cutoff timestamptz NOT NULL, actor bigint NOT NULL REFERENCES users,
 status text NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','running','cancelled','done')),
 removed bigint NOT NULL DEFAULT 0, created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX cleanup_queue ON cleanup_tasks(id) WHERE status IN ('pending','running');
CREATE FUNCTION cleanup_page(task bigint) RETURNS void LANGUAGE plpgsql AS $$
DECLARE edge timestamptz; n bigint; delta bigint; old_month date;
BEGIN
 -- Run one bounded retention pass even when no operator task is queued.
 SELECT now()-make_interval(days=>retention_days) INTO STRICT edge FROM ops_policy;
 IF task IS NOT NULL THEN
   SELECT least(cutoff,edge) INTO edge FROM cleanup_tasks
     WHERE id=task AND status IN ('pending','running') FOR UPDATE;
   IF NOT FOUND THEN RETURN; END IF;
 END IF;
 SELECT month INTO old_month FROM traffic_partitions WHERE (month+interval '1 month') AT TIME ZONE 'UTC'<=edge ORDER BY month LIMIT 1;
 IF FOUND THEN
   SELECT count(*) INTO n FROM traffic_minutes WHERE bucket>=old_month::timestamp AT TIME ZONE 'UTC'
      AND bucket<(old_month+interval '1 month') AT TIME ZONE 'UTC';
   EXECUTE format('DROP TABLE %I','traffic_'||to_char(old_month,'YYYYMM'));
   DELETE FROM traffic_partitions WHERE month=old_month;
 ELSE n:=0; END IF;
 DELETE FROM traffic_minutes WHERE (tableoid,ctid) IN (SELECT tableoid,ctid FROM traffic_minutes WHERE bucket<edge LIMIT 500);
 GET DIAGNOSTICS delta=ROW_COUNT; n:=n+delta;
 DELETE FROM probe_samples WHERE id IN (SELECT id FROM probe_samples WHERE sampled_at<edge LIMIT 500);
 GET DIAGNOSTICS delta=ROW_COUNT; n:=n+delta;
 DELETE FROM gateway_errors WHERE call_id IN (SELECT call_id FROM gateway_errors WHERE observed_at<edge AND resolved_at IS NOT NULL LIMIT 500);
 GET DIAGNOSTICS delta=ROW_COUNT; n:=n+delta;
 IF task IS NOT NULL THEN
   UPDATE cleanup_tasks SET removed=removed+n,status=CASE WHEN n=0 AND old_month IS NULL THEN 'done' ELSE 'running' END WHERE id=task;
 ELSIF n>0 THEN
   INSERT INTO audit(actor,action,subject) SELECT administrator,'telemetry_expired',n FROM installation;
 END IF;
END $$;
