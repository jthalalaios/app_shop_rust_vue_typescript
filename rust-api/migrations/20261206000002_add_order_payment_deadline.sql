-- When online payment is on, an order holds its stock only until its payment deadline; after it,
-- an unpaid order is cancelled and the stock goes back on sale. The deadline is stamped when the
-- order is placed (never derived from `created_at`), so:
--   * the customer is shown a fixed promise, unaffected by later configuration changes;
--   * orders placed while payment was collected on delivery (NULL) are never auto-cancelled.
ALTER TABLE orders ADD COLUMN payment_due_at TIMESTAMPTZ;

ALTER TABLE orders
    ADD CONSTRAINT orders_payment_due_after_created CHECK (payment_due_at IS NULL OR payment_due_at > created_at);

-- The expiry sweep reads only pending orders with a deadline: keep that index tiny
CREATE INDEX orders_payment_due_idx ON orders (payment_due_at) WHERE status = 'pending' AND payment_due_at IS NOT NULL;
