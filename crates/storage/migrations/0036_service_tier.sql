-- A confirmed Flex response can only lower the frozen token tariff.
-- Neither a request preference nor a later price can supply this evidence.
ALTER TABLE prices ADD COLUMN flex_multiplier ledger_amount
    CHECK (flex_multiplier IS NULL OR
           (dimension='total_tokens' AND flex_multiplier>0 AND flex_multiplier<=1));

ALTER TABLE observations ADD COLUMN service_tier text
    CHECK (service_tier IS NULL OR
           (dimension='tokens' AND service_tier IN ('default','flex','priority')));

CREATE OR REPLACE VIEW review_details AS
SELECT r.call_id, r.reason, r.created_at, r.resolved_at IS NOT NULL AS resolved,
       last_meter.units AS confirmed_units, last_meter.input_units AS confirmed_input,
       p.output_unit_price IS NOT NULL AS requires_input, last_meter.service_tier AS confirmed_tier
FROM reviews r JOIN calls c ON c.id=r.call_id
JOIN quotes q ON q.id=c.id JOIN prices p ON p.id=q.price_id
LEFT JOIN LATERAL (
    SELECT units,input_units,service_tier FROM observations
    WHERE attempt_id=c.output_attempt AND dimension='tokens' AND source='checkpoint'
    ORDER BY evidence_no DESC LIMIT 1
) last_meter ON true;

CREATE VIEW metered_calls AS
SELECT c.id,c.user_id,c.group_id,c.model,c.dimension,c.state,c.amount::text,c.units,
       o.input_units,o.service_tier,c.output_attempt IS NOT NULL AS bound,c.ended,c.created_at
FROM calls c LEFT JOIN observations o ON o.attempt_id=c.output_attempt
    AND o.dimension='tokens' AND o.evidence_no=1;
