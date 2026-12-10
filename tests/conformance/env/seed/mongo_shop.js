// Synthetic shop documents for MongoDB.
db = db.getSiblingDB('shop');
const customers = [], products = [], orders = [];
for (let i = 1; i <= 2000; i++) customers.push({_id: i, email: `user${i}@example.test`, name: `Test User ${i}`, country: ['US','DO','ES','MX','DE'][i % 5], tags: ['t' + i % 7], address: {city: 'City ' + i % 300, zip: String(i % 99999).padStart(5, '0')}, createdAt: new Date(Date.UTC(2025, 0, 1) + i * 3600e3)});
for (let i = 1; i <= 500; i++) products.push({_id: i, sku: 'SKU-' + String(i).padStart(5, '0'), name: 'Product ' + i, price: NumberDecimal((5 + (i * 37 % 9000) / 10).toFixed(2)), attributes: {color: ['red','green','blue','black'][i % 4], weight_g: 100 + i % 900}, active: i % 13 !== 0});
for (let i = 1; i <= 10000; i++) orders.push({customerId: 1 + (i * 7919) % 2000, status: ['pending','paid','shipped','delivered','cancelled'][i % 5], orderedAt: new Date(Date.UTC(2025, 0, 1) + i * 600e3), items: [{productId: 1 + i % 500, qty: 1 + i % 5}, {productId: 1 + (i * 3) % 500, qty: 1}], total: NumberDecimal(((i * 13) % 50000 / 100).toFixed(2))});
db.customers.insertMany(customers); db.products.insertMany(products); db.orders.insertMany(orders);
db.customers.createIndex({email: 1}, {unique: true});
db.orders.createIndex({customerId: 1, orderedAt: -1});
db.createView('paid_orders', 'orders', [{$match: {status: 'paid'}}]);
