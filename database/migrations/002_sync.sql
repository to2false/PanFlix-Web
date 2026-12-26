ALTER TABLE subscriptions ADD COLUMN poster TEXT;
ALTER TABLE subscriptions ADD COLUMN use_defaults INTEGER NOT NULL DEFAULT 0;
ALTER TABLE subscriptions ADD COLUMN last_check TEXT;
ALTER TABLE subscriptions ADD COLUMN progress TEXT;
-- Preview-era subscriptions were never authorized for remote transfers.
UPDATE subscriptions SET enabled=0;
CREATE TABLE settings (id INTEGER PRIMARY KEY CHECK (id=1), body TEXT NOT NULL) STRICT;
CREATE TABLE tasks (
    id INTEGER PRIMARY KEY,
    subscription_id INTEGER REFERENCES subscriptions(id) ON DELETE SET NULL,
    body TEXT NOT NULL
) STRICT;
PRAGMA user_version=2;
