-- Wallet authority includes that owner's grants and subscriptions only.
-- A historical action without an explicit assignment sees no owners.
CREATE TABLE reconciliation_owners (
    subject bigint, revision bigint, owner_id bigint REFERENCES wallets,
    PRIMARY KEY(subject,revision,owner_id),
    FOREIGN KEY(subject,revision) REFERENCES authority_changes
);

CREATE FUNCTION reconciliation_scope(p_actor bigint,p_revision bigint)
RETURNS TABLE(site_wide boolean, owners bigint[]) LANGUAGE sql STABLE AS $$
    SELECT u.admin, ARRAY(SELECT owner_id FROM reconciliation_owners
        WHERE subject=u.id AND revision=u.revision)
    FROM users u WHERE u.id=p_actor AND u.enabled AND u.revision=p_revision
        AND (u.admin OR 'reconcile'=ANY(u.scopes))
$$;
