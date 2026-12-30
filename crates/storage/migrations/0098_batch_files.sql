-- A batch item keeps its original call, hold, owner and image retention policy.
-- The upstream job and its objects are indexed separately and never accepted
-- as client input. Routine probe generations do not invalidate queued work.
DO $$
DECLARE check_name text;
BEGIN
 SELECT conname INTO STRICT check_name FROM pg_constraint WHERE conrelid='image_jobs'::regclass
 AND contype='c' AND pg_get_constraintdef(oid) LIKE '%provider%platform%';
 EXECUTE format('ALTER TABLE image_jobs DROP CONSTRAINT %I',check_name);
END $$;
ALTER TABLE image_jobs
 ADD CONSTRAINT image_platform CHECK ((provider IS NOT NULL)=(platform IN ('openai','gemini','grok'))),
 ADD COLUMN binding_id bigint,
 ADD COLUMN protocol text CHECK(protocol IN ('images','gemini_batch','vertex_batch'));
UPDATE image_jobs j SET binding_id=h.binding_id,protocol='images' FROM account_authorizations h
 WHERE h.account_id=capacity_owner(j.account_id) AND h.generation=j.authorization_generation AND j.provider=h.provider;
CREATE TABLE batch_files (
 call_id bigint PRIMARY KEY REFERENCES image_jobs, binding_id bigint NOT NULL,
 input_name text NOT NULL, remote_name text, output_name text, next_poll timestamptz,
 cleanup_at timestamptz, UNIQUE(binding_id,input_name), UNIQUE(binding_id,remote_name),
 UNIQUE(binding_id,output_name)
);
CREATE INDEX remote_poll ON batch_files(next_poll) WHERE next_poll IS NOT NULL;
CREATE INDEX remote_cleanup ON batch_files(cleanup_at) WHERE cleanup_at IS NOT NULL;
CREATE FUNCTION finish_batch_files() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 UPDATE batch_files SET cleanup_at=now(),next_poll=NULL WHERE call_id=NEW.call_id;
 RETURN NULL;
END $$;
CREATE TRIGGER cleanup_batch_files AFTER UPDATE OF state ON image_jobs
 FOR EACH ROW WHEN (OLD.state='sending' AND NEW.state<>'sending' AND NEW.platform='gemini')
 EXECUTE FUNCTION finish_batch_files();
