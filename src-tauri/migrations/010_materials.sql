-- 课程删除时由 batch_id 持有引用。单独移入回收站时保留原课程信息。
CREATE TABLE IF NOT EXISTS materials (
 id TEXT PRIMARY KEY,
 course_id TEXT REFERENCES courses(id) ON DELETE RESTRICT,
 batch_id TEXT REFERENCES trash_subtrees(id) ON DELETE CASCADE,
 previous_course TEXT, previous_name TEXT, expire_at TEXT,
 name TEXT NOT NULL, original TEXT NOT NULL, original_only INTEGER NOT NULL DEFAULT 0, kind TEXT NOT NULL,
 size INTEGER NOT NULL CHECK(size>0), digest TEXT NOT NULL,
 created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
 CHECK ((course_id IS NOT NULL)+(batch_id IS NOT NULL)+(expire_at IS NOT NULL)=1)
);
CREATE INDEX IF NOT EXISTS materials_by_course ON materials(course_id,created_at);
CREATE INDEX IF NOT EXISTS materials_by_digest ON materials(digest);
CREATE TABLE IF NOT EXISTS material_gc(digest TEXT PRIMARY KEY);
CREATE TRIGGER IF NOT EXISTS material_cleanup AFTER DELETE ON materials BEGIN
 INSERT OR IGNORE INTO material_gc VALUES (old.digest);
END;
