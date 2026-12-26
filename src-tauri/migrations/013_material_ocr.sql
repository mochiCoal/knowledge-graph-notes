-- OCR 是独立的本地派生文本，重建普通索引时保留，清除索引时一并删除。
CREATE TABLE IF NOT EXISTS material_ocr_pages (
    material_id TEXT NOT NULL REFERENCES materials(id) ON DELETE CASCADE,
    page INTEGER NOT NULL CHECK(page BETWEEN 1 AND 2000000),
    content TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY(material_id, page)
);

CREATE VIEW IF NOT EXISTS material_search_sections AS
    SELECT material_id, seq, locator, title, content, 0 AS ocr FROM material_sections
    UNION ALL
    SELECT material_id, page - 1, 'page:' || page, 'OCR 识别文本', content, 1
    FROM material_ocr_pages;
