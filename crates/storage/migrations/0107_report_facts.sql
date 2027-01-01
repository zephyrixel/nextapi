-- One usage fact per call, attributed to the UTC instant when it started.
-- A late decision changes this fact in place, rather than adding a second call.
CREATE VIEW report_calls AS
SELECT id,user_id,group_id,grant_id,model,dimension,state,amount,units,generation,
       output_attempt,ended,created_at,
       CASE WHEN dimension='total_tokens' AND state='settled' THEN units END AS settled_tokens
FROM calls;

CREATE OR REPLACE VIEW metered_calls AS
SELECT c.id,c.user_id,c.group_id,c.model,c.dimension,c.state,c.amount::text,c.units,
       o.input_units,o.service_tier,c.output_attempt IS NOT NULL AS bound,c.ended,c.created_at,o.cached_input
FROM report_calls c LEFT JOIN observations o ON o.attempt_id=c.output_attempt
    AND o.dimension='tokens' AND o.evidence_no=1;

-- Use each confirmed movement exactly once, on its own recognition day.
-- Refunded amounts stay in the original tender currency and use the frozen quote.
CREATE VIEW cashflow_events AS
SELECT o.paid_at AS recognized_at,e.currency,'receipt'::text AS kind,e.minor::numeric AS minor
FROM orders o JOIN external_checkouts e ON e.order_id=o.id
WHERE o.paid_at IS NOT NULL
UNION ALL
SELECT r.approved_at,e.currency,'refund',r.minor_units::numeric*e.minor/o.minor_units
FROM refunds r JOIN orders o ON o.id=r.order_id JOIN external_checkouts e ON e.order_id=o.id
WHERE r.settlement_id IS NOT NULL AND r.approved_at IS NOT NULL;

-- Both scheduled and requested rebuilds use this projection.
CREATE OR REPLACE FUNCTION replace_minute(b timestamptz) RETURNS void LANGUAGE plpgsql AS $$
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
   FROM report_calls c JOIN attempts a ON a.call_id=c.id AND a.ordinal=c.generation LEFT JOIN gateway_errors err ON err.call_id=c.id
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

-- Meter evidence and final attribution can change after the minute was materialized.
DROP TRIGGER track_usage ON calls;
CREATE TRIGGER track_usage AFTER UPDATE OF state, units, amount, generation ON calls
 FOR EACH ROW WHEN (NEW.state IN ('released','settled','review')
   AND (OLD.state,OLD.units,OLD.amount,OLD.generation)
       IS DISTINCT FROM (NEW.state,NEW.units,NEW.amount,NEW.generation))
 EXECUTE FUNCTION dirty_usage();
