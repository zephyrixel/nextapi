-- An empty allowlist preserves existing access. Always check the TCP source
-- (or the single trusted proxy's replacement) in the live grant snapshot.
ALTER TABLE grants ADD COLUMN address_policy cidr[] NOT NULL DEFAULT '{}'
    CHECK (cardinality(address_policy) <= 64);

DROP FUNCTION active_grant(bytea);
CREATE FUNCTION active_grant(p_digest bytea, source_ip inet)
RETURNS TABLE(id bigint, user_id bigint, group_id bigint, revision bigint, window_id bigint)
LANGUAGE sql STABLE AS $$
    SELECT k.id,k.user_id,k.group_id,k.revision,k.window_id
    FROM grants k JOIN users u ON u.id=k.user_id
    JOIN memberships m ON m.user_id=u.id AND m.group_id=k.group_id
    JOIN operator_settings cfg ON cfg.section='gateway' AND cfg.enabled
    WHERE k.digest=p_digest AND k.active AND u.enabled
        AND (cardinality(k.address_policy)=0 OR source_ip <<= ANY(k.address_policy))
        AND (k.expires_at IS NULL OR k.expires_at>now())
$$;
