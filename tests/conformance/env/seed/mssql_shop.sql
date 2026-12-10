-- Synthetic shop schema for SQL Server 2022. Run: sqlcmd -S localhost -U sa -P ... -C -i /seed/mssql_shop.sql
IF DB_ID('shop') IS NOT NULL BEGIN ALTER DATABASE shop SET SINGLE_USER WITH ROLLBACK IMMEDIATE; DROP DATABASE shop; END;
GO
CREATE DATABASE shop;
GO
USE shop;
GO
CREATE SCHEMA sales;
GO
CREATE TABLE sales.customers (
  id BIGINT IDENTITY PRIMARY KEY, email NVARCHAR(190) NOT NULL UNIQUE, full_name NVARCHAR(120) NOT NULL,
  country CHAR(2) NOT NULL DEFAULT 'US', birth_date DATE, loyalty_points INT NOT NULL DEFAULT 0 CHECK (loyalty_points >= 0),
  external_id UNIQUEIDENTIFIER NOT NULL DEFAULT NEWID(), created_at DATETIME2 NOT NULL DEFAULT SYSUTCDATETIME());
CREATE TABLE sales.products (
  id BIGINT IDENTITY PRIMARY KEY, sku CHAR(9) NOT NULL UNIQUE, name NVARCHAR(200) NOT NULL, price MONEY NOT NULL,
  attributes NVARCHAR(MAX) CHECK (ISJSON(attributes) = 1), spec XML, thumbnail VARBINARY(MAX), is_active BIT NOT NULL DEFAULT 1);
CREATE TABLE sales.orders (
  id BIGINT IDENTITY PRIMARY KEY, customer_id BIGINT NOT NULL REFERENCES sales.customers(id),
  status VARCHAR(12) NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','paid','shipped','delivered','cancelled')),
  ordered_at DATETIMEOFFSET NOT NULL, total DECIMAL(14,2) NOT NULL DEFAULT 0);
CREATE INDEX ix_orders_status_date ON sales.orders(status, ordered_at) INCLUDE (total);
CREATE TABLE sales.order_items (
  order_id BIGINT NOT NULL REFERENCES sales.orders(id) ON DELETE CASCADE, line_no SMALLINT NOT NULL,
  product_id BIGINT NOT NULL REFERENCES sales.products(id), quantity INT NOT NULL, unit_price MONEY NOT NULL,
  line_total AS (quantity * unit_price) PERSISTED, PRIMARY KEY (order_id, line_no));
GO
WITH n AS (SELECT TOP (5000) ROW_NUMBER() OVER (ORDER BY (SELECT NULL)) AS n FROM sys.all_objects a CROSS JOIN sys.all_objects b)
INSERT INTO sales.customers(email, full_name, country, birth_date, loyalty_points)
SELECT CONCAT('user', n, '@example.test'), CONCAT('Test User ', n), CHOOSE(1 + n % 5, 'US','DO','ES','MX','DE'), DATEADD(DAY, n * 3, '1960-01-01'), n % 5000 FROM n;
WITH n AS (SELECT TOP (1000) ROW_NUMBER() OVER (ORDER BY (SELECT NULL)) AS n FROM sys.all_objects)
INSERT INTO sales.products(sku, name, price, attributes, spec, thumbnail)
SELECT CONCAT('SKU-', RIGHT(CONCAT('00000', n), 5)), CONCAT('Product ', n), 5 + (n * 37 % 9000) / 10.0,
       CONCAT('{"color":"', CHOOSE(1 + n % 4, 'red','green','blue','black'), '","weight_g":', 100 + n % 900, '}'),
       CAST(CONCAT('<spec><model>M', n, '</model></spec>') AS XML), HASHBYTES('SHA2_256', CAST(n AS VARCHAR(10))) FROM n;
WITH n AS (SELECT TOP (20000) ROW_NUMBER() OVER (ORDER BY (SELECT NULL)) AS n FROM sys.all_objects a CROSS JOIN sys.all_objects b)
INSERT INTO sales.orders(customer_id, status, ordered_at)
SELECT 1 + (n * 7919) % 5000, CHOOSE(1 + n % 5, 'pending','paid','shipped','delivered','cancelled'), DATEADD(HOUR, n, CAST('2025-01-01' AS DATETIMEOFFSET)) FROM n;
INSERT INTO sales.order_items(order_id, line_no, product_id, quantity, unit_price)
SELECT o.id, l.n, 1 + (o.id * 31 + l.n * 17) % 1000, 1 + (o.id + l.n) % 5, 5 + ((o.id * l.n) % 9000) / 10.0
FROM sales.orders o CROSS JOIN (VALUES (1), (2)) l(n);
UPDATE o SET total = s.t FROM sales.orders o JOIN (SELECT order_id, SUM(line_total) t FROM sales.order_items GROUP BY order_id) s ON s.order_id = o.id;
GO
CREATE VIEW sales.v_order_summary AS
 SELECT o.id, c.full_name, o.status, o.ordered_at, o.total FROM sales.orders o JOIN sales.customers c ON c.id = o.customer_id;
GO
CREATE FUNCTION sales.customer_ltv(@customer BIGINT) RETURNS DECIMAL(14,2) AS
BEGIN RETURN (SELECT COALESCE(SUM(total), 0) FROM sales.orders WHERE customer_id = @customer AND status <> 'cancelled') END;
GO
CREATE PROCEDURE sales.cancel_order @order BIGINT AS
BEGIN SET NOCOUNT ON; UPDATE sales.orders SET status = 'cancelled' WHERE id = @order AND status IN ('pending','paid'); END;
GO
CREATE TRIGGER sales.trg_products_touch ON sales.products AFTER UPDATE AS BEGIN SET NOCOUNT ON; END;
GO
CREATE SEQUENCE sales.invoice_no AS BIGINT START WITH 100000;
GO
