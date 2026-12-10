-- Performance fixtures (pg-a only): 5M-row narrow table and a 200-column wide table.
CREATE SCHEMA perf;
CREATE TABLE perf.events AS
SELECT g::bigint AS id, (1 + (g::bigint * 7919) % 20000)::int AS customer_id,
       (ARRAY['view','click','cart','purchase','refund'])[1 + g % 5] AS kind,
       timestamptz '2025-01-01' + (g || ' seconds')::interval AS at,
       (g % 100000) / 100.0 AS amount, md5(g::text) AS payload
FROM generate_series(1, 5000000) g;
ALTER TABLE perf.events ADD PRIMARY KEY (id);
CREATE INDEX events_customer_idx ON perf.events(customer_id);
DO $$
DECLARE cols text; vals text;
BEGIN
  SELECT string_agg(format('c%s %s', i, CASE i % 4 WHEN 0 THEN 'int' WHEN 1 THEN 'text' WHEN 2 THEN 'numeric(10,2)' ELSE 'timestamptz' END), ', '),
         string_agg(CASE i % 4 WHEN 0 THEN 'g' WHEN 1 THEN format('''v%s_'' || g', i) WHEN 2 THEN 'g / 7.0' ELSE 'now() - (g || '' min'')::interval' END, ', ')
  INTO cols, vals FROM generate_series(1, 200) i;
  EXECUTE 'CREATE TABLE perf.wide (id int PRIMARY KEY, ' || cols || ')';
  EXECUTE 'INSERT INTO perf.wide SELECT g, ' || vals || ' FROM generate_series(1, 10000) g';
END $$;
ANALYZE;
