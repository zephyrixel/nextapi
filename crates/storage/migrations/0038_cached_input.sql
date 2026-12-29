-- The offer is a discount within input, so the ordinary input/output
-- envelope remains a safe reservation even with no cache evidence.
ALTER TABLE prices ADD COLUMN cached_input_unit_price ledger_amount
    CHECK (cached_input_unit_price IS NULL OR (output_unit_price IS NOT NULL
           AND cached_input_unit_price>0 AND cached_input_unit_price<=unit_price));

ALTER TABLE observations ADD COLUMN cached_input bigint
    CHECK (cached_input IS NULL OR (dimension='tokens' AND input_units IS NOT NULL
           AND cached_input BETWEEN 0 AND input_units));

CREATE OR REPLACE VIEW review_details AS
SELECT r.call_id, r.reason, r.created_at, r.resolved_at IS NOT NULL AS resolved,
       last_meter.units AS confirmed_units, last_meter.input_units AS confirmed_input,
       p.output_unit_price IS NOT NULL AS requires_input, last_meter.service_tier AS confirmed_tier,
       last_meter.cached_input AS confirmed_cached_input
FROM reviews r JOIN calls c ON c.id=r.call_id
JOIN quotes q ON q.id=c.id JOIN prices p ON p.id=q.price_id
LEFT JOIN LATERAL (
    SELECT units,input_units,service_tier,cached_input FROM observations
    WHERE attempt_id=c.output_attempt AND dimension='tokens' AND source='checkpoint'
    ORDER BY evidence_no DESC LIMIT 1
) last_meter ON true;

CREATE OR REPLACE VIEW metered_calls AS
SELECT c.id,c.user_id,c.group_id,c.model,c.dimension,c.state,c.amount::text,c.units,
       o.input_units,o.service_tier,c.output_attempt IS NOT NULL AS bound,c.ended,c.created_at,o.cached_input
FROM calls c LEFT JOIN observations o ON o.attempt_id=c.output_attempt
    AND o.dimension='tokens' AND o.evidence_no=1;
