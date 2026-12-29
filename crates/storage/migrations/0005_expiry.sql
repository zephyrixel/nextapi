-- Notify on new responsibilities. A renewal can only postpone an existing
-- deadline. Rechecking at the previous deadline covers it without traffic.
CREATE FUNCTION announce_due() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  PERFORM pg_notify('nextapi_due', (extract(epoch FROM NEW.expires_at)*1000)::bigint::text);
  RETURN NEW;
END $$;
CREATE TRIGGER inserted_call AFTER INSERT ON calls FOR EACH ROW EXECUTE FUNCTION announce_due();
