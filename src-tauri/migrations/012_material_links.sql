-- 资料知识点关联、资料标签与选文摘录
-- 资料关联可带可选起止定位，同一资料与知识点只保留一条关联。

CREATE TABLE IF NOT EXISTS material_knowledge_points (
    material_id TEXT NOT NULL REFERENCES materials(id) ON DELETE CASCADE,
    knowledge_point_id TEXT NOT NULL REFERENCES knowledge_points(id) ON DELETE CASCADE,
    locator TEXT,
    end_locator TEXT,
    created_at TEXT NOT NULL,
    PRIMARY KEY (material_id, knowledge_point_id),
    CHECK ((locator IS NULL AND end_locator IS NULL) OR (locator IS NOT NULL AND end_locator IS NOT NULL))
);

CREATE INDEX IF NOT EXISTS material_knowledge_points_by_point
    ON material_knowledge_points (knowledge_point_id);

CREATE TABLE IF NOT EXISTS material_tags (
    material_id TEXT NOT NULL REFERENCES materials(id) ON DELETE CASCADE,
    tag_id TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    PRIMARY KEY (material_id, tag_id)
);

CREATE INDEX IF NOT EXISTS material_tags_by_tag
    ON material_tags (tag_id);

CREATE TABLE IF NOT EXISTS material_excerpts (
    id TEXT PRIMARY KEY,
    material_id TEXT NOT NULL REFERENCES materials(id) ON DELETE CASCADE,
    knowledge_point_id TEXT REFERENCES knowledge_points(id) ON DELETE SET NULL,
    locator TEXT NOT NULL,
    end_locator TEXT,
    chapter TEXT NOT NULL DEFAULT '',
    quote TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS material_excerpts_by_material
    ON material_excerpts (material_id, created_at DESC);
CREATE INDEX IF NOT EXISTS material_excerpts_by_point
    ON material_excerpts (knowledge_point_id);
