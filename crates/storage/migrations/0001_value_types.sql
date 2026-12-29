-- D0. Domain constraints also apply to temporary tables in the contract test.
CREATE DOMAIN positive_id AS bigint CHECK (VALUE > 0);
CREATE DOMAIN currency_code AS text CHECK (VALUE COLLATE "C" ~ '^[A-Z]{3}$');
CREATE DOMAIN ledger_amount AS numeric(28,8)
    CHECK (VALUE <> 'NaN'::numeric);
