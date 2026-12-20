-- 阶段：学习助手（RAG 问答 + Agent 底座 + 笔记整理）
-- 说明：不修改 001–005；对话数据随业务库进入本地备份与加密云备份

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS chat_conversations (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    -- 最近一次使用的提供方（统计/展示用，可空）
    provider_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS chat_messages (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('user', 'assistant')),
    -- qa：RAG 问答；agent：笔记整理（P2）
    mode TEXT NOT NULL DEFAULT 'qa' CHECK (mode IN ('qa', 'agent')),
    content TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'complete'
        CHECK (status IN ('streaming', 'complete', 'cancelled', 'error', 'interrupted')),
    provider_id TEXT,
    model TEXT,
    -- ok / empty / unavailable / skipped
    retrieval_status TEXT
        CHECK (retrieval_status IS NULL OR retrieval_status IN ('ok', 'empty', 'unavailable', 'skipped')),
    -- ChatSource[] JSON（仅展示所需字段，不含块全文）
    sources_json TEXT,
    error_code TEXT,
    error_message TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,

    FOREIGN KEY (conversation_id)
        REFERENCES chat_conversations(id)
        ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_chat_messages_conversation
ON chat_messages(conversation_id, created_at);

CREATE TABLE IF NOT EXISTS chat_actions (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    action_type TEXT NOT NULL CHECK (action_type IN (
        'create_knowledge_point', 'update_note', 'create_relation', 'attach_tag'
    )),
    -- 卡片标题（人可读摘要，如「新建知识点：二叉树遍历」）
    title TEXT NOT NULL,
    -- 规范化入参 JSON（双重校验与去重依据）
    input_json TEXT NOT NULL,
    -- 预览数据 JSON（update_note 含 before / after 标题与内容；其余含目标实体显示名）
    preview_json TEXT,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'applied', 'rejected', 'failed', 'undone')),
    -- 应用结果 JSON（如新建实体 id）
    result_json TEXT,
    -- 撤销所需快照 JSON
    undo_json TEXT,
    error_message TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    decided_at TEXT,

    FOREIGN KEY (conversation_id)
        REFERENCES chat_conversations(id)
        ON DELETE CASCADE,
    FOREIGN KEY (message_id)
        REFERENCES chat_messages(id)
        ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_chat_actions_message
ON chat_actions(message_id);

CREATE INDEX IF NOT EXISTS idx_chat_actions_conversation
ON chat_actions(conversation_id);
