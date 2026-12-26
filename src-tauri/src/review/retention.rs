//! 回收站与孤儿卡片各自保存保留天数，共用校验和缺省规则。

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};

use crate::db::db_error;

pub const DEFAULT_DAYS: i64 = 30;
const VALID_DAYS: std::ops::RangeInclusive<i64> = 1..=365;

pub struct RetentionSetting {
    key: &'static str,
    error_code: &'static str,
}

pub const TRASH: RetentionSetting = RetentionSetting {
    key: "trash.retention_days",
    error_code: "TRASH_SETTING_INVALID",
};
pub const ORPHAN_CARDS: RetentionSetting = RetentionSetting {
    key: "review.orphan_retention_days",
    error_code: "REVIEW_REQUEST_INVALID",
};

impl RetentionSetting {
    pub fn read(&self, conn: &Connection) -> Result<i64, String> {
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                [self.key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| db_error("读取保留期限", e))?;
        Ok(raw
            .and_then(|value| value.trim().parse().ok())
            .filter(|days| VALID_DAYS.contains(days))
            .unwrap_or(DEFAULT_DAYS))
    }

    pub fn save(&self, conn: &Connection, days: i64, now: DateTime<Utc>) -> Result<i64, String> {
        if !VALID_DAYS.contains(&days) {
            return Err(format!("{}: 保留期限应为 1–365 天的整数", self.error_code));
        }
        conn.execute(
            "INSERT INTO app_settings (key, value, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![self.key, days.to_string(), now.to_rfc3339()],
        )
        .map_err(|e| db_error("保存保留期限", e))?;
        Ok(days)
    }
}
