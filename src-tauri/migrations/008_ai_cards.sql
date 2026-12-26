-- AI 选文制卡提案
--
-- 说明：所有语句幂等，启动与数据库恢复时可重复重放；不修改既有表结构。

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS ai_card_proposals (
    id TEXT PRIMARY KEY,
    note_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    knowledge_point_id TEXT NOT NULL,
    selection_start INTEGER NOT NULL CHECK (selection_start >= 0),
    selection_end INTEGER NOT NULL CHECK (selection_end > selection_start),
    selected_text TEXT NOT NULL,
    card_kind TEXT NOT NULL CHECK (card_kind IN ('basic', 'cloze')),
    requested_count INTEGER NOT NULL CHECK (requested_count BETWEEN 1 AND 5),
    provider_id TEXT,
    model TEXT,
    base_content_hash TEXT NOT NULL,
    base_updated_at TEXT NOT NULL,
    candidates_json TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'applied', 'rejected', 'undone', 'expired')),
    applied_content_hash TEXT,
    applied_candidates_json TEXT,
    result_json TEXT,
    undo_json TEXT,
    error_message TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    decided_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_ai_card_proposals_note_status
ON ai_card_proposals(note_id, status, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_ai_card_proposals_status_created
ON ai_card_proposals(status, created_at);
