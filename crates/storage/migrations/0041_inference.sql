-- Disconnect and re-authorize must never resurrect an earlier execution plan.
ALTER TABLE account_authorizations ALTER COLUMN generation SET DEFAULT nextval('entity_id');

-- This is a live relation. A process restart or delayed invalidation event must
-- not be required to remove a disabled account or a stale authorization.
CREATE VIEW inference_accounts AS
SELECT a.id, a.platform, ag.group_id, c.ceiling, auth.provider, auth.generation
FROM accounts a
JOIN account_groups ag ON ag.account_id=a.id
JOIN channels ch ON ch.group_id=ag.group_id AND ch.platform=a.platform
JOIN capacity c ON c.kind='account' AND c.resource_id=a.id
LEFT JOIN account_authorizations auth ON auth.account_id=a.id
WHERE a.enabled AND c.ceiling>0 AND (
    a.platform IN ('simulated','compatible') OR (
        auth.health='healthy' AND auth.next_check>now()
        AND auth.expires_at>now()+interval '30 seconds' AND auth.leased_until IS NULL
    )
);

-- Disabling an account fences outstanding refresh writers even across a
-- rapid disable/enable cycle. Re-enabling requires a fresh resource probe.
CREATE FUNCTION fence_authorization() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE account_authorizations
    SET generation=nextval('entity_id'), leased_until=NULL,
        health='unknown', next_check=now()
    WHERE account_id=NEW.id;
    RETURN NEW;
END
$$;
CREATE TRIGGER account_disabled AFTER UPDATE OF enabled ON accounts
    FOR EACH ROW WHEN (OLD.enabled AND NOT NEW.enabled)
    EXECUTE FUNCTION fence_authorization();
