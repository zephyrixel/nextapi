-- Keep terminal billing evidence when the downloadable bytes expire.
CREATE INDEX image_retention ON image_jobs(retain_until,call_id) WHERE state='completed';
CREATE INDEX image_ready ON image_jobs(expires_at,call_id) WHERE state='queued';
