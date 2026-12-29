-- Take the wallet before subscriptions and windows. A concurrent first grant
-- uses the same mutex, including when there is no subscription row to lock.
-- A missing result denies admission. The caller rolls back all of A.
CREATE FUNCTION reserve_funds(p_user bigint, p_group bigint, p_window bigint, amount numeric)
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

-- The caller has locked the call. Preserve the original window references
-- after expiry so a late decision can still post, without releasing twice.
CREATE FUNCTION finalize_funds(p_call bigint, p_user bigint, charge numeric)
RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    PERFORM 1 FROM wallets WHERE owner_id=p_user FOR UPDATE;
    PERFORM w.id FROM quota_windows w JOIN hold_lines l ON l.window_id=w.id
        WHERE l.hold_id=p_call ORDER BY w.id FOR UPDATE OF w;
    IF FOUND THEN
        WITH debit AS (
            UPDATE quota_windows w SET used=used+coalesce(charge,0),
                held=w.held-CASE WHEN h.active THEN l.amount ELSE 0 END
            FROM hold_lines l JOIN holds h ON h.id=l.hold_id
            WHERE l.window_id=w.id AND l.hold_id=p_call RETURNING w.id
        ) INSERT INTO window_entries SELECT id,p_call,charge FROM debit WHERE charge IS NOT NULL;
    END IF;
    WITH h AS (UPDATE holds SET active=false WHERE id=p_call AND active RETURNING id)
    UPDATE wallets w SET held=held-l.amount FROM hold_lines l JOIN h ON h.id=l.hold_id
        WHERE w.owner_id=l.owner_id AND w.owner_id=p_user;
END $$;
