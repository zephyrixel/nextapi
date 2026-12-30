-- Refreshing a session must not count as a new proof of presence.
ALTER TABLE sessions ADD authenticated_at timestamptz;
ALTER TABLE passkeys ADD sign_count bigint NOT NULL DEFAULT 0 CHECK(sign_count>=0);
CREATE INDEX organization_scope ON organization_identities(organization,issuer);
CREATE INDEX notification_owner ON notification_addresses(user_id,id) WHERE enabled;
CREATE FUNCTION cancel_notifications() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 DELETE FROM notification_deliveries WHERE destination=NEW.id;
 RETURN NULL;
END $$;
CREATE TRIGGER disable_notifications AFTER UPDATE OF enabled,verified_at ON notification_addresses
 FOR EACH ROW WHEN (NOT NEW.enabled OR NEW.verified_at<>OLD.verified_at)
 EXECUTE FUNCTION cancel_notifications();
