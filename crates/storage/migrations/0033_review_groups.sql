-- Operators may inspect only review cases in their assigned groups.
-- The existing batch grants carry no authority over billing decisions.
ALTER TABLE users DROP CONSTRAINT users_scopes_check,
    ADD CONSTRAINT users_scopes_check CHECK (
        scopes <@ ARRAY['read_orders','approve_refund','reconcile','read_settings','settings','batch','read_reviews','review']
        AND ('review'<>ALL(scopes) OR 'read_reviews'=ANY(scopes)));

CREATE TABLE review_groups (
    subject bigint, revision bigint, group_id bigint REFERENCES groups,
    PRIMARY KEY(subject,revision,group_id),
    FOREIGN KEY(subject,revision) REFERENCES authority_changes
);

-- Use the immutable call group, even when memberships or accounts change.
CREATE FUNCTION review_in_scope(p_actor bigint,p_revision bigint,p_call bigint)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT u.admin OR ('read_reviews'=ANY(u.scopes) AND EXISTS (
        SELECT FROM reviews r JOIN calls c ON c.id=r.call_id
        JOIN review_groups g ON g.group_id=c.group_id
        WHERE r.call_id=p_call AND g.subject=u.id AND g.revision=u.revision
    ))
    FROM users u WHERE u.id=p_actor AND u.revision=p_revision AND u.enabled
$$;
