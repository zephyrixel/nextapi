-- A legacy action alone grants no merchant access. A fresh delegation
-- explicitly selects the instances visible at the new authority revision.
CREATE TABLE order_instances (
    subject bigint, revision bigint, instance_id bigint REFERENCES simulated_instances,
    PRIMARY KEY(subject,revision,instance_id),
    FOREIGN KEY(subject,revision) REFERENCES authority_changes
);

CREATE FUNCTION visible_order_instances(p_actor bigint,p_revision bigint)
RETURNS SETOF bigint LANGUAGE sql STABLE AS $$
    SELECT i.id FROM users u CROSS JOIN simulated_instances i
    WHERE u.id=p_actor AND u.enabled AND u.revision=p_revision
      AND (u.admin OR ('read_orders'=ANY(u.scopes) AND EXISTS (
          SELECT FROM order_instances a WHERE a.subject=u.id
              AND a.revision=u.revision AND a.instance_id=i.id
      )))
$$;
