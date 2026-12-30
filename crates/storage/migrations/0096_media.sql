-- Lease generations also change on a routine health check. A binding only
-- changes on replacement of the grant. Long jobs must survive the former.
ALTER TABLE account_authorizations ADD COLUMN binding_id bigint NOT NULL DEFAULT nextval('entity_id');
CREATE DOMAIN meter_name AS text CHECK (VALUE IN ('total_tokens','images','video_480p','video_720p',
 'video_1080p','video_tokens','speech','audio','realtime','video','search_success','cache_storage','realtime_audio'));
ALTER TABLE prices DROP CONSTRAINT prices_dimension_check, ADD CONSTRAINT prices_dimension_check CHECK(dimension::meter_name IS NOT NULL);
ALTER TABLE calls DROP CONSTRAINT calls_dimension_check, ADD CONSTRAINT calls_dimension_check CHECK(dimension::meter_name IS NOT NULL);

CREATE TABLE video_files (
 id bigint PRIMARY KEY, owner_id bigint NOT NULL REFERENCES users,
 grant_id bigint NOT NULL REFERENCES grants, group_id bigint NOT NULL REFERENCES groups,
 sealed bytea NOT NULL CHECK(octet_length(sealed)<=33554560),
 expires_at timestamptz NOT NULL DEFAULT now()+interval '1 hour'
);
CREATE INDEX staged_expiry ON video_files(expires_at);
CREATE INDEX staged_owner ON video_files(owner_id);

-- The invocation and quote hold the owner, key, group, model, tariff and
-- price. Polling has a renewable claim, submission has no retry transition.
CREATE TABLE media_jobs (
 call_id bigint PRIMARY KEY REFERENCES calls,
 operation text NOT NULL CHECK(operation IN ('generations','edits','extensions','seedance','video_read','tts','stt','realtime')),
 provider text NOT NULL, upstream text NOT NULL, binding_id bigint NOT NULL,
 ceiling integer NOT NULL CHECK(ceiling>0),
 remote_id text CHECK(length(remote_id) BETWEEN 1 AND 256),
 next_poll timestamptz, claim bigint NOT NULL DEFAULT 0,
 mime text, sealed bytea, retain_until timestamptz,
 CHECK((sealed IS NULL)=(retain_until IS NULL) AND (sealed IS NULL)=(mime IS NULL)),
 CHECK(next_poll IS NULL OR (remote_id IS NOT NULL AND sealed IS NULL)),
 UNIQUE(binding_id,remote_id)
);
CREATE INDEX media_poll ON media_jobs(next_poll) WHERE next_poll IS NOT NULL;
CREATE INDEX media_expiry ON media_jobs(retain_until) WHERE retain_until IS NOT NULL;
CREATE FUNCTION media_closed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 UPDATE media_jobs SET next_poll=NULL WHERE call_id=NEW.id;
 RETURN NULL;
END $$;
CREATE TRIGGER stop_media AFTER UPDATE OF state ON calls
 FOR EACH ROW WHEN (NEW.dimension NOT IN ('total_tokens','images') AND NEW.state<>'running')
 EXECUTE FUNCTION media_closed();

-- Do not hand a stored handle to a re-authorized account or a stale route.
CREATE VIEW media_routes AS
 SELECT r.id account_id,r.group_id,r.model,r.provider,r.generation,h.binding_id,h.account_id owner_id,h.sealed,
 root.proxy_name,ARRAY(SELECT group_id FROM account_groups WHERE account_id=r.id) groups
 FROM inference_routes r JOIN accounts a ON a.id=r.id
 JOIN accounts root ON root.id=coalesce(a.parent_id,a.id)
 JOIN account_authorizations h ON h.account_id=root.id AND h.generation=r.generation
 JOIN operator_settings cfg ON cfg.section='gateway' AND cfg.enabled;
