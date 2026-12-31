-- An upgrade must never shorten audit history without an administrator's decision.
CREATE TABLE audit_policy (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    revision bigint NOT NULL DEFAULT 1,
    retention_days integer CHECK (retention_days BETWEEN 30 AND 3650)
);
INSERT INTO audit_policy DEFAULT VALUES;

CREATE INDEX audit_expiry ON audit(created_at, id);
