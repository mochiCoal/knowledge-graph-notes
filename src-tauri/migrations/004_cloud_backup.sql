-- 云端备份第一期：单设备快照备份（配置、调度状态、运行历史、快照缓存）
--
-- 说明：
-- 1. 所有语句保持幂等，启动与数据库恢复时会重复执行；
-- 2. cloud_backup_configs 会随快照备份（快照内 enabled 强制为 0）；
--    cloud_backup_status / cloud_backup_runs / cloud_backup_snapshots 为设备本地状态，永不进入快照；
-- 3. provider = 's3' 与 encryption_mode = 'aes_gcm' 为后续版本保留的占位值；
-- 4. 删除配置时依赖外键级联清理状态、运行历史与快照缓存，系统凭据由命令层同步删除。

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS cloud_backup_configs (
    id TEXT PRIMARY KEY,
    provider TEXT NOT NULL CHECK (provider IN ('webdav', 'folder', 's3')),
    label TEXT NOT NULL,
    endpoint TEXT NOT NULL,
    remote_path TEXT NOT NULL DEFAULT 'knowledge-graph-notes',
    username TEXT,
    password_ref TEXT,
    passphrase_ref TEXT,
    encryption_mode TEXT NOT NULL DEFAULT 'age_passphrase'
        CHECK (encryption_mode IN ('age_passphrase', 'aes_gcm')),
    enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    interval_minutes INTEGER NOT NULL DEFAULT 60 CHECK (interval_minutes >= 5),
    retention_count INTEGER NOT NULL DEFAULT 10 CHECK (retention_count >= 1),
    retention_days INTEGER NOT NULL DEFAULT 7 CHECK (retention_days >= 0),
    include_rag_index INTEGER NOT NULL DEFAULT 0 CHECK (include_rag_index IN (0, 1)),
    timeout_ms INTEGER NOT NULL DEFAULT 60000 CHECK (timeout_ms >= 1000),
    allow_insecure_http INTEGER NOT NULL DEFAULT 0
        CHECK (allow_insecure_http IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cloud_backup_status (
    config_id TEXT PRIMARY KEY
        REFERENCES cloud_backup_configs(id)
        ON DELETE CASCADE,
    last_attempt_at TEXT,
    last_success_at TEXT,
    last_fingerprint TEXT,
    last_error TEXT,
    next_run_at TEXT,
    retry_count INTEGER NOT NULL DEFAULT 0 CHECK (retry_count >= 0),
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cloud_backup_runs (
    id TEXT PRIMARY KEY,
    config_id TEXT NOT NULL
        REFERENCES cloud_backup_configs(id)
        ON DELETE CASCADE,
    trigger TEXT NOT NULL CHECK (trigger IN ('manual', 'startup', 'schedule', 'retry')),
    status TEXT NOT NULL CHECK (status IN ('running', 'succeeded', 'failed', 'skipped', 'cancelled')),
    snapshot_id TEXT,
    remote_key TEXT,
    size_bytes INTEGER,
    duration_ms INTEGER,
    error TEXT,
    started_at TEXT NOT NULL,
    finished_at TEXT
);

CREATE TABLE IF NOT EXISTS cloud_backup_snapshots (
    config_id TEXT NOT NULL
        REFERENCES cloud_backup_configs(id)
        ON DELETE CASCADE,
    snapshot_id TEXT NOT NULL,
    remote_key TEXT NOT NULL,
    meta_key TEXT,
    file_hash TEXT NOT NULL,
    content_fingerprint TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    app_version TEXT,
    schema_version INTEGER,
    device_id TEXT,
    created_at TEXT NOT NULL,
    uploaded_at TEXT NOT NULL,
    PRIMARY KEY (config_id, snapshot_id)
);

CREATE INDEX IF NOT EXISTS idx_cloud_backup_runs_config
ON cloud_backup_runs(config_id, started_at);

CREATE INDEX IF NOT EXISTS idx_cloud_backup_snapshots_config
ON cloud_backup_snapshots(config_id, created_at);
