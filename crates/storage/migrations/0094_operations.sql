CREATE TABLE probe_templates (
 id bigint PRIMARY KEY, name text UNIQUE NOT NULL CHECK(length(name) BETWEEN 1 AND 64),
 seconds integer NOT NULL CHECK(seconds BETWEEN 60 AND 600),
 revision bigint NOT NULL DEFAULT 1
);
ALTER TABLE accounts ADD COLUMN probe_template bigint REFERENCES probe_templates,
 ADD COLUMN probe_revision bigint;
CREATE INDEX probe_references ON accounts(probe_template);
CREATE TABLE report_preferences (
 owner_id bigint PRIMARY KEY REFERENCES users, enabled boolean NOT NULL,
 hour_utc integer NOT NULL CHECK(hour_utc BETWEEN 0 AND 23),
 changed_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE ops_mail (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'), owner_id bigint NOT NULL REFERENCES users,
 kind text NOT NULL CHECK(kind IN ('daily','failure','slow','moderation','test')),
 source bigint NOT NULL, detail text NOT NULL CHECK(length(detail)<=256),
 state text NOT NULL DEFAULT 'waiting' CHECK(state IN ('waiting','sent','failed','cancelled')),
 attempts integer NOT NULL DEFAULT 0, next_attempt timestamptz NOT NULL DEFAULT now(),
 created_at timestamptz NOT NULL DEFAULT now(), UNIQUE(owner_id,kind,source)
);
CREATE INDEX mail_queue ON ops_mail(next_attempt) WHERE state='waiting';
CREATE FUNCTION notify_operators(category text, event_id bigint, summary text) RETURNS void LANGUAGE sql AS $$
 INSERT INTO ops_mail(owner_id,kind,source,detail)
 SELECT u.id,category,event_id,summary FROM report_preferences r JOIN users u ON u.id=r.owner_id
 WHERE r.enabled AND u.enabled AND u.verified_email IS NOT NULL AND
   (u.admin OR (CASE WHEN category='moderation' THEN 'moderation' ELSE 'operations' END)=ANY(u.scopes))
 ON CONFLICT DO NOTHING
$$;
CREATE FUNCTION notify_failure() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 PERFORM notify_operators('failure',NEW.id,format('Rule %s reached %s failures',NEW.rule_id,NEW.failures));
 RETURN NULL;
END $$;
CREATE TRIGGER runtime_failure AFTER INSERT ON alert_events FOR EACH ROW EXECUTE FUNCTION notify_failure();
