WITH q AS (
  INSERT INTO quotes(id,price_id,reserved,route_id,revision,excluded,subscription_id,price_factor,grant_revision,affinity,usage_only,tariff_revision,enforce_grant_window)
  SELECT $1,$2,$3,$4,$5,$6,$14,$16::text::ledger_amount,$17,$18,$19,$20,$21 RETURNING id
), c AS (
  INSERT INTO calls(id,user_id,grant_id,group_id,model,stream,state,generation,expires_at,dimension)
  SELECT id,$7,$8,$9,$10,$11,'running',1,$12,$13 FROM q RETURNING id
), h AS (INSERT INTO holds(id) SELECT id FROM c RETURNING id), lines AS (
INSERT INTO hold_lines(hold_id,line_no,owner_id,amount,window_id)
SELECT h.id,1,$7,$3,NULL FROM h WHERE $14::bigint IS NULL AND NOT $19
UNION ALL SELECT h.id,ordinality::int+1,NULL,$3,window_id
  FROM h,unnest($15::bigint[]) WITH ORDINALITY w(window_id,ordinality)
RETURNING 1) SELECT id FROM h
