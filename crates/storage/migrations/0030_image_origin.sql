-- A group may be reconfigured after delivery. Keep the platform of the
-- producing account on the job, independently of the current catalog.
ALTER TABLE image_jobs ADD COLUMN platform text REFERENCES platforms(name);
UPDATE image_jobs j SET platform=a.platform
    FROM calls c JOIN attempts t ON t.call_id=c.id AND t.ordinal=c.generation
        JOIN accounts a ON a.id=t.account_id
        JOIN channels ch ON ch.group_id=c.group_id AND ch.platform=a.platform
    WHERE j.call_id=c.id AND c.dimension='images' AND j.account_id=t.account_id
        AND (j.owner_id,j.grant_id,j.group_id)=(c.user_id,c.grant_id,c.group_id);
-- Inconsistent historical bindings must be reconciled before upgrading.
ALTER TABLE image_jobs ALTER COLUMN platform SET NOT NULL;
