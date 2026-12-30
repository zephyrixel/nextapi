CREATE TABLE moderation_policies (
 group_id bigint REFERENCES groups, revision bigint, mode text NOT NULL CHECK(mode IN ('off','block','observe')),
 detector text, model text, threshold integer NOT NULL CHECK(threshold BETWEEN 1 AND 10000),
 sample_bps integer NOT NULL CHECK(sample_bps BETWEEN 0 AND 10000),
 recent_turns integer NOT NULL CHECK(recent_turns BETWEEN 0 AND 64),
 excluded bigint[] NOT NULL, strikes integer NOT NULL CHECK(strikes BETWEEN 0 AND 100),
 ban_minutes integer NOT NULL CHECK(ban_minutes BETWEEN 1 AND 43200),
 session_minutes integer NOT NULL CHECK(session_minutes BETWEEN 0 AND 1440),
 retention_days integer NOT NULL CHECK(retention_days BETWEEN 1 AND 90),
 scan_images boolean NOT NULL, notify boolean NOT NULL,
 keyword_count integer NOT NULL CHECK(keyword_count BETWEEN 0 AND 256),
 PRIMARY KEY(group_id,revision), CHECK((detector IS NULL)=(model IS NULL))
);
CREATE TABLE moderation_words (
 group_id bigint PRIMARY KEY REFERENCES groups, sealed bytea NOT NULL CHECK(octet_length(sealed)<=65536)
);
CREATE TABLE moderation_events (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'),
 group_id bigint NOT NULL,user_id bigint NOT NULL REFERENCES users,grant_id bigint NOT NULL REFERENCES grants,
 revision bigint NOT NULL, call_id bigint NOT NULL,
 kind text NOT NULL CHECK(kind IN ('keyword','text','image','provider','unavailable','overload')),
 outcome text NOT NULL CHECK(outcome IN ('pass','blocked','observed','error')),
 score integer CHECK(score BETWEEN 0 AND 10000), session_hash bytea,
 created_at timestamptz NOT NULL DEFAULT clock_timestamp(),expires_at timestamptz NOT NULL,
 reversed_at timestamptz, UNIQUE(call_id,kind), FOREIGN KEY(group_id,revision) REFERENCES moderation_policies
);
CREATE INDEX moderation_expiry ON moderation_events(expires_at);
CREATE INDEX moderation_subject ON moderation_events(group_id,user_id,created_at) WHERE outcome='blocked' AND reversed_at IS NULL;
CREATE TABLE moderation_blocks (
 group_id bigint REFERENCES groups,user_id bigint REFERENCES users, scope bytea,
 exempt boolean NOT NULL, until_at timestamptz NOT NULL, event_id bigint NOT NULL,
 PRIMARY KEY(group_id,user_id,scope)
);
CREATE TABLE moderation_actions (
 id bigint PRIMARY KEY, actor bigint NOT NULL REFERENCES users, reason text NOT NULL,
 action text NOT NULL, event_ids bigint[] NOT NULL, created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE moderation_checks (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'), actor bigint NOT NULL REFERENCES users,
 detector text NOT NULL, ok boolean NOT NULL, created_at timestamptz NOT NULL DEFAULT now()
);
ALTER TABLE gateway_errors DROP CONSTRAINT gateway_errors_cause_check, ADD CHECK(cause IN
 ('no_candidate','model_permission','authorization','upstream_limit','deadline','unavailable','connect','open','admission','delivery','content'));
