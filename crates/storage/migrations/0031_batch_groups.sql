-- Delegation follows authority revisions, independently of consumption
-- memberships. Prior action-only grants have no implicit resource access.
CREATE TABLE batch_groups (
    subject bigint, revision bigint, group_id bigint REFERENCES groups,
    PRIMARY KEY(subject,revision,group_id),
    FOREIGN KEY(subject,revision) REFERENCES authority_changes
);

-- Changing a shared account affects every group using it. An unassigned
-- account, or even one association outside this revision, requires an admin.
CREATE FUNCTION batch_in_scope(p_actor bigint,p_revision bigint,p_ids bigint[])
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT u.admin OR ('batch'=ANY(u.scopes) AND NOT EXISTS (
        SELECT FROM unnest(p_ids) s(id)
        LEFT JOIN account_groups ag ON ag.account_id=s.id
        LEFT JOIN batch_groups b ON b.subject=u.id AND b.revision=u.revision AND b.group_id=ag.group_id
        WHERE b.group_id IS NULL
    ))
    FROM users u WHERE u.id=p_actor AND u.revision=p_revision AND u.enabled
$$;
