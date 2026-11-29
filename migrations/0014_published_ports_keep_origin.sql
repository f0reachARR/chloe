-- Whether the proxy passes the page's own `Origin` unchanged instead of rewriting it to
-- `<scheme>://localhost:<port>` (`chloe-ask port publish --keep-origin`). 0 or 1.
ALTER TABLE published_ports ADD COLUMN keep_origin INTEGER NOT NULL DEFAULT 0;
