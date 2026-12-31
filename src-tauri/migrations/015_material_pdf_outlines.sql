-- 用户确认的目录是阅读数据，随资料删除，独立于可重建索引。
CREATE TABLE IF NOT EXISTS material_pdf_outlines (
    material_id TEXT PRIMARY KEY REFERENCES materials(id) ON DELETE CASCADE,
    digest TEXT NOT NULL,
    total INTEGER NOT NULL CHECK(total > 0),
    format_version INTEGER NOT NULL,
    revision INTEGER NOT NULL CHECK(revision > 0),
    current_json TEXT NOT NULL,
    previous_json TEXT,
    operation TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
