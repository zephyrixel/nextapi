WITH funds AS MATERIALIZED (
  SELECT subscription,windows FROM reserve_funds($7,$9,$13,$3,$8,$15) WHERE NOT $19
  UNION ALL SELECT subscription,windows FROM reserve_usage($13,$3,$8,$9,$15) WHERE $19
), q AS (
  INSERT INTO quotes(id,price_id,reserved,route_id,revision,excluded,subscription_id,price_factor,grant_revision,affinity,usage_only,tariff_revision,enforce_grant_window)
  SELECT $1,$2,$3,$4,$5,$6,subscription,$16::text::ledger_amount,$17,$18,$19,$20,$21 FROM funds RETURNING id
), c AS (
  INSERT INTO calls(id,user_id,grant_id,group_id,model,stream,state,generation,expires_at,dimension)
  SELECT id,$7,$8,$9,$10,$11,'running',1,$12,$14 FROM q RETURNING id
), h AS (INSERT INTO holds(id) SELECT id FROM c RETURNING id), lines AS (
INSERT INTO hold_lines(hold_id,line_no,owner_id,amount,window_id)
SELECT h.id,1,$7,$3,NULL FROM h,funds WHERE subscription IS NULL AND NOT $19
UNION ALL SELECT h.id,ordinality::int+1,NULL,$3,window_id
  FROM h,funds,unnest(funds.windows) WITH ORDINALITY w(window_id,ordinality)
RETURNING 1) SELECT id FROM h
