-- Logical routes refer only to deployment-owned, validated transports.
CREATE TABLE proxy_routes(
 id bigint PRIMARY KEY, name text NOT NULL UNIQUE, transport text NOT NULL,
 fallback text, expires_at timestamptz, revision bigint NOT NULL DEFAULT 1,
 CHECK(transport IS DISTINCT FROM fallback)
);
CREATE INDEX proxy_quality ON probe_samples(proxy_name,sampled_at DESC);
