-- 单篇笔记历史版本、笔记回收站标记与子树回收站快照
--
-- 说明：所有语句幂等，启动与数据库恢复时可重复重放；不修改既有表结构。

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS note_versions (
    id TEXT PRIMARY KEY,
    note_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    content TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    source TEXT NOT NULL CHECK (source IN (
        'auto', 'manual', 'import_overwrite', 'ai_update', 'ai_cards', 'pre_restore'
    )),
    label TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_note_versions_note_created
ON note_versions(note_id, created_at DESC);

CREATE TABLE IF NOT EXISTS note_trash (
    note_id TEXT PRIMARY KEY REFERENCES notes(id) ON DELETE CASCADE,
    deleted_at TEXT NOT NULL,
    expire_at TEXT NOT NULL,
    CHECK (expire_at >= deleted_at)
);

CREATE INDEX IF NOT EXISTS idx_note_trash_expire_at
ON note_trash(expire_at);

CREATE TABLE IF NOT EXISTS trash_subtrees (
    id TEXT PRIMARY KEY,
    entity_type TEXT NOT NULL CHECK (entity_type IN ('course', 'knowledge_point')),
    root_id TEXT NOT NULL,
    course_id TEXT,
    parent_id TEXT,
    root_title TEXT NOT NULL,
    deleted_at TEXT NOT NULL,
    expire_at TEXT NOT NULL,
    format_version INTEGER NOT NULL DEFAULT 1,
    snapshot_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    CHECK (expire_at >= deleted_at)
);

CREATE INDEX IF NOT EXISTS idx_trash_subtrees_expire_at
ON trash_subtrees(expire_at);

CREATE INDEX IF NOT EXISTS idx_trash_subtrees_deleted_at
ON trash_subtrees(deleted_at DESC);

INSERT OR IGNORE INTO app_settings (key, value, updated_at)
VALUES ('trash.retention_days', '30', '2026-01-01T00:00:00Z');
