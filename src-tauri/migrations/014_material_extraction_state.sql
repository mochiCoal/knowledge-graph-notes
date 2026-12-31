-- 与分段索引一起替换和裁剪。没有报告的旧资料仍可检索，但不能证明完整。
CREATE TABLE IF NOT EXISTS material_extraction_state (
 material_id TEXT PRIMARY KEY REFERENCES materials(id) ON DELETE CASCADE,
 digest TEXT NOT NULL,
 parse_version INTEGER NOT NULL,
 unit_kind TEXT NOT NULL,
 total_units INTEGER NOT NULL,
 visited_units INTEGER NOT NULL,
 empty_ranges TEXT NOT NULL,
 section_count INTEGER NOT NULL,
 text_chars INTEGER NOT NULL,
 index_revision TEXT NOT NULL,
 updated_at TEXT NOT NULL
);
