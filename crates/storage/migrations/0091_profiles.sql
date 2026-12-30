CREATE TABLE profile_fields (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'),
 name text NOT NULL CHECK(length(name) BETWEEN 1 AND 64),
 kind text NOT NULL CHECK(kind IN ('text','integer','boolean')),
 position integer NOT NULL CHECK(position>=0),
 from_display_name boolean NOT NULL CHECK(NOT from_display_name OR kind='text'),
 revision bigint NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX profile_name ON profile_fields(lower(name));
CREATE TABLE profile_values (
 field_id bigint REFERENCES profile_fields ON DELETE CASCADE,
 user_id bigint REFERENCES users,
 value text NOT NULL CHECK(length(value) BETWEEN 1 AND 512),
 revision bigint NOT NULL DEFAULT 1, PRIMARY KEY(field_id,user_id)
);
CREATE INDEX profile_member ON profile_values(user_id);
-- Only the sanitized display name is eligible. Subject, email and arbitrary claims stay private.
CREATE FUNCTION import_display_name() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 INSERT INTO profile_values(field_id,user_id,value)
 SELECT f.id,u.id,left(u.display_name,512) FROM profile_fields f CROSS JOIN users u
 WHERE f.from_display_name AND u.id=NEW.user_id AND length(trim(u.display_name))>0
 ON CONFLICT DO NOTHING;
 RETURN NEW;
END $$;
CREATE TRIGGER map_display AFTER INSERT ON external_identities FOR EACH ROW EXECUTE FUNCTION import_display_name();

-- Sharing an account or a proxy with even one out-of-scope group makes
-- that resource ineligible for a delegated operator.
CREATE FUNCTION scoped_candidates(p_actor bigint,p_revision bigint,p_group bigint,p_model text)
RETURNS TABLE(account_id text,platform text,proxy text,active bigint,ceiling integer)
LANGUAGE sql STABLE AS $$
 SELECT a.id::text,a.platform,
 CASE WHEN u.admin THEN a.proxy_name
      WHEN NOT EXISTS(SELECT FROM accounts peer WHERE peer.proxy_name=a.proxy_name
        AND NOT batch_in_scope(p_actor,p_revision,ARRAY[peer.id])) THEN pr.id::text END,
 (SELECT count(*) FROM slot s WHERE kind='account' AND resource_id=a.id AND (hold_until_confirmed OR expires_at>now())),
 r.ceiling
 FROM users u JOIN inference_routes r ON r.group_id=p_group AND r.model=p_model
 JOIN accounts a ON a.id=r.id JOIN groups g ON g.id=p_group
 LEFT JOIN proxy_routes pr ON pr.name=a.proxy_name AND (pr.expires_at IS NULL OR pr.expires_at>now())
 WHERE u.id=p_actor AND u.revision=p_revision AND u.enabled
 AND batch_in_scope(p_actor,p_revision,ARRAY[a.id])
 AND (a.proxy_name IS NULL OR pr.id IS NOT NULL)
 AND a.cost_multiplier*10000<=10000-g.min_margin_bps-g.buffer_bps
 ORDER BY a.id LIMIT 100
$$;
