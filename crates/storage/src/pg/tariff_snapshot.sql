SELECT current.revision,
       coalesce(current.usage_only,false) usage_only,
       coalesce(current.enforce_grant_window,true) enforce_grant_window,
       coalesce(periods.facts,'[]'::jsonb) periods
FROM (VALUES (1)) singleton(n)
LEFT JOIN LATERAL (
    SELECT revision,usage_only,enforce_grant_window
    FROM tariffs WHERE group_id=tariff_input.group_id AND effective_at<=tariff_input.at
    ORDER BY revision DESC LIMIT 1
) current ON true
CROSS JOIN LATERAL (
    SELECT jsonb_agg(jsonb_build_object(
        'layer', p.layer, 'zone', p.zone, 'factor', p.factor::text, 'weekdays', p.weekdays,
        'start_minute', p.start_minute, 'end_minute', p.end_minute,
        'minute', (extract(hour FROM t.local_time)*60+extract(minute FROM t.local_time))::int,
        'day', extract(isodow FROM t.local_time)::int
    ) ORDER BY p.layer,p.start_minute) facts
    FROM tariff_periods p
    CROSS JOIN LATERAL (SELECT tariff_input.at AT TIME ZONE p.zone AS local_time) t
    WHERE (p.group_id,p.revision)=(tariff_input.group_id,current.revision)
) periods
