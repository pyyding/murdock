-- What is still to be paid.
CREATE TABLE invoices (
    id BIGINT PRIMARY KEY,
    net NUMERIC(12, 2) NOT NULL DEFAULT 0,
    paid_at TIMESTAMP
);

SELECT c.name, SUM(i.net) AS total
FROM invoices i
JOIN customers c ON c.id = i.customer_id
WHERE i.paid_at IS NULL AND i.net > 100
GROUP BY c.name
ORDER BY total DESC;
