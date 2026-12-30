-- The price and the call freeze the unit separately from token accounting.
ALTER TABLE prices DROP CONSTRAINT prices_dimension_check,
  ADD CHECK (dimension IN ('total_tokens','images','search_success','cache_storage','speech','audio','realtime_audio','video'));
ALTER TABLE calls DROP CONSTRAINT calls_dimension_check,
  ADD CHECK (dimension IN ('total_tokens','images','search_success','cache_storage','speech','audio','realtime_audio','video'));

-- Expose the local call id only. Remote names are sealed and never taken
-- from the caller, even for GET and DELETE. Rotation of an existing grant
-- retains generation, replacing its owner invalidates every old reference.
CREATE TABLE provider_objects (
    call_id bigint PRIMARY KEY REFERENCES calls,
    kind text NOT NULL CHECK(kind IN ('cache','interaction','video')),
    account_id bigint NOT NULL REFERENCES accounts,
    authorization_generation bigint NOT NULL,
    upstream text NOT NULL,
    sealed bytea NOT NULL,
    expires_at timestamptz NOT NULL,
    tokens bigint CHECK(tokens>0),
    modifying bigint REFERENCES calls,
    version bigint NOT NULL DEFAULT 1
);
CREATE INDEX provider_objects_expiry ON provider_objects(expires_at);
