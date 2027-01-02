-- pool::routes supplies the required adapter. Test the entire group here,
-- including named routes, before pagination or aggregation. Revalidation of
-- the chosen generation still happens under the admission locks.
DROP FUNCTION active_grant(bytea,inet,boolean);
CREATE FUNCTION active_grant(p_digest bytea, source_ip inet, required_channel text)
RETURNS TABLE(id bigint, user_id bigint, group_id bigint, revision bigint, window_id bigint, channel_supported boolean)
LANGUAGE sql STABLE AS $$
    -- An incompatible protocol on a valid grant is distinct from a denied grant.
    SELECT k.id,k.user_id,k.group_id,k.revision,k.window_id,
           required_channel IS NULL OR channel_accepts(g.id,required_channel)
    FROM grants k JOIN users u ON u.id=k.user_id
    JOIN groups g ON g.id=k.group_id
    JOIN memberships m ON m.user_id=u.id AND m.group_id=k.group_id
    JOIN operator_settings cfg ON cfg.section='gateway' AND cfg.enabled
    WHERE k.digest=p_digest AND k.active AND u.enabled
        AND (required_channel IS NOT NULL OR NOT g.antigravity_only)
        AND (cardinality(k.address_policy)=0 OR source_ip <<= ANY(k.address_policy))
        AND (k.expires_at IS NULL OR k.expires_at>now())
$$;
