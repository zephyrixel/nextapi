-- Never filter to the expected call. Extra rows anywhere in a fresh database must fail.
-- Keep fixed business IDs. Check generated references against their owners and omit wall time.
WITH subject AS (SELECT id FROM users)
SELECT jsonb_build_object(
    'quotes', ARRAY(SELECT jsonb_build_object(
        'call', id = $1, 'price', price_id, 'route', route_id, 'revision', revision,
        'reserved', trim_scale(reserved)::text, 'excluded', excluded, 'subscription', subscription_id,
        'factor', trim_scale(price_factor)::text, 'grant_revision', grant_revision, 'affinity', affinity,
        'usage_only', usage_only, 'tariff', tariff_revision, 'enforce_window', enforce_grant_window)
        FROM quotes),
    'holds', ARRAY(SELECT jsonb_build_array(id = $1, active, extended_to) FROM holds),
    'lines', ARRAY(SELECT jsonb_build_array(
        l.hold_id = $1, l.line_no, l.owner_id = (TABLE subject), trim_scale(l.amount)::text,
        w.scope_kind, w.scope_id, w.dimension)
        FROM hold_lines l LEFT JOIN quota_windows w ON w.id = l.window_id ORDER BY l.line_no),
    'wallets', ARRAY(SELECT jsonb_build_array(
        owner_id = (TABLE subject), currency, trim_scale(booked)::text, trim_scale(held)::text)
        FROM wallets),
    'windows', ARRAY(SELECT jsonb_build_array(
        scope_kind, scope_id, dimension, generation, trim_scale(ceiling)::text,
        trim_scale(held)::text, trim_scale(used)::text)
        FROM quota_windows ORDER BY scope_kind, scope_id, dimension),
    'calls', ARRAY(SELECT jsonb_build_object(
        'call', id = $1, 'owner', user_id = (TABLE subject), 'grant', grant_id, 'group', group_id,
        'model', model, 'stream', stream, 'state', state, 'generation', generation, 'dimension', dimension,
        'units', units, 'amount', trim_scale(amount)::text, 'delivered', ended,
        'bound', output_attempt = (SELECT id FROM attempts WHERE call_id = $1)) FROM calls),
    'slots', ARRAY(SELECT jsonb_build_array(
        holder = $1, generation, kind, hold_until_confirmed, CASE WHEN kind = 'user' THEN resource_id = (TABLE subject)
                                           ELSE resource_id = 13 END) FROM slot ORDER BY kind),
    'attempts', ARRAY(SELECT jsonb_build_object(
        'call', call_id = $1, 'ordinal', ordinal, 'account', account_id, 'multiplier', trim_scale(multiplier)::text,
        'acceptance', acceptance, 'cause', cause, 'cost', trim_scale(cost)::text,
        'finished', finished_at IS NOT NULL, 'first_output', first_output_at IS NOT NULL, 'binding', binding_id)
        FROM attempts),
    'observations', ARRAY(SELECT jsonb_build_array(
        attempt_id = (SELECT id FROM attempts WHERE call_id = $1), dimension, evidence_no,
        units, source, input_units, service_tier, cached_input, cache_written) FROM observations),
    'settlements', ARRAY(SELECT jsonb_build_array(
        business_kind, business_id = $1, fee_kind, trim_scale(amount)::text) FROM settlements),
    'entries', ARRAY(SELECT jsonb_build_array(
        settlement_id = (SELECT id FROM settlements WHERE business_id = $1),
        line_no, owner_id = (TABLE subject), trim_scale(change)::text) FROM entries ORDER BY line_no),
    'outbox', ARRAY(SELECT jsonb_build_array(source = $1, kind) FROM outbox ORDER BY kind)
)
