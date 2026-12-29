-- No inferred scope for existing delegates. The assignment belongs to a
-- single authority revision, including when a previous operation is replayed.
CREATE TABLE setting_sections (
    subject bigint, revision bigint, section text REFERENCES operator_settings,
    PRIMARY KEY(subject,revision,section),
    FOREIGN KEY(subject,revision) REFERENCES authority_changes
);

CREATE FUNCTION visible_setting_sections(p_actor bigint,p_revision bigint)
RETURNS SETOF text LANGUAGE sql STABLE AS $$
    SELECT s.section FROM users u CROSS JOIN operator_settings s
    WHERE u.id=p_actor AND u.enabled AND u.revision=p_revision
      AND (u.admin OR ('read_settings'=ANY(u.scopes) AND EXISTS (
          SELECT FROM setting_sections a WHERE a.subject=u.id
              AND a.revision=u.revision AND a.section=s.section
      )))
$$;
