CREATE TABLE wallets (
 owner_id bigint PRIMARY KEY REFERENCES users, currency currency_code NOT NULL DEFAULT 'USD' CHECK(currency='USD'),
 booked ledger_amount NOT NULL DEFAULT 0, held ledger_amount NOT NULL DEFAULT 0 CHECK(held>=0)
);
CREATE TABLE settlements (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'), business_kind text NOT NULL,
 business_id bigint NOT NULL, fee_kind text NOT NULL, amount ledger_amount NOT NULL,
 UNIQUE(business_kind,business_id,fee_kind)
);
CREATE TABLE entries (
 settlement_id bigint REFERENCES settlements, line_no integer, owner_id bigint NOT NULL REFERENCES wallets,
 change ledger_amount NOT NULL, created_at timestamptz NOT NULL DEFAULT now(),
 PRIMARY KEY(settlement_id,line_no)
);
CREATE INDEX entries_owner ON entries(owner_id,created_at DESC,settlement_id DESC);
CREATE TABLE orders (
 id bigint PRIMARY KEY, owner_id bigint NOT NULL REFERENCES wallets, instance_id bigint NOT NULL,
 product text NOT NULL, minor_units bigint NOT NULL CHECK(minor_units>0),
 currency currency_code NOT NULL CHECK(currency='USD'), created_at timestamptz NOT NULL DEFAULT now(),
 expires_at timestamptz NOT NULL DEFAULT now()+interval '30 minutes', paid_at timestamptz
);
CREATE INDEX orders_owner ON orders(owner_id,created_at DESC,id DESC);
CREATE TABLE receipts (
 instance_id bigint, transaction_id bigint, order_id bigint NOT NULL REFERENCES orders,
 minor_units bigint NOT NULL, received_at timestamptz NOT NULL DEFAULT now(), PRIMARY KEY(instance_id,transaction_id)
);
CREATE TABLE fulfillments (
 order_id bigint REFERENCES orders, benefit_id text, settlement_id bigint NOT NULL UNIQUE REFERENCES settlements,
 PRIMARY KEY(order_id,benefit_id)
);
CREATE TABLE work (
 id bigint PRIMARY KEY DEFAULT nextval('entity_id'), action_kind text NOT NULL, business_id bigint NOT NULL,
 step integer NOT NULL, available_at timestamptz NOT NULL, owner bigint, generation bigint NOT NULL DEFAULT 1,
 lease_until timestamptz, attempts integer NOT NULL DEFAULT 0, UNIQUE(action_kind,business_id,step)
);
CREATE INDEX work_available ON work(available_at,id) WHERE owner IS NULL;
CREATE INDEX work_leased ON work(lease_until,id) WHERE owner IS NOT NULL;
