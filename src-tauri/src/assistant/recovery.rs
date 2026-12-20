//! 学习助手启动恢复。
//!
//! 应用异常退出或升级重启后，遗留的 `streaming` 消息不会再有 worker 收尾，
//! 初始化阶段统一置为 `interrupted` 并写入 `APP_RESTARTED`（D10 / §4.2）。
//! 已写入的 `pending` 动作不受影响，仍可继续确认。

use rusqlite::{Connection, params};

pub const APP_RESTARTED_ERROR_CODE: &str = "APP_RESTARTED";
pub const APP_RESTARTED_ERROR_MESSAGE: &str = "应用重启，生成已中断";

/// 把遗留的 `streaming` 消息置为 `interrupted`，返回受影响行数。
///
/// 仅更新 `status = 'streaming'` 的行，可安全重复调用；`updated_at` 由调用方传入，
/// 便于初始化阶段复用同一时间戳与测试注入固定时间。
pub fn recover_interrupted_messages(conn: &Connection, updated_at: &str) -> Result<usize, String> {
    conn.execute(
        "UPDATE chat_messages
         SET status = 'interrupted',
             error_code = ?1,
             error_message = ?2,
             updated_at = ?3
         WHERE status = 'streaming'",
        params![
            APP_RESTARTED_ERROR_CODE,
            APP_RESTARTED_ERROR_MESSAGE,
            updated_at
        ],
    )
    .map_err(|e| format!("恢复中断的对话消息失败：{e}"))
}
