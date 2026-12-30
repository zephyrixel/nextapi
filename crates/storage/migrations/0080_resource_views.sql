-- Authorization and capacity have a single immutable owner. A quota
-- dimension is local to one view and never receives a second capacity row.
ALTER TABLE accounts ADD parent_id bigint REFERENCES accounts,
 ADD quota_dimension text NOT NULL DEFAULT 'primary',
 ADD header_overrides jsonb NOT NULL DEFAULT '{}',
 ADD CHECK (parent_id IS NULL OR parent_id<>id),
 ADD UNIQUE(parent_id,quota_dimension);
CREATE FUNCTION capacity_owner(bigint) RETURNS bigint LANGUAGE sql STABLE STRICT AS $$
 SELECT coalesce(parent_id,id) FROM accounts WHERE id=$1
$$;
CREATE FUNCTION check_account_parent() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF TG_OP='UPDATE' AND OLD.parent_id IS DISTINCT FROM NEW.parent_id THEN
  RAISE EXCEPTION 'immutable owner' USING ERRCODE='23514';
 END IF;
 IF NEW.parent_id IS NOT NULL AND NOT EXISTS (
   SELECT FROM accounts WHERE id=NEW.parent_id AND parent_id IS NULL
    AND platform=NEW.platform AND quota_dimension<>NEW.quota_dimension) THEN
  RAISE EXCEPTION 'invalid resource owner' USING ERRCODE='23514';
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER account_parent BEFORE INSERT OR UPDATE OF parent_id,platform,quota_dimension ON accounts
 FOR EACH ROW EXECUTE FUNCTION check_account_parent();

ALTER TABLE model_pauses DROP CONSTRAINT model_pauses_account_id_fkey,
 ADD FOREIGN KEY(account_id) REFERENCES accounts ON DELETE CASCADE;
CREATE FUNCTION clear_owner_pauses() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 DELETE FROM model_pauses WHERE account_id=OLD.account_id OR account_id IN
   (SELECT id FROM accounts WHERE parent_id=OLD.account_id);
 RETURN OLD;
END $$;
CREATE TRIGGER auth_deleted AFTER DELETE ON account_authorizations
 FOR EACH ROW EXECUTE FUNCTION clear_owner_pauses();

ALTER TABLE groups ADD sort_order integer NOT NULL DEFAULT 0,
 ADD composite boolean NOT NULL DEFAULT false;
-- A channel with explicit adapters has a fixed platform per model. A
-- composite pool instead resolves the platform from its routing policy.
CREATE FUNCTION channel_accepts(bigint,text) RETURNS boolean LANGUAGE sql STABLE AS $$
 SELECT EXISTS(SELECT FROM channels WHERE group_id=$1 AND platform=$2)
     OR EXISTS(SELECT FROM routes WHERE group_id=$1 AND adapter=$2)
$$;
CREATE OR REPLACE FUNCTION match_platform() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NOT EXISTS (SELECT FROM accounts a JOIN groups g ON g.id=NEW.group_id
    WHERE a.id=NEW.account_id AND (g.composite OR channel_accepts(g.id,a.platform))) THEN
  RAISE EXCEPTION 'incompatible platform' USING ERRCODE='23514';
 END IF;
 RETURN NEW;
END $$;
CREATE OR REPLACE VIEW inference_accounts AS
SELECT a.id,a.platform,ag.group_id,c.ceiling,auth.provider,auth.generation
FROM accounts a JOIN accounts root ON root.id=coalesce(a.parent_id,a.id)
JOIN account_groups ag ON ag.account_id=a.id
JOIN groups g ON g.id=ag.group_id AND (g.composite OR channel_accepts(g.id,a.platform))
JOIN capacity c ON c.kind='account' AND c.resource_id=root.id
LEFT JOIN account_authorizations auth ON auth.account_id=root.id
WHERE a.enabled AND root.enabled AND c.ceiling>0 AND (
 a.platform IN ('simulated','compatible') OR (
 auth.health='healthy' AND auth.next_check>now() AND auth.expires_at>now()+interval '30 seconds'
 AND auth.leased_until IS NULL));
CREATE OR REPLACE VIEW inference_routes AS
SELECT a.*,r.model
FROM inference_accounts a JOIN routes r ON r.group_id=a.group_id
JOIN channels ch ON ch.group_id=a.group_id
JOIN groups g ON g.id=a.group_id
JOIN accounts owner ON owner.id=a.id
LEFT JOIN account_authorizations auth ON auth.account_id=coalesce(owner.parent_id,owner.id)
WHERE (g.composite OR a.platform=coalesce(r.adapter,ch.platform))
 AND (owner.paused_until IS NULL OR owner.paused_until<=now())
 AND (auth.enabled_models IS NULL OR r.model=ANY(auth.enabled_models))
 AND NOT EXISTS (SELECT FROM model_pauses p WHERE p.account_id=a.id AND p.model=r.model
        AND (p.retry_at IS NULL OR p.retry_at>now()));

CREATE FUNCTION invalidate_views() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 WITH changed AS (
  UPDATE candidate_versions SET revision=revision+1 WHERE account_id IN
   (SELECT id FROM accounts WHERE parent_id=NEW.account_id) RETURNING account_id,revision
 ) INSERT INTO candidate_events(account_id,revision) SELECT * FROM changed;
 RETURN NULL;
END $$;
CREATE TRIGGER parent_changed AFTER INSERT ON candidate_events FOR EACH ROW EXECUTE FUNCTION invalidate_views();
CREATE OR REPLACE FUNCTION refresh_candidates(full_scan boolean) RETURNS bigint LANGUAGE sql AS $$
WITH due AS MATERIALIZED (
    SELECT account_id,revision FROM candidate_events ORDER BY emitted_at
    LIMIT 512 FOR UPDATE SKIP LOCKED
), targets AS (
    SELECT account_id FROM due UNION SELECT id FROM accounts WHERE full_scan
), applied AS (
    INSERT INTO candidate_snapshots
    SELECT a.id,v.revision,statement_timestamp(),
        ARRAY(SELECT group_id FROM account_groups WHERE account_id=a.id ORDER BY group_id),
        a.enabled AND root.enabled,c.ceiling,h.enabled_models,h.generation,h.health,a.cost_multiplier
    FROM targets t JOIN candidate_versions v USING(account_id)
    JOIN accounts a ON a.id=t.account_id JOIN accounts root ON root.id=coalesce(a.parent_id,a.id) JOIN capacity c ON c.kind='account' AND c.resource_id=root.id
    LEFT JOIN account_authorizations h ON h.account_id=root.id ORDER BY a.id
    ON CONFLICT(account_id) DO UPDATE SET revision=excluded.revision,rebuilt_at=excluded.rebuilt_at,
        groups=excluded.groups,enabled=excluded.enabled,ceiling=excluded.ceiling,
        models=excluded.models,generation=excluded.generation,health=excluded.health,cost=excluded.cost
    WHERE candidate_snapshots.revision<excluded.revision OR (full_scan AND candidate_snapshots.revision=excluded.revision)
    RETURNING 1
), consumed AS (
    DELETE FROM candidate_events e USING due d WHERE (e.account_id,e.revision)=(d.account_id,d.revision)
) SELECT count(*) FROM applied
$$;
