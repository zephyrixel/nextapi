-- A queued image receives a shorter lease when a worker starts sending.
-- Wake every recovery listener after commit, including on another replica.
CREATE TRIGGER earlier_call_deadline AFTER UPDATE OF expires_at ON calls
    FOR EACH ROW WHEN (NEW.state IN ('running','waiting') AND NEW.expires_at<OLD.expires_at)
    EXECUTE FUNCTION announce_due();

CREATE FUNCTION announce_retention() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('nextapi_due', (extract(epoch FROM NEW.retain_until)*1000)::bigint::text);
    RETURN NULL;
END $$;
CREATE TRIGGER earlier_image_retention AFTER UPDATE OF retain_until ON image_jobs
    FOR EACH ROW WHEN (NEW.state='completed' AND NEW.retain_until<OLD.retain_until)
    EXECUTE FUNCTION announce_retention();
