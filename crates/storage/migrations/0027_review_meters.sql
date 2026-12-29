-- Pull checkpoints are cumulative observations, never additional charges.
-- Read only the attempt which actually supplied the output.
CREATE VIEW review_details AS
SELECT r.call_id, r.reason, r.created_at, r.resolved_at IS NOT NULL AS resolved,
       (SELECT max(o.units) FROM observations o
        WHERE o.attempt_id=c.output_attempt AND o.dimension='tokens'
          AND o.source='checkpoint') AS confirmed_units
FROM reviews r JOIN calls c ON c.id=r.call_id;
