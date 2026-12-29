-- Probe the active windows together. A hit must not attempt an INSERT or
-- allocate a new entity id. The caller still locks all funds in id order.
CREATE OR REPLACE FUNCTION hard_windows(p_grant bigint,p_group bigint,p_account bigint)
RETURNS bigint[] LANGUAGE plpgsql AS $$
DECLARE
    platform_id bigint;
    at_time timestamptz;
    rule record;
    chosen bigint;
    ids bigint[] := '{}';
BEGIN
    -- A/B hold the grant and account roots. Policy writers lock their root
    -- exclusively, so read the rules in a new statement after this lock.
    IF p_group IS NOT NULL THEN
        SELECT p.id INTO STRICT platform_id FROM platforms p JOIN channels c ON p.name=c.platform
            WHERE c.group_id=p_group FOR SHARE OF p;
    END IF;
    at_time := clock_timestamp();
    FOR rule IN
        WITH rules AS (
            SELECT l.*, CASE dimension WHEN '5h' THEN interval '5 hours'
                WHEN 'day' THEN interval '24 hours' ELSE interval '168 hours' END AS span
            FROM hard_limits l
            WHERE (scope_kind='invocation' AND scope_id=p_grant)
               OR (scope_kind='account' AND scope_id=p_account)
               OR (scope_kind='platform' AND scope_id=platform_id)
        )
        SELECT r.*, date_bin(r.span,at_time,r.anchor) AS boundary, w.id AS existing
        FROM rules r LEFT JOIN quota_windows w
          ON (w.scope_kind,w.scope_id,w.dimension,w.generation,w.starts_at)=
             (r.scope_kind,r.scope_id,r.dimension,r.id,date_bin(r.span,at_time,r.anchor))
        ORDER BY r.id
    LOOP
        chosen := rule.existing;
        IF chosen IS NULL THEN
            INSERT INTO quota_windows(scope_kind,scope_id,dimension,generation,starts_at,ends_at,anchor,ceiling)
                VALUES(rule.scope_kind,rule.scope_id,rule.dimension,rule.id,rule.boundary,
                       rule.boundary+rule.span,rule.anchor,rule.ceiling)
                ON CONFLICT DO NOTHING RETURNING id INTO chosen;
            IF NOT FOUND THEN
                -- Another admission just created it. READ COMMITTED needs
                -- a fresh snapshot after waiting on the unique index.
                SELECT id INTO STRICT chosen FROM quota_windows
                  WHERE (scope_kind,scope_id,dimension,generation,starts_at)=
                        (rule.scope_kind,rule.scope_id,rule.dimension,rule.id,rule.boundary);
            END IF;
        END IF;
        ids := array_append(ids,chosen);
    END LOOP;
    RETURN ids;
END $$;
