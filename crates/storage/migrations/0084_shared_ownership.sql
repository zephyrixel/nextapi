-- A child can use only groups held by its authorization owner. The deferred
-- FK permits an atomic replacement of the owner's complete group list.
ALTER TABLE account_groups ADD shared_owner bigint,
 ADD FOREIGN KEY(shared_owner,group_id) REFERENCES account_groups(account_id,group_id)
 DEFERRABLE INITIALLY DEFERRED;
CREATE INDEX shared_group ON account_groups(shared_owner,group_id) WHERE shared_owner IS NOT NULL;
CREATE OR REPLACE FUNCTION match_platform() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 SELECT a.parent_id INTO NEW.shared_owner FROM accounts a
 JOIN channels c ON c.group_id=NEW.group_id JOIN groups g ON g.id=c.group_id
 WHERE a.id=NEW.account_id AND (c.platform=a.platform OR g.composite) FOR SHARE OF g;
 IF NOT FOUND THEN
  RAISE EXCEPTION 'incompatible platform' USING ERRCODE='23514';
 END IF;
 RETURN NEW;
END $$;
UPDATE account_groups ag SET shared_owner=a.parent_id FROM accounts a
 WHERE a.id=ag.account_id AND a.parent_id IS NOT NULL;

CREATE FUNCTION require_capacity_owner() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE owner_id bigint;
BEGIN
 IF TG_TABLE_NAME='capacity' THEN owner_id:=NEW.resource_id;
 ELSE owner_id:=NEW.account_id; END IF;
 IF owner_id IS DISTINCT FROM capacity_owner(owner_id) THEN
  RAISE EXCEPTION 'shared resource' USING ERRCODE='23514';
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER authorization_owner BEFORE INSERT OR UPDATE OF account_id ON account_authorizations
 FOR EACH ROW EXECUTE FUNCTION require_capacity_owner();
CREATE TRIGGER capacity_root BEFORE INSERT OR UPDATE OF resource_id,kind ON capacity
 FOR EACH ROW WHEN (NEW.kind='account') EXECUTE FUNCTION require_capacity_owner();
