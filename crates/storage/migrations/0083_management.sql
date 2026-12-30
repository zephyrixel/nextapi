CREATE TABLE mcp_clients(
 id text PRIMARY KEY, name text NOT NULL, redirects text[] NOT NULL,
 registered_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE mcp_grants(
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'), user_id bigint NOT NULL REFERENCES users,
 revision bigint NOT NULL, generation bigint NOT NULL, client_id text NOT NULL REFERENCES mcp_clients,
 scopes text[] NOT NULL CHECK(cardinality(scopes)>0), redirect text NOT NULL, challenge text NOT NULL,
 code_hash bytea UNIQUE, code_until timestamptz NOT NULL DEFAULT now()+interval '90 seconds',
 access_hash bytea UNIQUE, access_until timestamptz, refresh_hash bytea UNIQUE,
 issued_at timestamptz NOT NULL DEFAULT now(), expires_at timestamptz NOT NULL DEFAULT now()+interval '30 days',
 revoked_at timestamptz
);
CREATE INDEX mcp_owner ON mcp_grants(user_id,id DESC);
CREATE TABLE mcp_rotations(
 digest bytea PRIMARY KEY, delegation bigint NOT NULL REFERENCES mcp_grants ON DELETE CASCADE
);
CREATE TABLE mcp_sessions(
 digest bytea PRIMARY KEY, delegation bigint NOT NULL REFERENCES mcp_grants ON DELETE CASCADE,
 protocol text NOT NULL, ready boolean NOT NULL DEFAULT false,
 expires_at timestamptz NOT NULL DEFAULT now()+interval '30 minutes'
);
CREATE INDEX mcp_expiry ON mcp_sessions(expires_at);
CREATE INDEX mcp_binding ON mcp_sessions(delegation);
