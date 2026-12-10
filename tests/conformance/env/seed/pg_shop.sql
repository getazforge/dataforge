-- Synthetic "shop" schema: exercises most object kinds DataGrip introspects.
CREATE ROLE shop_ro NOLOGIN;
CREATE ROLE shop_rw NOLOGIN;
CREATE ROLE analyst LOGIN PASSWORD 'Audit_pass1!';
GRANT shop_ro TO analyst;

CREATE SCHEMA sales;
CREATE SCHEMA catalog;
CREATE SCHEMA audit_log;
CREATE EXTENSION IF NOT EXISTS pgcrypto;

CREATE TYPE sales.order_status AS ENUM ('pending','paid','shipped','delivered','cancelled');
CREATE DOMAIN catalog.sku AS text CHECK (VALUE ~ '^[A-Z]{3}-[0-9]{5}$');
CREATE TYPE catalog.dimensions AS (width_cm numeric, height_cm numeric, depth_cm numeric);
CREATE SEQUENCE sales.invoice_no_seq START 100000 INCREMENT 1;

CREATE TABLE catalog.categories (
  id serial PRIMARY KEY,
  parent_id int REFERENCES catalog.categories(id),
  name text NOT NULL UNIQUE,
  description text
);
COMMENT ON TABLE catalog.categories IS 'Product category tree (self-referencing)';

CREATE TABLE catalog.products (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  sku catalog.sku NOT NULL UNIQUE,
  category_id int NOT NULL REFERENCES catalog.categories(id),
  name varchar(200) NOT NULL,
  price numeric(12,2) NOT NULL CHECK (price >= 0),
  tags text[] NOT NULL DEFAULT '{}',
  attributes jsonb NOT NULL DEFAULT '{}',
  spec_xml xml,
  dims catalog.dimensions,
  thumbnail bytea,
  is_active boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz
);
COMMENT ON COLUMN catalog.products.attributes IS 'Free-form JSON attributes';
CREATE INDEX products_category_idx ON catalog.products(category_id);
CREATE INDEX products_tags_gin ON catalog.products USING gin(tags);
CREATE INDEX products_attr_gin ON catalog.products USING gin(attributes jsonb_path_ops);
CREATE INDEX products_active_name_idx ON catalog.products(lower(name)) WHERE is_active;

CREATE TABLE sales.customers (
  id bigserial PRIMARY KEY,
  email text NOT NULL UNIQUE,
  full_name text NOT NULL,
  phone varchar(32),
  country char(2) NOT NULL DEFAULT 'US',
  birth_date date,
  loyalty_points int NOT NULL DEFAULT 0 CHECK (loyalty_points >= 0),
  notes text,
  external_id uuid NOT NULL DEFAULT gen_random_uuid(),
  last_ip inet,
  created_at timestamp NOT NULL DEFAULT now()
);

CREATE TABLE sales.orders (
  id bigserial PRIMARY KEY,
  customer_id bigint NOT NULL REFERENCES sales.customers(id) ON DELETE RESTRICT,
  status sales.order_status NOT NULL DEFAULT 'pending',
  invoice_no bigint DEFAULT nextval('sales.invoice_no_seq'),
  ordered_at timestamptz NOT NULL DEFAULT now(),
  shipped_at timestamptz,
  total numeric(14,2) NOT NULL DEFAULT 0,
  shipping_address jsonb,
  delivery_window tstzrange,
  CONSTRAINT shipped_after_ordered CHECK (shipped_at IS NULL OR shipped_at >= ordered_at)
);
CREATE INDEX orders_customer_idx ON sales.orders(customer_id);
CREATE INDEX orders_status_date_idx ON sales.orders(status, ordered_at DESC);

CREATE TABLE sales.order_items (
  order_id bigint NOT NULL REFERENCES sales.orders(id) ON DELETE CASCADE,
  line_no smallint NOT NULL,
  product_id bigint NOT NULL REFERENCES catalog.products(id),
  quantity int NOT NULL CHECK (quantity > 0),
  unit_price numeric(12,2) NOT NULL,
  discount_pct real NOT NULL DEFAULT 0,
  line_total numeric(14,2) GENERATED ALWAYS AS (quantity * unit_price) STORED,
  PRIMARY KEY (order_id, line_no)
);
CREATE INDEX order_items_product_idx ON sales.order_items(product_id);

