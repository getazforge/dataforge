#!/bin/bash
# Post-start seeding for engines without init hooks, plus the SQLite file. Idempotent enough for a fresh stack.
PW='Audit_pass1!'; H=${DFAUDIT_HOME:-$HOME/.cache/dataforge-audit}
docker cp "$(dirname "$0")/seed/mssql_shop.sql" dfaudit-mssql:/tmp/mssql_shop.sql && docker exec dfaudit-mssql /opt/mssql-tools18/bin/sqlcmd -S localhost -U sa -P "$PW" -C -I -b -i /tmp/mssql_shop.sql | tail -2
docker exec dfaudit-redis sh -c 'redis-cli mset user:1:name "Test User 1" counter 42; redis-cli hset product:1 name "Product 1" price 9.99; redis-cli rpush queue:jobs a b c; redis-cli sadd tags x y z; redis-cli zadd leaderboard 10 u1 20 u2; redis-cli set session:abc token EX 86400' >/dev/null
python3 - "$H/project/shop.sqlite" <<'PY'
import sqlite3, os, sys
p = sys.argv[1]
if os.path.exists(p): os.remove(p)
c = sqlite3.connect(p)
c.executescript("""
create table customers(id integer primary key, email text not null unique, full_name text not null, country text default 'US', created_at text default current_timestamp);
create table products(id integer primary key, sku text unique, name text, price real check(price>=0), attributes text, thumbnail blob);
create table orders(id integer primary key, customer_id integer not null references customers(id), status text, ordered_at text, total real);
create index orders_customer_idx on orders(customer_id);
create view v_orders as select o.id, c.full_name, o.status, o.total from orders o join customers c on c.id=o.customer_id;
create trigger orders_touch after update on orders begin select 1; end;
""")
c.executemany("insert into customers(id,email,full_name) values(?,?,?)", [(i, f"user{i}@example.test", f"Test User {i}") for i in range(1, 1001)])
c.executemany("insert into products values(?,?,?,?,?,?)", [(i, f"SKU-{i:05d}", f"Product {i}", 5 + i % 900 / 10, '{"color":"red"}', bytes([i % 256] * 16)) for i in range(1, 501)])
c.executemany("insert into orders values(?,?,?,?,?)", [(i, 1 + i * 7 % 1000, ['pending', 'paid', 'shipped'][i % 3], f"2025-01-{1 + i % 28:02d}", i % 500 / 3) for i in range(1, 5001)])
c.commit(); print('sqlite ok', c.execute('select count(*) from orders').fetchone())
PY
