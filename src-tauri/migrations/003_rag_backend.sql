-- 阶段一：RAG 后端设置、推理配置、单活索引与构建队列
--
-- 说明：
-- 1. 所有语句保持幂等，启动与备份恢复时会重复执行；
-- 2. 索引块按 profile_id + generation 隔离，旧代次在切换前继续可查询；
-- 3. 块的业务外键使用 ON DELETE CASCADE，笔记 / 知识点 / 课程删除后自动清理，
--    对应 source_kind 与 id 列的非空关系由 CHECK 约束保证。

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS inference_providers (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('ollama', 'openai_compatible', 'local_onnx')),
    label TEXT NOT NULL,
    base_url TEXT NOT NULL DEFAULT '',
    model TEXT NOT NULL,
    api_key_ref TEXT,
    capabilities TEXT NOT NULL DEFAULT '{}',
    timeout_ms INTEGER NOT NULL DEFAULT 60000,
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    is_builtin INTEGER NOT NULL DEFAULT 0 CHECK (is_builtin IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

INSERT OR IGNORE INTO inference_providers
    (id, kind, label, base_url, model, api_key_ref, capabilities, timeout_ms, enabled, is_builtin, created_at, updated_at)
VALUES
    ('builtin-local-onnx', 'local_onnx', '本地 ONNX 嵌入', '', 'bge-small-zh-v1.5', NULL, '{"embedding_dim":512}', 60000, 1, 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

CREATE TABLE IF NOT EXISTS embedding_profiles (
    id TEXT PRIMARY KEY,
    provider_id TEXT NOT NULL
        REFERENCES inference_providers(id)
        ON DELETE RESTRICT,
    label TEXT NOT NULL,
    model TEXT NOT NULL,
    dim INTEGER NOT NULL CHECK (dim > 0),
    normalize INTEGER NOT NULL DEFAULT 1 CHECK (normalize IN (0, 1)),
    chunk_size INTEGER NOT NULL DEFAULT 400 CHECK (chunk_size > 0),
    chunk_overlap INTEGER NOT NULL DEFAULT 50
        CHECK (chunk_overlap >= 0 AND chunk_overlap < chunk_size),
    scope TEXT NOT NULL DEFAULT 'all',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS rag_index_status (
    profile_id TEXT PRIMARY KEY
        REFERENCES embedding_profiles(id)
        ON DELETE CASCADE,
    status TEXT NOT NULL CHECK (status IN ('absent', 'building', 'ready', 'stale', 'incompatible', 'error', 'partial')),
    active_generation INTEGER NOT NULL DEFAULT 0 CHECK (active_generation >= 0),
    building_generation INTEGER CHECK (building_generation IS NULL OR building_generation > 0),
    chunk_count INTEGER NOT NULL DEFAULT 0 CHECK (chunk_count >= 0),
    last_indexed_at TEXT,
    last_error TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS rag_chunks (
    id TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL
        REFERENCES embedding_profiles(id)
        ON DELETE CASCADE,
    generation INTEGER NOT NULL CHECK (generation > 0),
    source_kind TEXT NOT NULL CHECK (source_kind IN ('note', 'point', 'course')),
    source_id TEXT NOT NULL,
    note_id TEXT
        REFERENCES notes(id)
        ON DELETE CASCADE,
    knowledge_point_id TEXT
        REFERENCES knowledge_points(id)
        ON DELETE CASCADE,
    course_id TEXT
        REFERENCES courses(id)
        ON DELETE CASCADE,
    chunk_index INTEGER NOT NULL CHECK (chunk_index >= 0),
    heading TEXT NOT NULL DEFAULT '',
    content TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    embedding BLOB NOT NULL,
    token_count INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL,

    CHECK (
        (source_kind = 'note' AND note_id IS NOT NULL AND knowledge_point_id IS NOT NULL AND course_id IS NOT NULL)
        OR (source_kind = 'point' AND note_id IS NULL AND knowledge_point_id IS NOT NULL AND course_id IS NOT NULL)
        OR (source_kind = 'course' AND note_id IS NULL AND knowledge_point_id IS NULL AND course_id IS NOT NULL)
    ),

    UNIQUE (profile_id, generation, source_kind, source_id, chunk_index)
);

CREATE INDEX IF NOT EXISTS idx_rag_chunks_profile_generation
ON rag_chunks(profile_id, generation);

CREATE INDEX IF NOT EXISTS idx_rag_chunks_note
ON rag_chunks(note_id);

CREATE INDEX IF NOT EXISTS idx_rag_chunks_knowledge_point
ON rag_chunks(knowledge_point_id);

CREATE INDEX IF NOT EXISTS idx_rag_chunks_course
ON rag_chunks(course_id);

CREATE TABLE IF NOT EXISTS rag_index_builds (
    id TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL
        REFERENCES embedding_profiles(id)
        ON DELETE CASCADE,
    generation INTEGER NOT NULL CHECK (generation > 0),
    mode TEXT NOT NULL CHECK (mode IN ('full', 'incremental', 'resume')),
    status TEXT NOT NULL CHECK (status IN ('running', 'succeeded', 'failed', 'cancelled', 'interrupted')),
    processed_chunks INTEGER NOT NULL DEFAULT 0,
    total_chunks INTEGER NOT NULL DEFAULT 0,
    embedded_chunks INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    started_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    finished_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_rag_index_builds_profile
ON rag_index_builds(profile_id);

CREATE INDEX IF NOT EXISTS idx_rag_index_builds_status
ON rag_index_builds(status);

CREATE TABLE IF NOT EXISTS rag_dirty_sources (
    profile_id TEXT NOT NULL
        REFERENCES embedding_profiles(id)
        ON DELETE CASCADE,
    source_kind TEXT NOT NULL CHECK (source_kind IN ('note', 'point', 'course')),
    source_id TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (profile_id, source_kind, source_id)
);

CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
