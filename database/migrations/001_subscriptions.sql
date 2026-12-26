CREATE TABLE IF NOT EXISTS subscriptions (
    id INTEGER PRIMARY KEY,
    tmdb_id INTEGER NOT NULL,
    season INTEGER NOT NULL,
    title TEXT NOT NULL,
    keyword TEXT NOT NULL,
    directory TEXT NOT NULL,
    start INTEGER NOT NULL,
    filter TEXT NOT NULL,
    template TEXT NOT NULL,
    interval_minutes INTEGER,
    enabled INTEGER NOT NULL,
    UNIQUE (tmdb_id, season)
) STRICT;
