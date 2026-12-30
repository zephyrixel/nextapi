-- One quote and one hold per output. Preserve the existing fixture jobs.
ALTER TABLE image_jobs DROP CONSTRAINT image_jobs_state_check,
    DROP CONSTRAINT image_jobs_check1,
    ADD COLUMN batch_id bigint REFERENCES calls,
    ADD COLUMN provider text,
    ADD COLUMN upstream text,
    ADD COLUMN authorization_generation bigint,
    ADD COLUMN sealed bytea,
    ADD COLUMN storage_profile bigint,
    ADD CHECK (state IN ('queued','sending','completed','cancelled','deleted','failed','review')),
    ADD CHECK (retain_until>expires_at AND octet_length(output)<=8388608),
    ADD CHECK ((provider IS NOT NULL)=(platform='openai')),
    ADD CHECK ((sealed IS NOT NULL)=(provider IS NOT NULL AND state='queued'));
UPDATE image_jobs SET batch_id=call_id;
ALTER TABLE image_jobs ALTER COLUMN batch_id SET NOT NULL;
CREATE INDEX batch_items ON image_jobs(batch_id,call_id);
CREATE INDEX user_images ON image_jobs(owner_id,call_id DESC);
CREATE UNIQUE INDEX one_image_sender ON image_jobs(account_id) WHERE state='sending';

-- Objects live in PostgreSQL so publishing bytes and billing are atomic.
CREATE TABLE image_stores (
    id bigint PRIMARY KEY DEFAULT nextval('entity_id'),
    name text NOT NULL UNIQUE, retention_hours integer NOT NULL CHECK(retention_hours BETWEEN 1 AND 720),
    active boolean NOT NULL DEFAULT false
);
CREATE UNIQUE INDEX one_image_store ON image_stores(active) WHERE active;
INSERT INTO image_stores(name,retention_hours,active) VALUES('PostgreSQL',24,true);
ALTER TABLE image_jobs ADD FOREIGN KEY (storage_profile) REFERENCES image_stores;
