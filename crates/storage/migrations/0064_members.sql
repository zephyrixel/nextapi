-- Revoking membership must not erase settled, held or disputed liabilities.
ALTER TABLE grants DROP CONSTRAINT grants_user_id_group_id_fkey,
 ADD FOREIGN KEY(user_id) REFERENCES users, ADD FOREIGN KEY(group_id) REFERENCES groups;
ALTER TABLE subscriptions DROP CONSTRAINT subscriptions_user_id_group_id_fkey,
 ADD FOREIGN KEY(user_id) REFERENCES users, ADD FOREIGN KEY(group_id) REFERENCES groups;

CREATE FUNCTION check_live_membership() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 PERFORM FROM memberships WHERE group_id=NEW.group_id AND user_id=NEW.user_id FOR KEY SHARE;
 IF NOT FOUND THEN RAISE EXCEPTION 'membership required' USING ERRCODE='23503'; END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER grant_membership BEFORE INSERT OR UPDATE OF active,group_id,user_id ON grants
 FOR EACH ROW WHEN (NEW.active) EXECUTE FUNCTION check_live_membership();
CREATE TRIGGER subscription_membership BEFORE INSERT OR UPDATE OF revoked_at,group_id,user_id ON subscriptions
 FOR EACH ROW WHEN (NEW.revoked_at IS NULL) EXECUTE FUNCTION check_live_membership();
ALTER TABLE users ADD COLUMN deleted_at timestamptz, ADD COLUMN avatar text,
 ADD CHECK(deleted_at IS NULL OR NOT enabled);
