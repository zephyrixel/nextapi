-- Refreshing a grant or passing a generic resource probe does not prove
-- entitlement to a particular model. A new binding clears these exclusions.
CREATE TABLE model_pauses (
    account_id bigint NOT NULL REFERENCES account_authorizations ON DELETE CASCADE,
    model text NOT NULL,
    reason text NOT NULL CHECK (reason IN ('permission','limited','unavailable')),
    retry_at timestamptz,
    PRIMARY KEY (account_id,model),
    CHECK ((reason='permission') = (retry_at IS NULL))
);

CREATE VIEW inference_routes AS
SELECT a.*,r.model
FROM inference_accounts a JOIN routes r ON r.group_id=a.group_id
WHERE NOT EXISTS (
    SELECT FROM model_pauses p WHERE p.account_id=a.id AND p.model=r.model
        AND (p.retry_at IS NULL OR p.retry_at>now())
);
