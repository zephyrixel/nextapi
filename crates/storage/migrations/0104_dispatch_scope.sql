-- NULL leaves provider selection unrestricted. An empty privacy list admits none.
ALTER TABLE groups
    ADD COLUMN oauth_only boolean NOT NULL DEFAULT false,
    ADD COLUMN privacy_providers text[],
    ADD COLUMN antigravity_only boolean NOT NULL DEFAULT false;

-- The default applies to console-owned grants as well as the public endpoints.
DROP FUNCTION active_grant(bytea,inet);
CREATE FUNCTION active_grant(p_digest bytea, source_ip inet, dedicated boolean DEFAULT false)
RETURNS TABLE(id bigint, user_id bigint, group_id bigint, revision bigint, window_id bigint, channel_supported boolean)
LANGUAGE sql STABLE AS $$
    -- An incompatible protocol on a valid grant is distinct from a denied grant.
    SELECT k.id,k.user_id,k.group_id,k.revision,k.window_id,
           NOT dedicated OR channel_accepts(g.id,'antigravity')
    FROM grants k JOIN users u ON u.id=k.user_id
    JOIN groups g ON g.id=k.group_id
    JOIN memberships m ON m.user_id=u.id AND m.group_id=k.group_id
    JOIN operator_settings cfg ON cfg.section='gateway' AND cfg.enabled
    WHERE k.digest=p_digest AND k.active AND u.enabled
        AND (dedicated OR NOT g.antigravity_only)
        AND (cardinality(k.address_policy)=0 OR source_ip <<= ANY(k.address_policy))
        AND (k.expires_at IS NULL OR k.expires_at>now())
$$;

-- Named routes take precedence over the group default, including unpriced routes.
CREATE FUNCTION declared_model(gid bigint, alias_name text, dimension_name text)
RETURNS text LANGUAGE sql STABLE AS $$
    SELECT coalesce((SELECT model FROM routes WHERE group_id=gid AND model=alias_name),
        (SELECT fallback_model FROM routing_defaults
         WHERE group_id=gid AND alias_name='default' AND dimension_name='total_tokens'))
$$;

-- Snapshots can cheaply exclude a disabled source. Missing or lagging snapshots
-- fall through to the live relations. They never grant access by themselves.
CREATE OR REPLACE VIEW inference_accounts AS
SELECT a.id,a.platform,ag.group_id,c.ceiling,auth.provider,auth.generation
FROM accounts a JOIN accounts root ON root.id=coalesce(a.parent_id,a.id)
JOIN account_groups ag ON ag.account_id=a.id
JOIN groups g ON g.id=ag.group_id AND (g.composite OR channel_accepts(g.id,a.platform))
JOIN capacity c ON c.kind='account' AND c.resource_id=root.id
LEFT JOIN account_authorizations auth ON auth.account_id=root.id
LEFT JOIN candidate_versions v ON v.account_id=a.id
LEFT JOIN candidate_snapshots s ON s.account_id=a.id AND s.revision=v.revision
WHERE a.enabled AND root.enabled AND c.ceiling>0
 AND (s.account_id IS NULL OR (s.enabled AND s.ceiling>0 AND ag.group_id=ANY(s.groups)))
 AND (NOT g.oauth_only OR (NOT root.direct AND auth.provider IS NOT NULL))
 AND (g.privacy_providers IS NULL OR auth.provider=ANY(g.privacy_providers))
 AND (NOT g.antigravity_only OR a.platform='antigravity')
 AND (a.platform IN ('simulated','compatible') OR (
 auth.health='healthy' AND auth.next_check>now() AND auth.expires_at>now()+interval '30 seconds'
 AND auth.leased_until IS NULL));
