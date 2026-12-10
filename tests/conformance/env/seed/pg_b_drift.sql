-- Deliberate drift vs pg-a so schema comparison has something to show.
ALTER TABLE sales.customers ADD COLUMN marketing_opt_in boolean NOT NULL DEFAULT false;
ALTER TABLE sales.customers ALTER COLUMN phone TYPE varchar(48);
ALTER TABLE sales.customers DROP COLUMN notes;
DROP INDEX sales.orders_status_date_idx;
CREATE INDEX orders_ordered_at_idx ON sales.orders(ordered_at);
ALTER TABLE catalog.products DROP CONSTRAINT products_price_check;
CREATE TABLE sales.coupons (code text PRIMARY KEY, percent_off int NOT NULL CHECK (percent_off BETWEEN 1 AND 90), expires_on date);
DROP FUNCTION sales.top_products(int);
CREATE OR REPLACE FUNCTION sales.customer_lifetime_value(p_customer bigint) RETURNS numeric
LANGUAGE sql STABLE AS $$ SELECT COALESCE(sum(total), 0) FROM sales.orders WHERE customer_id = p_customer $$;
DROP MATERIALIZED VIEW sales.mv_daily_revenue;
