-- Only the public title and the two non-sensitive switches are auditable
-- here. The command id links to the actor and timestamp in audit.
CREATE TABLE setting_changes (
    id bigint PRIMARY KEY, section text NOT NULL REFERENCES operator_settings,
    revision bigint NOT NULL, previous_title text, title text,
    previous_enabled boolean, enabled boolean, UNIQUE(section,revision)
);
