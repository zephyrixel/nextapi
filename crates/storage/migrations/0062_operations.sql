ALTER TABLE prices DROP CONSTRAINT prices_basis_check,
 ADD CHECK(basis IN ('requested','upstream','channel','response'));
ALTER TABLE installation ADD COLUMN show_failures boolean NOT NULL DEFAULT true;
ALTER TABLE image_stores ADD COLUMN retired_at timestamptz,
 ADD CHECK(retired_at IS NULL OR NOT active);
CREATE TABLE capacity_samples (
 bucket timestamptz NOT NULL,
 group_id bigint NOT NULL,
 active bigint NOT NULL,
 capacity bigint NOT NULL,
 healthy bigint NOT NULL,
 accounts bigint NOT NULL,
 PRIMARY KEY(bucket,group_id)
);
-- A shared provider contributes once to the fleet, once to each member group.
CREATE VIEW fleet_capacity AS
WITH targets AS (
 SELECT a.id,0::bigint group_id FROM accounts a WHERE enabled
 UNION ALL SELECT a.id,m.group_id FROM accounts a JOIN account_groups m ON m.account_id=a.id WHERE enabled
), load AS (
 SELECT resource_id,count(*) busy FROM slot WHERE kind='account' AND (hold_until_confirmed OR expires_at>now()) GROUP BY resource_id
)
SELECT t.group_id,sum(coalesce(l.busy,0))::bigint active,sum(c.ceiling)::bigint capacity,
 count(*) FILTER(WHERE h.health='healthy' AND h.next_check>now() AND h.expires_at>now() AND h.leased_until IS NULL
   AND (a.paused_until IS NULL OR a.paused_until<=now())) healthy,count(*) accounts
FROM targets t JOIN accounts a ON a.id=t.id JOIN capacity c ON c.resource_id=t.id AND c.kind='account'
LEFT JOIN account_authorizations h ON h.account_id=t.id LEFT JOIN load l ON l.resource_id=t.id GROUP BY t.group_id;
