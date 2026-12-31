-- One installation, one operator-selected backup source, one outstanding request.
-- The operations and audit tables retain the history of accepted commands.
CREATE TABLE backup_agent (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    checked_at timestamptz NOT NULL,
    request_id bigint,
    requested_at timestamptz,
    phase text NOT NULL DEFAULT 'idle' CHECK (phase IN ('idle','queued','running','verified','failed')),
    finished_at timestamptz,
    CHECK ((phase='idle') = (request_id IS NULL)),
    CHECK ((phase='idle') = (requested_at IS NULL)),
    CHECK ((phase IN ('verified','failed')) = (finished_at IS NOT NULL))
);

CREATE VIEW backup_status AS
SELECT *, checked_at > now() - interval '5 minutes' AS online
FROM backup_agent;
