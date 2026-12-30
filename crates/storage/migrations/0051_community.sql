CREATE TABLE announcements (
    id bigint PRIMARY KEY,
    group_id bigint REFERENCES groups,
    title text NOT NULL CHECK (length(title) BETWEEN 1 AND 128),
    body text NOT NULL CHECK (length(body) BETWEEN 1 AND 8192),
    revision bigint NOT NULL DEFAULT 1,
    published_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    withdrawn_at timestamptz,
    CHECK (expires_at>published_at)
);
CREATE INDEX announcements_active ON announcements (expires_at) WHERE withdrawn_at IS NULL;
CREATE TABLE announcement_reads (
    announcement bigint REFERENCES announcements,
    revision bigint NOT NULL,
    user_id bigint REFERENCES users,
    read_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (announcement,revision,user_id)
);
CREATE FUNCTION visible_announcements(subject bigint) RETURNS SETOF announcements LANGUAGE sql STABLE AS $$
    SELECT n.* FROM announcements n
    WHERE withdrawn_at IS NULL AND published_at<=now() AND expires_at>now()
        AND (group_id IS NULL OR EXISTS (SELECT FROM memberships WHERE user_id=subject AND group_id=n.group_id))
$$;

CREATE TABLE credit_vouchers (
    id bigint PRIMARY KEY,
    digest bytea UNIQUE NOT NULL,
    beneficiary bigint REFERENCES users,
    value ledger_amount NOT NULL CHECK (value>0),
    expires_at timestamptz NOT NULL,
    redeemed_by bigint REFERENCES users,
    settlement_id bigint UNIQUE REFERENCES settlements,
    redeemed_at timestamptz,
    revoked_at timestamptz,
    CHECK (redeemed_by IS NULL OR beneficiary IS NULL OR redeemed_by=beneficiary),
    CHECK ((redeemed_at IS NULL)=(redeemed_by IS NULL)),
    CHECK ((settlement_id IS NULL)=(redeemed_by IS NULL)),
    CHECK (redeemed_at IS NULL OR revoked_at IS NULL)
);
