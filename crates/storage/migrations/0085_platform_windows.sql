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
    -- The selected account takes precedence, including on retries. Probes
    -- may request just the group's platform or just the grant's windows.
    IF p_account IS NOT NULL THEN
        SELECT p.id INTO STRICT platform_id FROM platforms p JOIN accounts a ON p.name=a.platform
            WHERE a.id=p_account FOR SHARE OF p;
    ELSIF p_group IS NOT NULL THEN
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

-- Only upstream windows move. Original user funds stay reserved.
CREATE OR REPLACE FUNCTION adjust_hold(p_call bigint, target numeric, replacement bigint)
RETURNS boolean LANGUAGE plpgsql AS $$
DECLARE
    owner bigint;
    current_amount numeric;
    delta numeric;
    old_ids bigint[];
    new_ids bigint[] := '{}';
    affected integer;
    decision_time timestamptz;
BEGIN
    SELECT c.user_id,coalesce(h.extended_to,q.reserved) INTO STRICT owner,current_amount FROM calls c
        JOIN quotes q ON q.id=c.id JOIN holds h ON h.id=c.id
        WHERE c.id=p_call AND h.active;
    delta := greatest(coalesce(target,current_amount)-current_amount,0);
    PERFORM 1 FROM wallets WHERE owner_id=owner FOR UPDATE;
    IF replacement IS NOT NULL THEN
        new_ids := hard_windows(NULL,NULL,replacement);
    END IF;
    SELECT coalesce(array_agg(window_id),'{}') INTO old_ids FROM hold_lines
        WHERE hold_id=p_call AND window_id IS NOT NULL;
    PERFORM id FROM quota_windows WHERE id=ANY(old_ids || new_ids) ORDER BY id FOR UPDATE;
    decision_time := clock_timestamp();
    IF replacement IS NOT NULL THEN
        WITH removed AS (
            DELETE FROM hold_lines l USING quota_windows w
            WHERE l.window_id=w.id AND l.hold_id=p_call AND w.scope_kind IN ('account','platform')
            RETURNING l.window_id,l.amount
        ) UPDATE quota_windows w SET held=w.held-r.amount FROM removed r WHERE w.id=r.window_id;
        UPDATE quota_windows SET held=held+current_amount WHERE id=ANY(new_ids)
            AND used+held+current_amount<=ceiling AND starts_at<=decision_time AND decision_time<ends_at;
        GET DIAGNOSTICS affected = ROW_COUNT;
        IF affected<>cardinality(new_ids) THEN RETURN false; END IF;
        INSERT INTO hold_lines(hold_id,line_no,window_id,amount)
            SELECT p_call,(SELECT coalesce(max(line_no),0) FROM hold_lines WHERE hold_id=p_call)+n,
                id,current_amount FROM unnest(new_ids) WITH ORDINALITY w(id,n);
    END IF;
    IF delta>0 THEN
        -- After a switch only the new account and its platform participates in expansion.
        IF replacement IS NOT NULL THEN
            SELECT coalesce(array_agg(window_id),'{}') INTO old_ids FROM hold_lines
                WHERE hold_id=p_call AND window_id IS NOT NULL;
        END IF;
        IF EXISTS (SELECT FROM hold_lines WHERE hold_id=p_call AND owner_id=owner) THEN
            UPDATE wallets SET held=held+delta WHERE owner_id=owner AND booked-held>=delta;
            IF NOT FOUND THEN RETURN false; END IF;
        END IF;
        UPDATE quota_windows SET held=held+delta WHERE id=ANY(old_ids)
            AND used+held+delta<=ceiling AND starts_at<=decision_time
            AND (ends_at IS NULL OR decision_time<ends_at);
        GET DIAGNOSTICS affected = ROW_COUNT;
        IF affected<>cardinality(old_ids) THEN RETURN false; END IF;
        UPDATE hold_lines SET amount=amount+delta WHERE hold_id=p_call;
        UPDATE holds SET extended_to=target WHERE id=p_call;
    END IF;
    RETURN true;
END $$;
