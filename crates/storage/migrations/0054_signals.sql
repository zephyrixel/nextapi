CREATE TABLE error_rules (
    group_id bigint REFERENCES groups,
    cause text CHECK(cause IN ('no_candidate','model_permission','authorization','upstream_limit','deadline','unavailable','connect','open')),
    public_status integer NOT NULL CHECK(public_status IN (422,429,502,503,504)),
    retry_seconds integer CHECK(retry_seconds BETWEEN 1 AND 3600 AND public_status IN (429,503)),
    PRIMARY KEY(group_id,cause)
);
-- Only fixed internal categories and relational identifiers cross this boundary.
CREATE TABLE gateway_errors (
    call_id bigint PRIMARY KEY, user_id bigint NOT NULL REFERENCES users,
    grant_id bigint NOT NULL REFERENCES grants, group_id bigint NOT NULL REFERENCES groups,
    cause text NOT NULL CHECK (cause IN ('no_candidate','model_permission','authorization','upstream_limit','deadline','unavailable','connect','open','admission','delivery')),
    duration_ms integer NOT NULL CHECK(duration_ms>=0), observed_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    resolved_at timestamptz
);
CREATE INDEX error_time ON gateway_errors(observed_at DESC);
CREATE TABLE alert_rules (
    id bigint PRIMARY KEY, group_id bigint NOT NULL REFERENCES groups,
    threshold integer NOT NULL CHECK(threshold BETWEEN 1 AND 1000000),
    muted_until timestamptz, revision bigint NOT NULL DEFAULT 1, enabled boolean NOT NULL DEFAULT true
);
CREATE TABLE alert_events (
    id bigint PRIMARY KEY DEFAULT nextval('entity_id'),
    rule_id bigint NOT NULL REFERENCES alert_rules, bucket timestamptz NOT NULL,
    failures bigint NOT NULL, resolved_at timestamptz, UNIQUE(rule_id,bucket)
);
CREATE TABLE inbox (
    id bigint PRIMARY KEY DEFAULT nextval('entity_id'), owner_id bigint NOT NULL REFERENCES users,
    kind text NOT NULL CHECK(kind IN ('low_balance','quota_low','subscription_ending')),
    resource_id bigint NOT NULL, bucket timestamptz NOT NULL, created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE(owner_id,kind,resource_id,bucket)
);
CREATE INDEX inbox_owner ON inbox(owner_id,id DESC);
CREATE FUNCTION wallet_alert() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO inbox(owner_id,kind,resource_id,bucket)
    VALUES(NEW.owner_id,'low_balance',NEW.owner_id,date_trunc('day',now(),'UTC')) ON CONFLICT DO NOTHING;
    RETURN NULL;
END $$;
CREATE TRIGGER low_balance AFTER UPDATE OF booked ON wallets FOR EACH ROW
WHEN (OLD.booked>NEW.booked AND NEW.booked-NEW.held<1) EXECUTE FUNCTION wallet_alert();
