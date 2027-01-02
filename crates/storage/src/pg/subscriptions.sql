-- $4 selects a single historical plan. Pagination limits plans, never windows.
WITH plans AS (
    SELECT id,user_id,group_id,revision,valid_until,revoked_at IS NOT NULL revoked,timezone
    FROM subscriptions
    WHERE ($1::bigint IS NULL OR user_id=$1) AND ($2::bigint IS NULL OR group_id=$2)
      AND ($3::bigint IS NULL OR id<$3)
      AND CASE WHEN $4::bigint IS NULL THEN valid_until>now() ELSE id=$4 END
)
SELECT s.*, r.windows
FROM plans s CROSS JOIN LATERAL (
    SELECT array_agg(ROW(dimension,starts_at,ends_at,ceiling::text,used::text,held::text)
                     ORDER BY dimension) AS windows
    FROM quota_windows
    WHERE scope_kind='subscription' AND scope_id=s.id AND starts_at<=now() AND ends_at>now()
    HAVING $4 IS NOT NULL OR count(*)>0
) r
ORDER BY s.id DESC LIMIT 51
