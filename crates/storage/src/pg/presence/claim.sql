-- Recheck the address at claim time, including changes after inbox_delivery.
-- Keep the same eligibility predicate for expiry and for the limited, locked set.
WITH eligible AS NOT MATERIALIZED (
    SELECT i.id AS inbox_id, n.id AS destination, n.address, n.verified_at, i.kind
    FROM notification_addresses n JOIN users u ON u.id=n.user_id
    JOIN inbox i ON i.owner_id=u.id
    WHERE n.enabled AND u.enabled AND i.created_at>=n.verified_at
      AND i.created_at>now()-make_interval(hours=>$1)
), expired AS (
    DELETE FROM notification_deliveries d
    WHERE (d.attempts>=cardinality($2::int[]) AND d.due_at<=now())
       OR NOT EXISTS (SELECT FROM eligible e
                      WHERE (e.inbox_id,e.destination)=(d.inbox_id,d.destination))
), due AS (
    SELECT e.* FROM notification_deliveries d JOIN eligible e USING(inbox_id,destination)
    WHERE d.due_at<=now() AND d.attempts<cardinality($2::int[])
    ORDER BY d.due_at,d.inbox_id,d.destination LIMIT 8 FOR UPDATE OF d SKIP LOCKED
)
UPDATE notification_deliveries d SET attempts=d.attempts+1,
    due_at=now()+make_interval(secs=>($2::int[])[d.attempts+1])
FROM due WHERE (d.inbox_id,d.destination)=(due.inbox_id,due.destination)
RETURNING d.inbox_id,d.destination,d.attempts,due.address,due.kind,due.verified_at
