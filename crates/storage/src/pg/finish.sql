-- Caller holds the call root. A newer checkpoint incompatible with final
-- evidence yields no row and rolls back all debits in this transaction.
WITH attempt AS (
    UPDATE attempts SET acceptance=$2,cost=$3,cause=$4,finished_at=coalesce(finished_at,clock_timestamp())
    WHERE id=$1 AND ($5::bigint IS NULL OR NOT $14 OR NOT EXISTS (
        SELECT FROM observations WHERE attempt_id=$1 AND dimension=$10 AND source='checkpoint'
          AND (units>$5 OR service_tier IS DISTINCT FROM $15::text
            OR cached_input IS DISTINCT FROM $16::bigint OR (input_units IS NOT NULL AND input_units IS DISTINCT FROM $13::bigint))
    )) RETURNING id,call_id
), evidence AS (
    INSERT INTO observations(attempt_id,dimension,evidence_no,units,source,input_units,
                             service_tier,cached_input,cache_written)
    SELECT id,$10,1,$5,$6,$13,$15,$16,$17 FROM attempt WHERE $5::bigint IS NOT NULL
), done AS (
    UPDATE calls c SET state=$7,units=$5,amount=$8,
        output_attempt=CASE WHEN $9 THEN a.id ELSE c.output_attempt END
    FROM attempt a WHERE c.id=a.call_id
    RETURNING c.id,c.generation
), freed AS (
    DELETE FROM slot s USING done d WHERE s.holder=d.id AND s.generation=d.generation
      AND (s.kind='user' OR s.resource_id=capacity_owner($11)) AND ($7<>'review' OR NOT s.hold_until_confirmed)
), subscription AS (
    INSERT INTO settlements(business_kind,business_id,fee_kind,amount)
    SELECT 'call',id,'subscription',$12::numeric FROM done WHERE $12::numeric IS NOT NULL
) INSERT INTO outbox(source,kind) SELECT id,$7 FROM done RETURNING id
