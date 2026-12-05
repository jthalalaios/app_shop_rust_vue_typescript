-- The currencies the shop offers: the world's ten most traded (BIS Triennial Central Bank
-- Survey), with EUR as the base every price is stored in. Listed in that order of importance.
--
-- Rates stay NULL for currencies added here until the next refresh. A currency without a real
-- rate is never offered, so nothing is sold at a made-up rate.

ALTER TABLE currencies ADD COLUMN sort_order SMALLINT NOT NULL DEFAULT 100 CHECK (sort_order >= 0);

INSERT INTO currencies (code, name, symbol, minor_unit, sort_order) VALUES
    ('USD', 'US Dollar',         '$',   2, 1),
    ('JPY', 'Japanese Yen',      '¥',   0, 2),
    ('GBP', 'Pound Sterling',    '£',   2, 3),
    ('CNY', 'Chinese Yuan',      'CN¥', 2, 4),
    ('AUD', 'Australian Dollar', 'A$',  2, 5),
    ('CAD', 'Canadian Dollar',   'CA$', 2, 6),
    ('CHF', 'Swiss Franc',       'CHF', 2, 7),
    ('HKD', 'Hong Kong Dollar',  'HK$', 2, 8),
    ('SGD', 'Singapore Dollar',  'S$',  2, 9)
ON CONFLICT (code) DO UPDATE
    SET name = EXCLUDED.name, symbol = EXCLUDED.symbol, minor_unit = EXCLUDED.minor_unit,
        sort_order = EXCLUDED.sort_order, updated_at = now();

UPDATE currencies SET sort_order = 0, updated_at = now() WHERE is_base;

-- Everything else leaves the offer. Customers who preferred one go back to the base currency.
UPDATE users SET currency = (SELECT code FROM currencies WHERE is_base), updated_at = now()
 WHERE currency NOT IN ('EUR', 'USD', 'JPY', 'GBP', 'CNY', 'AUD', 'CAD', 'CHF', 'HKD', 'SGD')
   AND currency <> (SELECT code FROM currencies WHERE is_base);

-- A currency some order was placed in is kept, switched off, so that order still renders and
-- audits; one never used is removed together with its rate history
DELETE FROM currencies c
 WHERE NOT c.is_base
   AND c.code NOT IN ('EUR', 'USD', 'JPY', 'GBP', 'CNY', 'AUD', 'CAD', 'CHF', 'HKD', 'SGD')
   AND NOT EXISTS (SELECT 1 FROM orders o WHERE o.currency = c.code);

UPDATE currencies SET is_active = FALSE, updated_at = now()
 WHERE NOT is_base
   AND code NOT IN ('EUR', 'USD', 'JPY', 'GBP', 'CNY', 'AUD', 'CAD', 'CHF', 'HKD', 'SGD');
