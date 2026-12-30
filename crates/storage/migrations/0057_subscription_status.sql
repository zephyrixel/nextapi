-- Revocation only changes funding for new calls. Existing holds still settle
-- against their original windows. Restoration never extends a period.
ALTER TABLE subscriptions
    ADD COLUMN revision bigint NOT NULL DEFAULT 1,
    ADD COLUMN revoked_at timestamptz;
CREATE INDEX subscription_group ON subscriptions(group_id,id DESC);
CREATE INDEX subscription_user ON subscriptions(user_id,id DESC);
CREATE INDEX voucher_owner ON credit_vouchers(redeemed_by,id DESC) WHERE redeemed_by IS NOT NULL;
CREATE INDEX error_owner ON gateway_errors(user_id,observed_at DESC);

CREATE OR REPLACE FUNCTION reserve_funds(p_user bigint, p_group bigint, p_window bigint, amount numeric, p_grant bigint, p_account bigint)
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
        WHERE user_id=p_user AND group_id=p_group AND revoked_at IS NULL AND valid_until>clock_timestamp() FOR UPDATE;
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
