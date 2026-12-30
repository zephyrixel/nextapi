-- Invalidate transports on logout of the delegation, account disablement,
-- password reset and privilege changes, including otherwise idle SSE streams.
CREATE VIEW active_mcp_grants AS
 SELECT g.* FROM mcp_grants g JOIN users u ON u.id=g.user_id
 WHERE u.enabled AND u.revision=g.revision AND u.password_generation=g.generation
 AND g.revoked_at IS NULL AND g.access_until>clock_timestamp() AND g.expires_at>clock_timestamp();
ALTER TABLE mcp_sessions ADD stream_revision bigint NOT NULL DEFAULT 0;
CREATE INDEX mcp_client_grants ON mcp_grants(client_id);
CREATE INDEX mcp_expired_codes ON mcp_grants(code_until) WHERE access_hash IS NULL;
CREATE INDEX mcp_expired_grants ON mcp_grants(expires_at);
CREATE INDEX mcp_unused_clients ON mcp_clients(registered_at);
CREATE INDEX mcp_rotation_family ON mcp_rotations(delegation);
