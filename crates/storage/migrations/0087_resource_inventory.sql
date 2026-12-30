-- This is also the export allow-list. Transport names are references to
-- operator configuration. No authorization or custom headers are selected.
CREATE VIEW resource_inventory AS
SELECT a.id,coalesce(s.source,'nextapi') AS source,coalesce(s.external_id,a.id::text) AS external_id,
 a.name,a.platform,c.ceiling AS capacity,a.cost_multiplier,a.proxy_name AS proxy,
 ARRAY(SELECT group_id::text FROM account_groups WHERE account_id=a.id ORDER BY group_id) AS groups
FROM accounts a JOIN capacity c ON c.kind='account' AND c.resource_id=a.id
LEFT JOIN provisioning_sources s ON s.account_id=a.id WHERE a.parent_id IS NULL;

-- A paid observation requires a distinct invoice line. Estimated amounts are
-- retained alongside it and never copied to the actual amount.
ALTER TABLE cost_samples ADD invoice_line text UNIQUE,
 ADD CHECK ((paid IS NULL)=(invoice_line IS NULL));
CREATE INDEX recent_settlements ON calls(user_id,id DESC);