CREATE TABLE sales.payments (
  id bigserial,
  order_id bigint NOT NULL,
  paid_at timestamptz NOT NULL,
  amount numeric(14,2) NOT NULL,
  method text NOT NULL,
  PRIMARY KEY (id, paid_at)
) PARTITION BY RANGE (paid_at);
CREATE TABLE sales.payments_2025 PARTITION OF sales.payments FOR VALUES FROM ('2025-01-01') TO ('2026-01-01');
CREATE TABLE sales.payments_2026 PARTITION OF sales.payments FOR VALUES FROM ('2026-01-01') TO ('2027-01-01');

CREATE TABLE audit_log.changes (
  id bigserial PRIMARY KEY,
  table_name text NOT NULL,
  op char(1) NOT NULL,
  row_pk text,
  old_row jsonb,
  new_row jsonb,
  changed_at timestamptz NOT NULL DEFAULT now(),
  changed_by name NOT NULL DEFAULT current_user
);

CREATE FUNCTION audit_log.log_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  INSERT INTO audit_log.changes(table_name, op, row_pk, old_row, new_row)
  VALUES (TG_TABLE_SCHEMA || '.' || TG_TABLE_NAME, left(TG_OP, 1),
          COALESCE(NEW.id, OLD.id)::text,
          CASE WHEN TG_OP <> 'INSERT' THEN to_jsonb(OLD) END,
          CASE WHEN TG_OP <> 'DELETE' THEN to_jsonb(NEW) END);
  RETURN COALESCE(NEW, OLD);
END $$;

CREATE FUNCTION catalog.touch_updated_at() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN NEW.updated_at := now(); RETURN NEW; END $$;

CREATE TRIGGER products_touch BEFORE UPDATE ON catalog.products
  FOR EACH ROW EXECUTE FUNCTION catalog.touch_updated_at();
CREATE TRIGGER customers_audit AFTER INSERT OR UPDATE OR DELETE ON sales.customers
  FOR EACH ROW EXECUTE FUNCTION audit_log.log_change();

CREATE FUNCTION sales.customer_lifetime_value(p_customer bigint) RETURNS numeric
LANGUAGE sql STABLE AS $$
  SELECT COALESCE(sum(total), 0) FROM sales.orders WHERE customer_id = p_customer AND status <> 'cancelled'
$$;

CREATE FUNCTION sales.top_products(p_limit int DEFAULT 10)
RETURNS TABLE(product_id bigint, name varchar, units bigint) LANGUAGE sql STABLE AS $$
  SELECT p.id, p.name, sum(oi.quantity)::bigint
  FROM sales.order_items oi JOIN catalog.products p ON p.id = oi.product_id
  GROUP BY p.id, p.name ORDER BY 3 DESC LIMIT p_limit
$$;

CREATE PROCEDURE sales.cancel_order(p_order bigint) LANGUAGE plpgsql AS $$
BEGIN
  UPDATE sales.orders SET status = 'cancelled' WHERE id = p_order AND status IN ('pending','paid');
  IF NOT FOUND THEN RAISE EXCEPTION 'order % cannot be cancelled', p_order; END IF;
END $$;

-- data ----------------------------------------------------------------------
INSERT INTO catalog.categories(name, description) VALUES
 ('Electronics','Devices and gadgets'),('Books','Printed and digital'),('Home','Home & kitchen'),
 ('Toys','Toys and games'),('Garden','Outdoor');
INSERT INTO catalog.categories(parent_id, name)
 SELECT 1 + (g % 5), 'Subcategory ' || g FROM generate_series(1, 20) g;

