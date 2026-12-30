-- Changing a published model alias fences queued admissions using the old price.
CREATE FUNCTION invalidate_default_route() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 PERFORM id FROM groups WHERE id IN (OLD.group_id,NEW.group_id) ORDER BY id FOR NO KEY UPDATE;
 UPDATE groups SET revision=revision+1 WHERE id IN (OLD.group_id,NEW.group_id);
 RETURN NULL;
END $$;
CREATE TRIGGER default_route_revision AFTER UPDATE OF group_id,fallback_model ON routing_defaults
 FOR EACH ROW WHEN ((OLD.group_id,OLD.fallback_model) IS DISTINCT FROM (NEW.group_id,NEW.fallback_model))
 EXECUTE FUNCTION invalidate_default_route();
CREATE INDEX ordered_groups ON groups(sort_order,created_at DESC,id DESC);
