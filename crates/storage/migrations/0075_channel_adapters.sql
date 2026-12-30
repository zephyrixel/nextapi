-- A mixed group explicitly assigns individual aliases to an adapter.
-- There is still only one account, capacity row and authorization per grant.
ALTER TABLE routes ADD COLUMN adapter text REFERENCES platforms(name)
    CHECK(adapter IN ('antigravity','bedrock')),
    ADD COLUMN display_upstream boolean NOT NULL DEFAULT false;

CREATE OR REPLACE FUNCTION match_platform() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (SELECT FROM accounts a JOIN channels c ON c.group_id=NEW.group_id
        WHERE a.id=NEW.account_id AND (a.platform=c.platform OR EXISTS(
            SELECT FROM routes r WHERE r.group_id=c.group_id AND r.adapter=a.platform))) THEN
        RAISE EXCEPTION 'incompatible platform' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END $$;

CREATE OR REPLACE VIEW inference_accounts AS
SELECT a.id, a.platform, ag.group_id, c.ceiling, auth.provider, auth.generation
FROM accounts a
JOIN account_groups ag ON ag.account_id=a.id
JOIN channels ch ON ch.group_id=ag.group_id
JOIN capacity c ON c.kind='account' AND c.resource_id=a.id
LEFT JOIN account_authorizations auth ON auth.account_id=a.id
WHERE (ch.platform=a.platform OR EXISTS (
    SELECT FROM routes r WHERE r.group_id=ch.group_id AND r.adapter=a.platform))
AND a.enabled AND c.ceiling>0 AND (
    a.platform IN ('simulated','compatible') OR (
        auth.health='healthy' AND auth.next_check>now()
        AND auth.expires_at>now()+interval '30 seconds' AND auth.leased_until IS NULL
    )
);

CREATE OR REPLACE VIEW inference_routes AS
SELECT a.*,r.model
FROM inference_accounts a JOIN routes r ON r.group_id=a.group_id
JOIN channels ch ON ch.group_id=r.group_id
JOIN accounts owner ON owner.id=a.id
LEFT JOIN account_authorizations auth ON auth.account_id=a.id
WHERE a.platform=coalesce(r.adapter,ch.platform)
 AND (owner.paused_until IS NULL OR owner.paused_until<=now())
 AND (auth.enabled_models IS NULL OR r.model=ANY(auth.enabled_models))
 AND NOT EXISTS (
    SELECT FROM model_pauses p WHERE p.account_id=a.id AND p.model=r.model
        AND (p.retry_at IS NULL OR p.retry_at>now())
);

ALTER TABLE accounts ADD COLUMN direct boolean NOT NULL DEFAULT false;
