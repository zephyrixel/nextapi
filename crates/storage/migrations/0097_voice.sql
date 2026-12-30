-- A local id is never a provider voice id. In-flight mutations stay
-- unavailable after uncertain delivery until reconciled.
CREATE TABLE voice_profiles (
 id bigint PRIMARY KEY, owner_id bigint NOT NULL REFERENCES users,
 grant_id bigint NOT NULL REFERENCES grants, group_id bigint NOT NULL REFERENCES groups,
 account_id bigint NOT NULL REFERENCES accounts, binding_id bigint NOT NULL,
 provider text NOT NULL, model text NOT NULL, name text NOT NULL CHECK(length(name) BETWEEN 1 AND 80),
 remote_id text CHECK(length(remote_id) BETWEEN 1 AND 256),
 state text NOT NULL CHECK(state IN ('creating','ready','updating','deleting','review','deleted','failed')),
 revision bigint NOT NULL DEFAULT 1, updated_at timestamptz NOT NULL DEFAULT now(),
 CHECK(state NOT IN ('ready','updating','deleting') OR remote_id IS NOT NULL),
 UNIQUE(binding_id,remote_id)
);
CREATE INDEX voice_owner ON voice_profiles(owner_id,grant_id,group_id);
CREATE INDEX voice_pending ON voice_profiles(updated_at) WHERE state IN ('creating','updating','deleting');
-- Realtime additionally uses a single independent slot per caller.
CREATE UNIQUE INDEX one_realtime_per_user ON calls(user_id)
 WHERE dimension='realtime' AND state='running';
