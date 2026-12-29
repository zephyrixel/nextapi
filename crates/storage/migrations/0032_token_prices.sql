-- The existing token tariff becomes the input rate when an output rate is
-- supplied. Both rates share one denominator, factor set and validity interval.
ALTER TABLE prices ADD COLUMN output_unit_price ledger_amount
    CHECK (output_unit_price IS NULL OR
           (dimension='total_tokens' AND output_unit_price>0 AND cardinality(steps)=0));

-- Retain the exact decomposition from the same attempt and evidence number.
-- Old observations cannot establish an input count.
ALTER TABLE observations ADD COLUMN input_units bigint
    CHECK (input_units IS NULL OR (dimension='tokens' AND input_units BETWEEN 0 AND units));

CREATE OR REPLACE VIEW review_details AS
SELECT r.call_id, r.reason, r.created_at, r.resolved_at IS NOT NULL AS resolved,
       last_meter.units AS confirmed_units, last_meter.input_units AS confirmed_input,
       p.output_unit_price IS NOT NULL AS requires_input
FROM reviews r JOIN calls c ON c.id=r.call_id
JOIN quotes q ON q.id=c.id JOIN prices p ON p.id=q.price_id
LEFT JOIN LATERAL (
    SELECT units,input_units FROM observations
    WHERE attempt_id=c.output_attempt AND dimension='tokens' AND source='checkpoint'
    ORDER BY evidence_no DESC LIMIT 1
) last_meter ON true;
