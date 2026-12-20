-- 间隔重复（FSRS）第一期：就地制卡注册表、独立调度状态、复习日志与设置
--
-- 说明：
-- 1. 所有语句保持幂等，启动与数据库恢复时会重复执行；
-- 2. notes.content 是卡片内容唯一事实源，review_cards 仅保存定位与派生显示缓存；
-- 3. 复习表随数据库快照备份；恢复旧快照后由启动/恢复管线重放本迁移并回填卡片；
-- 4. 删除笔记 / 知识点 / 课程时通过外键级联清理卡片、状态与日志。

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS review_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    desired_retention REAL NOT NULL DEFAULT 0.9
        CHECK (desired_retention >= 0.70 AND desired_retention <= 0.97),
    daily_new_limit INTEGER NOT NULL DEFAULT 20 CHECK (daily_new_limit >= 0),
    daily_review_limit INTEGER NOT NULL DEFAULT 200 CHECK (daily_review_limit >= 0),
    day_cutoff_hour INTEGER NOT NULL DEFAULT 4 CHECK (day_cutoff_hour BETWEEN 0 AND 23),
    again_delay_minutes INTEGER NOT NULL DEFAULT 10
        CHECK (again_delay_minutes BETWEEN 1 AND 180),
    max_interval_days INTEGER NOT NULL DEFAULT 36500 CHECK (max_interval_days >= 1),
    model_version TEXT NOT NULL DEFAULT 'fsrs-7'
        CHECK (model_version IN ('fsrs-7', 'fsrs-6')),
    fsrs_parameters TEXT,
    updated_at TEXT NOT NULL
);

INSERT OR IGNORE INTO review_settings (id, updated_at)
VALUES (1, '2026-01-01T00:00:00Z');

CREATE TABLE IF NOT EXISTS review_cards (
    id TEXT PRIMARY KEY,
    note_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('basic', 'cloze')),
    cloze_index INTEGER NOT NULL DEFAULT 0 CHECK (cloze_index >= 0),
    block_index INTEGER NOT NULL CHECK (block_index >= 0),
    heading_path TEXT NOT NULL DEFAULT '',
    front_md TEXT NOT NULL,
    back_md TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    front_hash TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'orphaned')),
    orphaned_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    CHECK ((kind = 'basic' AND cloze_index = 0)
        OR (kind = 'cloze' AND cloze_index BETWEEN 1 AND 99)),
    CHECK ((status = 'active' AND orphaned_at IS NULL)
        OR (status = 'orphaned' AND orphaned_at IS NOT NULL)),
    CHECK (length(trim(front_md)) > 0),
    CHECK (length(trim(back_md)) > 0)
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_review_cards_active_slot
ON review_cards(note_id, kind, cloze_index, block_index)
WHERE status = 'active';

CREATE INDEX IF NOT EXISTS idx_review_cards_note_status
ON review_cards(note_id, status);

CREATE INDEX IF NOT EXISTS idx_review_cards_front_hash
ON review_cards(note_id, front_hash);

CREATE TABLE IF NOT EXISTS review_states (
    card_id TEXT PRIMARY KEY REFERENCES review_cards(id) ON DELETE CASCADE,
    phase TEXT NOT NULL DEFAULT 'new'
        CHECK (phase IN ('new', 'learning', 'relearning', 'review')),
    due_at TEXT,
    last_reviewed_at TEXT,
    stability REAL,
    stability_fast REAL,
    difficulty REAL,
    interval_days REAL NOT NULL DEFAULT 0 CHECK (interval_days >= 0),
    reps INTEGER NOT NULL DEFAULT 0 CHECK (reps >= 0),
    lapses INTEGER NOT NULL DEFAULT 0 CHECK (lapses >= 0),
    model_version TEXT NOT NULL DEFAULT 'fsrs-7'
        CHECK (model_version IN ('fsrs-7', 'fsrs-6')),
    updated_at TEXT NOT NULL,
    CHECK (
        (phase = 'new'
            AND due_at IS NULL
            AND last_reviewed_at IS NULL
            AND stability IS NULL
            AND stability_fast IS NULL
            AND difficulty IS NULL
            AND reps = 0
            AND lapses = 0)
        OR
        (phase <> 'new'
            AND due_at IS NOT NULL
            AND last_reviewed_at IS NOT NULL
            AND stability IS NOT NULL
            AND stability_fast IS NOT NULL
            AND difficulty IS NOT NULL)
    ),
    CHECK (stability IS NULL OR stability > 0),
    CHECK (stability_fast IS NULL OR stability_fast > 0),
    CHECK (difficulty IS NULL OR (difficulty >= 1 AND difficulty <= 10))
);

CREATE INDEX IF NOT EXISTS idx_review_states_phase_due
ON review_states(phase, due_at);

CREATE TABLE IF NOT EXISTS review_logs (
    id TEXT PRIMARY KEY,
    card_id TEXT NOT NULL REFERENCES review_cards(id) ON DELETE CASCADE,
    request_id TEXT NOT NULL UNIQUE,
    session_id TEXT,
    rating INTEGER NOT NULL CHECK (rating BETWEEN 1 AND 4),
    phase_before TEXT NOT NULL
        CHECK (phase_before IN ('new', 'learning', 'relearning', 'review')),
    phase_after TEXT NOT NULL
        CHECK (phase_after IN ('learning', 'relearning', 'review')),
    reviewed_at TEXT NOT NULL,
    day_key TEXT NOT NULL,
    elapsed_days REAL NOT NULL DEFAULT 0 CHECK (elapsed_days >= 0),
    scheduled_days REAL NOT NULL DEFAULT 0 CHECK (scheduled_days >= 0),
    duration_ms INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    state_before TEXT,
    state_after TEXT NOT NULL,
    model_version TEXT NOT NULL CHECK (model_version IN ('fsrs-7', 'fsrs-6')),
    parameters_hash TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_review_logs_card_time
ON review_logs(card_id, reviewed_at);

CREATE INDEX IF NOT EXISTS idx_review_logs_day_phase
ON review_logs(day_key, phase_before);

CREATE INDEX IF NOT EXISTS idx_review_logs_reviewed_at
ON review_logs(reviewed_at);
