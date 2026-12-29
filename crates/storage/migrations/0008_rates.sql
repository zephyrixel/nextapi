ALTER TABLE prices ADD COLUMN denominator bigint NOT NULL DEFAULT 1 CHECK(denominator>0);
ALTER TABLE prices ADD COLUMN factors text[] NOT NULL DEFAULT '{}';
ALTER TABLE prices ADD COLUMN source text NOT NULL DEFAULT 'explicit'
    CHECK(source IN ('explicit','channel','catalog','approved'));
ALTER TABLE prices ADD COLUMN priority smallint GENERATED ALWAYS AS
    (CASE source WHEN 'explicit' THEN 1 WHEN 'channel' THEN 2 WHEN 'catalog' THEN 3 ELSE 4 END) STORED;

CREATE INDEX price_priority ON prices(group_id,model,priority,id DESC);
