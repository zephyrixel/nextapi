-- Intentionally disjoint from external_identities and authorization_flows.
ALTER TABLE external_checkouts ADD COLUMN prepay_dispatched_at timestamptz;
CREATE TABLE wechat_order_flows (
    order_id bigint PRIMARY KEY REFERENCES external_checkouts,
    state_digest bytea UNIQUE NOT NULL,
    browser_digest bytea NOT NULL,
    session_digest bytea NOT NULL REFERENCES sessions(digest) ON DELETE CASCADE,
    expires_at timestamptz NOT NULL
);
