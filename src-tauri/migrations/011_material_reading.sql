-- 分段文本索引、阅读进度、书签与分屏笔记草稿。均为可随资料删除的派生或附属数据。
CREATE TABLE IF NOT EXISTS material_sections (
 material_id TEXT NOT NULL REFERENCES materials(id) ON DELETE CASCADE,
 seq INTEGER NOT NULL,
 locator TEXT NOT NULL,
 title TEXT NOT NULL DEFAULT '',
 content TEXT NOT NULL,
 parse_version INTEGER NOT NULL DEFAULT 1,
 updated_at TEXT NOT NULL,
 PRIMARY KEY(material_id, seq)
);
CREATE INDEX IF NOT EXISTS material_sections_by_material ON material_sections(material_id, seq);

CREATE TABLE IF NOT EXISTS material_index_state (
 material_id TEXT PRIMARY KEY REFERENCES materials(id) ON DELETE CASCADE,
 parse_version INTEGER NOT NULL,
 section_count INTEGER NOT NULL,
 updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS material_reading_progress (
 material_id TEXT PRIMARY KEY REFERENCES materials(id) ON DELETE CASCADE,
 locator TEXT NOT NULL,
 zoom REAL NOT NULL DEFAULT 1,
 updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS material_bookmarks (
 id TEXT PRIMARY KEY,
 material_id TEXT NOT NULL REFERENCES materials(id) ON DELETE CASCADE,
 title TEXT NOT NULL,
 locator TEXT NOT NULL,
 created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS material_bookmarks_by_material ON material_bookmarks(material_id, created_at);

CREATE TABLE IF NOT EXISTS material_note_drafts (
 material_id TEXT PRIMARY KEY REFERENCES materials(id) ON DELETE CASCADE,
 content TEXT NOT NULL,
 updated_at TEXT NOT NULL
);
