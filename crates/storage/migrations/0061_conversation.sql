-- No provider response IDs or unsealed prompts in the catalogue.
CREATE TABLE conversation_history (
 call_id bigint PRIMARY KEY REFERENCES calls,
 sealed bytea NOT NULL CHECK(octet_length(sealed) <= 1048576),
 expires_at timestamptz NOT NULL DEFAULT (now()+interval '1 hour')
);
CREATE INDEX conversation_expiry ON conversation_history(expires_at);
ALTER TABLE observations ADD COLUMN cache_written bigint
 CHECK (cache_written >= 0 AND cache_written + coalesce(cached_input,0) <= input_units);
