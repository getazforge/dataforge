-- Synthetic shop schema for MySQL 8 / MariaDB 11.
CREATE TABLE categories (
  id INT AUTO_INCREMENT PRIMARY KEY, parent_id INT NULL, name VARCHAR(100) NOT NULL UNIQUE,
  CONSTRAINT fk_cat_parent FOREIGN KEY (parent_id) REFERENCES categories(id)
) COMMENT='Category tree';
CREATE TABLE products (
  id BIGINT AUTO_INCREMENT PRIMARY KEY, sku CHAR(9) NOT NULL UNIQUE, category_id INT NOT NULL,
  name VARCHAR(200) NOT NULL, price DECIMAL(12,2) NOT NULL, attributes JSON,
  size ENUM('S','M','L','XL') DEFAULT 'M', flags SET('new','sale','eco') DEFAULT '',
  thumbnail BLOB, description TEXT, is_active TINYINT(1) NOT NULL DEFAULT 1,
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TIMESTAMP NULL ON UPDATE CURRENT_TIMESTAMP,
  CONSTRAINT fk_prod_cat FOREIGN KEY (category_id) REFERENCES categories(id),
  CONSTRAINT chk_price CHECK (price >= 0),
  INDEX idx_prod_cat (category_id), FULLTEXT INDEX ft_prod_name (name, description)
);
CREATE TABLE customers (
  id BIGINT AUTO_INCREMENT PRIMARY KEY, email VARCHAR(190) NOT NULL UNIQUE, full_name VARCHAR(120) NOT NULL,
  country CHAR(2) NOT NULL DEFAULT 'US', birth_date DATE, loyalty_points INT UNSIGNED NOT NULL DEFAULT 0,
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE orders (
  id BIGINT AUTO_INCREMENT PRIMARY KEY, customer_id BIGINT NOT NULL,
  status ENUM('pending','paid','shipped','delivered','cancelled') NOT NULL DEFAULT 'pending',
  ordered_at DATETIME NOT NULL, total DECIMAL(14,2) NOT NULL DEFAULT 0,
  CONSTRAINT fk_ord_cust FOREIGN KEY (customer_id) REFERENCES customers(id),
  INDEX idx_ord_status_date (status, ordered_at)
);
CREATE TABLE order_items (
  order_id BIGINT NOT NULL, line_no SMALLINT NOT NULL, product_id BIGINT NOT NULL,
  quantity INT NOT NULL, unit_price DECIMAL(12,2) NOT NULL,
  line_total DECIMAL(14,2) AS (quantity * unit_price) STORED,
  PRIMARY KEY (order_id, line_no),
  CONSTRAINT fk_oi_order FOREIGN KEY (order_id) REFERENCES orders(id) ON DELETE CASCADE,
  CONSTRAINT fk_oi_prod FOREIGN KEY (product_id) REFERENCES products(id)
);
CREATE TABLE audit_changes (id BIGINT AUTO_INCREMENT PRIMARY KEY, table_name VARCHAR(64), op CHAR(1), row_pk VARCHAR(64), changed_at DATETIME DEFAULT CURRENT_TIMESTAMP);

CREATE TABLE seq (n INT PRIMARY KEY);
INSERT INTO seq SELECT a.d + b.d * 10 + c.d * 100 + e.d * 1000 + 1 FROM
 (SELECT 0 d UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9) a,
 (SELECT 0 d UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9) b,
 (SELECT 0 d UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9) c,
 (SELECT 0 d UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9) e;
INSERT INTO categories(name) VALUES ('Electronics'),('Books'),('Home'),('Toys'),('Garden');
INSERT INTO products(sku, category_id, name, price, attributes, size, flags, thumbnail, description)
 SELECT CONCAT('SKU-', LPAD(n, 5, '0')), 1 + n % 5, CONCAT('Product ', n), 5 + (n * 37 % 9000) / 10,
        JSON_OBJECT('color', ELT(1 + n % 4, 'red','green','blue','black'), 'weight_g', 100 + n % 900),
        ELT(1 + n % 4, 'S','M','L','XL'), IF(n % 3 = 0, 'new,sale', 'eco'), UNHEX(MD5(n)), CONCAT('Synthetic description ', n)
 FROM seq WHERE n <= 1000;
INSERT INTO customers(email, full_name, country, birth_date, loyalty_points)
 SELECT CONCAT('user', n, '@example.test'), CONCAT('Test User ', n), ELT(1 + n % 5, 'US','DO','ES','MX','DE'),
        DATE_ADD('1960-01-01', INTERVAL n * 3 DAY), n % 5000 FROM seq WHERE n <= 5000;
INSERT INTO orders(customer_id, status, ordered_at, total)
 SELECT 1 + (n * 7919) % 5000, ELT(1 + n % 5, 'pending','paid','shipped','delivered','cancelled'),
        DATE_ADD('2025-01-01', INTERVAL n HOUR), 0 FROM seq;
INSERT INTO order_items(order_id, line_no, product_id, quantity, unit_price)
 SELECT o.id, l.n, 1 + (o.id * 31 + l.n * 17) % 1000, 1 + (o.id + l.n) % 5, 5 + ((o.id * l.n) % 9000) / 10
 FROM orders o JOIN seq l ON l.n <= 2;
UPDATE orders o JOIN (SELECT order_id, SUM(line_total) t FROM order_items GROUP BY order_id) s ON s.order_id = o.id SET o.total = s.t;

CREATE VIEW v_order_summary AS
 SELECT o.id, c.full_name, o.status, o.ordered_at, o.total FROM orders o JOIN customers c ON c.id = o.customer_id;
DELIMITER //
CREATE FUNCTION customer_ltv(p_customer BIGINT) RETURNS DECIMAL(14,2) READS SQL DATA
BEGIN
  RETURN (SELECT COALESCE(SUM(total), 0) FROM orders WHERE customer_id = p_customer AND status <> 'cancelled');
END//
CREATE PROCEDURE cancel_order(IN p_order BIGINT)
BEGIN
  UPDATE orders SET status = 'cancelled' WHERE id = p_order AND status IN ('pending','paid');
END//
CREATE TRIGGER customers_audit AFTER UPDATE ON customers FOR EACH ROW
BEGIN
  INSERT INTO audit_changes(table_name, op, row_pk) VALUES ('customers', 'U', NEW.id);
END//
DELIMITER ;
