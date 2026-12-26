//! # 命令层（Tauri Commands）
//!
//! 集中存放暴露给前端的 `#[tauri::command]` 函数，按业务领域拆分子模块，
//! 由 `lib.rs` 统一注册到 `invoke_handler`。
//!
//! 约定：
//! 1. 命令函数只负责参数接收、调用数据库访问逻辑、组装返回值，不直接拼接复杂 SQL；
//! 2. 统一返回 `Result<T, String>`，错误信息使用中文，前端可直接展示；
//! 3. 新增命令后必须在 `lib.rs` 的 `invoke_handler` 中注册，否则前端调用会报错。
//!
//! 当前已实现：课程、知识点、笔记、标签、知识点关联的完整命令，
//! 以及首页概览、全局搜索与数据库备份 / 恢复等辅助能力。

pub mod ai_cards;
pub mod assistant;
pub mod backup;
pub mod cloud_backup;
pub mod course;
pub mod course_transfer;
pub mod dashboard;
pub mod knowledge_point;
pub mod note;
pub mod note_history;
pub mod note_trash;
pub mod rag;
pub mod relation;
pub mod review;
pub mod search;
pub mod tag;
pub mod trash_subtree;

#[cfg(test)]
mod assistant_tests;
#[cfg(test)]
mod note_p1_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod review_perf_tests;
#[cfg(test)]
mod mastery_tests;
