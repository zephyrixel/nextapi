-- Both inference and self-service resolve the same live grant. The read
-- path needs neither a new call id nor a write to a lazily opened window.
CREATE FUNCTION active_grant(p_digest bytea)
RETURNS TABLE(id bigint, user_id bigint, group_id bigint, revision bigint, window_id bigint)
LANGUAGE sql STABLE AS $$
    SELECT k.id,k.user_id,k.group_id,k.revision,k.window_id
    FROM grants k JOIN users u ON u.id=k.user_id
    JOIN memberships m ON m.user_id=u.id AND m.group_id=k.group_id
    JOIN operator_settings cfg ON cfg.section='gateway' AND cfg.enabled
    WHERE k.digest=p_digest AND k.active AND u.enabled
        AND (k.expires_at IS NULL OR k.expires_at>now())
$$;

CREATE INDEX usage_by_grant ON calls(grant_id,created_at) WHERE state='settled';
