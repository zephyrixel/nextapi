-- Pre-admission rejections have no call ID. Store counts only.
CREATE TABLE ingress_minutes (
    bucket timestamptz PRIMARY KEY,
    unauthorized bigint NOT NULL,
    forbidden bigint NOT NULL,
    throttled bigint NOT NULL,
    other bigint NOT NULL
);
