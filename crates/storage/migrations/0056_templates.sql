CREATE TABLE mail_templates (
    id bigint PRIMARY KEY DEFAULT nextval('entity_id'),
    event text NOT NULL CHECK(event IN ('register','reset','login')),
    locale text NOT NULL CHECK(locale IN ('zh','en')),
    title text NOT NULL, body text NOT NULL, revision bigint NOT NULL DEFAULT 1,
    UNIQUE(event,locale)
);
