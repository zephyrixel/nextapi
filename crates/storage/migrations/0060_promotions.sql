-- Public registration campaigns, separate from single-use invitations.
CREATE TABLE promotions (
    id bigint PRIMARY KEY,
    label text NOT NULL CHECK(length(label) BETWEEN 1 AND 128),
    digest bytea NOT NULL UNIQUE,
    domain text,
    reward ledger_amount NOT NULL CHECK(reward>0),
    starts_at timestamptz NOT NULL,
    ends_at timestamptz NOT NULL CHECK(ends_at>starts_at),
    use_limit integer NOT NULL CHECK(use_limit>0),
    used integer NOT NULL DEFAULT 0 CHECK(used BETWEEN 0 AND use_limit),
    revision bigint NOT NULL DEFAULT 1,
    retired_at timestamptz
);

CREATE TABLE promotion_uses (
    id bigint PRIMARY KEY,
    promotion_id bigint NOT NULL REFERENCES promotions,
    revision bigint NOT NULL,
    user_id bigint NOT NULL UNIQUE REFERENCES users,
    settlement_id bigint NOT NULL UNIQUE REFERENCES settlements,
    used_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX promotion_history ON promotion_uses(promotion_id,id DESC);

-- The same predicate is used for preview and the atomic allocation of a use.
CREATE VIEW available_promotions AS SELECT * FROM promotions
WHERE retired_at IS NULL AND used < use_limit
  AND starts_at <= clock_timestamp() AND ends_at > clock_timestamp();
