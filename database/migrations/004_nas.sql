CREATE TABLE nas_storages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    kind INTEGER NOT NULL, -- 1 WebDAV, 2 SMB
    address TEXT NOT NULL,
    username TEXT NOT NULL,
    password TEXT NOT NULL,
    directory TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    deleted_at TEXT
) STRICT;

CREATE TABLE nas_links (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    subscription_id INTEGER NOT NULL,
    storage_id INTEGER NOT NULL,
    directory TEXT NOT NULL,
    enabled INTEGER NOT NULL, -- 0 手动, 1 自动
    after_episode INTEGER NOT NULL,
    latest INTEGER,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    deleted_at TEXT
) STRICT;

CREATE TABLE nas_downloads (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    link_id INTEGER NOT NULL,
    title TEXT NOT NULL,
    episode INTEGER NOT NULL,
    fid TEXT NOT NULL,
    temp_name TEXT NOT NULL DEFAULT ('.panflix-' || lower(hex(randomblob(12))) || '.part'),
    name TEXT NOT NULL,
    size INTEGER,
    state INTEGER NOT NULL DEFAULT 0, -- 0 等待, 1 下载中, 2 完成, 3 失败, 4 暂停, 5 关联已解除
    transferred INTEGER NOT NULL DEFAULT 0,
    attempts INTEGER NOT NULL DEFAULT 0,
    retry_at TEXT,
    message TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    deleted_at TEXT
) STRICT;
CREATE INDEX nas_downloads_queue ON nas_downloads(state, id);
CREATE INDEX nas_downloads_link ON nas_downloads(link_id, episode);
PRAGMA user_version=4;
