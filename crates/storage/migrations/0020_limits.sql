-- A tier replaces the unit price for the entire metered quantity. Prices
-- remain append-only. Existing quotes continue to select an empty ladder.
CREATE TYPE price_step AS (units_from bigint, unit_price text);
ALTER TABLE prices ADD COLUMN steps price_step[] NOT NULL DEFAULT '{}'
    CHECK (cardinality(steps)<=32);

CREATE TABLE platforms (
    id bigint PRIMARY KEY, name text UNIQUE NOT NULL
);
INSERT INTO platforms VALUES (1,'simulated');
ALTER TABLE channels ADD FOREIGN KEY(platform) REFERENCES platforms(name);

-- Elapsed windows share an immutable policy anchor across replicas. This
-- clock is independent of a subscription's calendar and of identity resets.
CREATE TABLE hard_limits (
    id bigint PRIMARY KEY, scope_kind text NOT NULL CHECK(scope_kind IN ('invocation','platform','account')),
    scope_id bigint NOT NULL, dimension text NOT NULL CHECK(dimension IN ('5h','day','week')),
    ceiling ledger_amount NOT NULL CHECK(ceiling>0),
    anchor timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE(scope_kind,scope_id,dimension)
);

CREATE FUNCTION hard_windows(p_grant bigint,p_group bigint,p_account bigint)
RETURNS bigint[] LANGUAGE plpgsql AS $$
DECLARE
    rule hard_limits;
    span interval;
    boundary timestamptz;
    chosen bigint;
    at_time timestamptz;
    ids bigint[] := '{}';
BEGIN
    -- A policy creation takes FOR UPDATE on the same root. Read the
    -- policies in a separate statement after waiting for that transaction.
    -- A/B already hold the account capacity row and grant root.
    IF p_group IS NOT NULL THEN
        PERFORM 1 FROM platforms p JOIN channels c ON p.name=c.platform
            WHERE c.group_id=p_group FOR SHARE OF p;
    END IF;
    at_time := clock_timestamp();
    FOR rule IN SELECT l.* FROM hard_limits l
        WHERE (scope_kind='invocation' AND scope_id=p_grant)
           OR (scope_kind='account' AND scope_id=p_account)
           OR (scope_kind='platform' AND scope_id=(
               SELECT p.id FROM platforms p JOIN channels c ON p.name=c.platform WHERE c.group_id=p_group))
        ORDER BY l.id
    LOOP
        span := CASE rule.dimension WHEN '5h' THEN interval '5 hours'
                WHEN 'day' THEN interval '24 hours' ELSE interval '168 hours' END;
        boundary := date_bin(span,at_time,rule.anchor);
        INSERT INTO quota_windows(scope_kind,scope_id,dimension,generation,starts_at,ends_at,anchor,ceiling)
            VALUES(rule.scope_kind,rule.scope_id,rule.dimension,rule.id,boundary,boundary+span,rule.anchor,rule.ceiling)
            ON CONFLICT DO NOTHING;
        SELECT id INTO STRICT chosen FROM quota_windows
            WHERE scope_kind=rule.scope_kind AND scope_id=rule.scope_id AND dimension=rule.dimension
                AND generation=rule.id AND starts_at=boundary;
        ids := array_append(ids,chosen);
    END LOOP;
    RETURN ids;
END $$;

ALTER TABLE holds ADD COLUMN extended_to ledger_amount CHECK(extended_to>0);

-- The call root is locked before switching accounts or expanding liability.
-- A false return requires rollback. Existing customer windows never migrate.
CREATE FUNCTION adjust_hold(p_call bigint, target numeric, replacement bigint)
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
            WHERE l.window_id=w.id AND l.hold_id=p_call AND w.scope_kind='account'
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
        -- After a switch only the new account participates in expansion.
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

DROP FUNCTION reserve_funds(bigint,bigint,bigint,numeric);
-- Take the wallet before subscriptions and windows. A concurrent first grant
-- uses the same mutex, including when there is no subscription row to lock.
-- A missing result denies admission. The caller rolls back all of A.
CREATE FUNCTION reserve_funds(p_user bigint, p_group bigint, p_window bigint, amount numeric, p_grant bigint, p_account bigint)
RETURNS TABLE(subscription bigint, windows bigint[]) LANGUAGE plpgsql AS $$
DECLARE
    decision_time timestamptz;
    affected integer;
BEGIN
    PERFORM 1 FROM wallets WHERE owner_id=p_user FOR UPDATE;
    IF NOT FOUND OR EXISTS (
        SELECT FROM reviews r JOIN calls c ON c.id=r.call_id JOIN holds h ON h.id=c.id
        WHERE c.user_id=p_user AND r.resolved_at IS NULL AND NOT h.active
    ) THEN RETURN; END IF;

    SELECT id INTO subscription FROM subscriptions
        WHERE user_id=p_user AND group_id=p_group AND valid_until>clock_timestamp() FOR UPDATE;
    decision_time := clock_timestamp();
    windows := '{}';
    IF subscription IS NULL THEN
        UPDATE wallets SET held=held+amount
            WHERE owner_id=p_user AND booked-held>=amount;
        IF NOT FOUND THEN RETURN; END IF;
    ELSE
        SELECT array_agg(id) INTO windows FROM quota_windows
            WHERE scope_kind='subscription' AND scope_id=subscription
            AND starts_at<=decision_time AND decision_time<ends_at;
        IF windows IS NULL THEN RETURN; END IF;
    END IF;
    IF p_window IS NOT NULL THEN windows := array_append(windows,p_window); END IF;
    windows := windows || hard_windows(p_grant,p_group,p_account);
    IF cardinality(windows)>0 THEN
        PERFORM id FROM quota_windows WHERE id=ANY(windows) ORDER BY id FOR UPDATE;
        decision_time := clock_timestamp();
        UPDATE quota_windows SET held=held+amount WHERE id=ANY(windows)
            AND used+held+amount<=ceiling AND starts_at<=decision_time
            AND (ends_at IS NULL OR decision_time<ends_at);
        GET DIAGNOSTICS affected = ROW_COUNT;
        IF affected<>cardinality(windows) THEN RETURN; END IF;
    END IF;
    RETURN NEXT;
END $$;
