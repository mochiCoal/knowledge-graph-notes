-- 阶段：学习助手笔记 @ 提及（task_4）
-- 说明：仅新增 chat_message_mentions 与索引；不修改既有表；不建到 notes 的外键以保留历史可读性

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS chat_message_mentions (
    id TEXT PRIMARY KEY,
    message_id TEXT NOT NULL REFERENCES chat_messages(id) ON DELETE CASCADE,
    conversation_id TEXT NOT NULL REFERENCES chat_conversations(id) ON DELETE CASCADE,
    note_id TEXT NOT NULL,
    note_title TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('target', 'reference')),
    start_offset INTEGER NOT NULL CHECK (start_offset >= 0),
    end_offset INTEGER NOT NULL CHECK (end_offset > start_offset),
    created_at TEXT NOT NULL,
    UNIQUE (message_id, note_id),
    UNIQUE (message_id, start_offset)
);

CREATE INDEX IF NOT EXISTS idx_chat_message_mentions_message
ON chat_message_mentions(message_id, start_offset ASC, id ASC);

CREATE INDEX IF NOT EXISTS idx_chat_message_mentions_conversation
ON chat_message_mentions(conversation_id, start_offset ASC);