INSERT INTO catalog.products(sku, category_id, name, price, tags, attributes, spec_xml, dims, thumbnail, is_active)
SELECT chr(65 + g % 26) || chr(65 + (g / 26) % 26) || chr(65 + (g / 676) % 26) || '-' || lpad(g::text, 5, '0'),
       1 + g % 25, 'Product ' || g, round((5 + (g * 37 % 9000) / 10.0)::numeric, 2),
       ARRAY['tag' || (g % 7), 'tag' || (g % 11)],
       jsonb_build_object('color', (ARRAY['red','green','blue','black'])[1 + g % 4], 'weight_g', 100 + g % 900,
                          'ratings', jsonb_build_array(g % 5 + 1, (g * 3) % 5 + 1), 'nested', jsonb_build_object('a', g, 'b', NULL)),
       xmlparse(document '<spec><model>M' || g || '</model><warranty years="' || (1 + g % 3) || '"/></spec>'),
       ROW(10 + g % 50, 5 + g % 30, 1 + g % 20)::catalog.dimensions,
       decode(md5(g::text) || md5((g + 1)::text), 'hex'),
       g % 13 <> 0
FROM generate_series(1, 2000) g;

INSERT INTO sales.customers(email, full_name, phone, country, birth_date, loyalty_points, notes, last_ip)
SELECT 'user' || g || '@example.test', 'Test User ' || g,
       CASE WHEN g % 4 = 0 THEN NULL ELSE '+1-555-' || lpad((g % 10000)::text, 4, '0') END,
       (ARRAY['US','DO','ES','MX','DE','FR','JP'])[1 + g % 7],
       date '1960-01-01' + (g * 7 % 18000), g % 5000,
       CASE WHEN g % 10 = 0 THEN repeat('Long synthetic note. ', 40) END,
       ('10.' || g % 256 || '.' || (g / 256) % 256 || '.1')::inet
FROM generate_series(1, 20000) g;

INSERT INTO sales.orders(customer_id, status, ordered_at, shipped_at, shipping_address, delivery_window)
SELECT 1 + (g * 7919) % 20000,
       (ARRAY['pending','paid','shipped','delivered','cancelled'])[1 + g % 5]::sales.order_status,
       ts, CASE WHEN g % 5 IN (2, 3) THEN ts + interval '2 days' END,
       jsonb_build_object('city', 'City ' || g % 300, 'zip', lpad((g % 99999)::text, 5, '0')),
       tstzrange(ts + interval '3 days', ts + interval '5 days')
FROM (SELECT g, timestamptz '2025-01-01' + (g || ' minutes')::interval * 5 AS ts FROM generate_series(1, 100000) g) s;

INSERT INTO sales.order_items(order_id, line_no, product_id, quantity, unit_price, discount_pct)
SELECT o.id, l, 1 + (o.id * 31 + l * 17) % 2000, 1 + (o.id + l) % 5,
       round((5 + ((o.id * l) % 9000) / 10.0)::numeric, 2), (o.id % 4) * 5
FROM sales.orders o CROSS JOIN generate_series(1, 3) l;

UPDATE sales.orders o SET total = s.t FROM (SELECT order_id, sum(line_total) t FROM sales.order_items GROUP BY 1) s WHERE s.order_id = o.id;

INSERT INTO sales.payments(order_id, paid_at, amount, method)
SELECT id, ordered_at + interval '1 hour', total, (ARRAY['card','cash','transfer'])[1 + id % 3]
FROM sales.orders WHERE status IN ('paid','shipped','delivered');

CREATE VIEW sales.v_order_summary AS
  SELECT o.id, c.full_name, c.country, o.status, o.ordered_at, o.total, count(oi.*) AS lines
  FROM sales.orders o JOIN sales.customers c ON c.id = o.customer_id
  LEFT JOIN sales.order_items oi ON oi.order_id = o.id
  GROUP BY o.id, c.full_name, c.country;
CREATE MATERIALIZED VIEW sales.mv_daily_revenue AS
  SELECT ordered_at::date AS day, count(*) AS orders, sum(total) AS revenue
  FROM sales.orders WHERE status <> 'cancelled' GROUP BY 1;
CREATE UNIQUE INDEX mv_daily_revenue_day ON sales.mv_daily_revenue(day);

GRANT USAGE ON SCHEMA sales, catalog TO shop_ro, shop_rw;
GRANT SELECT ON ALL TABLES IN SCHEMA sales, catalog TO shop_ro;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA sales, catalog TO shop_rw;
ANALYZE;
