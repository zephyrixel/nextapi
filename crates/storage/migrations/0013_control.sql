CREATE TABLE operator_settings (
    section text PRIMARY KEY CHECK (section IN ('site','billing','gateway')),
    revision bigint NOT NULL DEFAULT 1, title text, enabled boolean,
    CHECK ((section='site')=(title IS NOT NULL) AND (section='site')=(enabled IS NULL))
);
INSERT INTO operator_settings(section,title,enabled)
    VALUES('site','NextAPI',NULL),('billing',NULL,true),('gateway',NULL,true);

CREATE TABLE account_batches (
    id bigint PRIMARY KEY DEFAULT nextval('entity_id'), actor bigint NOT NULL REFERENCES users,
    revision bigint NOT NULL, ids bigint[] NOT NULL, revisions bigint[] NOT NULL,
    enabled boolean, ceiling integer CHECK(ceiling>=0),
    expires_at timestamptz NOT NULL DEFAULT now()+interval '10 minutes',
    applied_by bigint UNIQUE, CHECK(cardinality(ids)=cardinality(revisions))
);
CREATE INDEX batch_expiration ON account_batches(expires_at) WHERE applied_by IS NULL;
