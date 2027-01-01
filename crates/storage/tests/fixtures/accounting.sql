UPDATE wallets SET booked = 100;
INSERT INTO groups(id, name) VALUES (10, 'local');
INSERT INTO channels VALUES (10, 'simulated');
INSERT INTO routes(id, group_id, model) VALUES (11, 10, 'chat');
INSERT INTO memberships(user_id, group_id, price_factor) SELECT id, 10, 1.25 FROM users;
INSERT INTO prices(id, group_id, model, unit_price, output_unit_price, cached_input_unit_price,
                   flex_multiplier, denominator, starts_at, ends_at)
VALUES (12, 10, 'chat', 2, 3, 0.5, 0.8, 10, now() - interval '1 day', now() + interval '1 day');
INSERT INTO accounts(id, name, enabled, cost_multiplier) VALUES (13, 'primary', true, 0.5);
INSERT INTO account_groups VALUES (13, 10);
INSERT INTO capacity VALUES ('account', 13, 1, 100);
INSERT INTO hard_limits(id, scope_kind, scope_id, dimension, ceiling)
VALUES (15, 'account', 13, 'week', 50);
