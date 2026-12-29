CREATE TABLE subscriptions (
    id bigint PRIMARY KEY, user_id bigint NOT NULL, group_id bigint NOT NULL,
    FOREIGN KEY(user_id,group_id) REFERENCES memberships,
    UNIQUE(user_id,group_id), timezone text NOT NULL, anchor timestamptz NOT NULL,
    valid_until timestamptz NOT NULL CHECK(valid_until>anchor), generation bigint NOT NULL DEFAULT 1
);
CREATE TABLE subscription_periods (
    subscription_id bigint REFERENCES subscriptions, generation bigint, starts_at timestamptz NOT NULL,
    ends_at timestamptz NOT NULL CHECK(ends_at>starts_at), PRIMARY KEY(subscription_id,generation)
);
CREATE TABLE quota_windows (
    id bigint PRIMARY KEY DEFAULT nextval('entity_id'), scope_kind text NOT NULL
        CHECK(scope_kind IN ('invocation','subscription','account','platform')),
    scope_id bigint NOT NULL, dimension text NOT NULL DEFAULT 'charge', generation bigint NOT NULL,
    starts_at timestamptz NOT NULL, ends_at timestamptz CHECK(ends_at>starts_at),
    timezone text NOT NULL DEFAULT 'UTC', anchor timestamptz NOT NULL DEFAULT now(),
    ceiling ledger_amount NOT NULL CHECK(ceiling>=0),
    used ledger_amount NOT NULL DEFAULT 0 CHECK(used>=0), held ledger_amount NOT NULL DEFAULT 0 CHECK(held>=0),
    UNIQUE(scope_kind,scope_id,dimension,starts_at,generation)
);
ALTER TABLE grants ADD COLUMN window_id bigint REFERENCES quota_windows;
ALTER TABLE quotes ADD COLUMN subscription_id bigint REFERENCES subscriptions;
ALTER TABLE hold_lines ALTER COLUMN owner_id DROP NOT NULL;
ALTER TABLE hold_lines ADD COLUMN window_id bigint REFERENCES quota_windows;
ALTER TABLE hold_lines ADD CONSTRAINT one_source CHECK(num_nonnulls(owner_id,window_id)=1);
CREATE UNIQUE INDEX held_window ON hold_lines(hold_id,window_id) WHERE window_id IS NOT NULL;
CREATE TABLE window_entries (
    window_id bigint REFERENCES quota_windows, call_id bigint REFERENCES calls,
    charge ledger_amount NOT NULL CHECK(charge>=0), PRIMARY KEY(window_id,call_id)
);
CREATE TABLE adjustments (
    id bigint PRIMARY KEY, actor bigint NOT NULL REFERENCES users, owner_id bigint NOT NULL REFERENCES wallets,
    reason text NOT NULL CHECK(length(trim(reason))>0), original_id bigint REFERENCES settlements,
    settlement_id bigint NOT NULL UNIQUE REFERENCES settlements
);
CREATE VIEW wallet_reconciliation AS
    SELECT w.owner_id,w.booked,w.held,coalesce(e.net,0) expected_booked,coalesce(h.locked,0) expected_held
    FROM wallets w
    LEFT JOIN (SELECT owner_id,sum(change) net FROM entries GROUP BY owner_id) e USING(owner_id)
    LEFT JOIN (SELECT owner_id,sum(amount) locked FROM holds JOIN hold_lines ON id=hold_id
               WHERE active AND owner_id IS NOT NULL GROUP BY owner_id) h USING(owner_id);
