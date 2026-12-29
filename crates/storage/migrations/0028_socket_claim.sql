-- Claim a turn before checking capacity or reserving funds. The unique
-- constraint is immediate. Only the reference to the new call waits for A.
ALTER TABLE socket_turns ALTER CONSTRAINT socket_turns_call_id_fkey
    DEFERRABLE INITIALLY DEFERRED;
