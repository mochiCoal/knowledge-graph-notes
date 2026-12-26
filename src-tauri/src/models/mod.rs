//! # 数据模型层
//!
//! 存放与 SQLite 表结构一一对应的 Rust 结构体，以及命令层使用的请求 / 响应结构。
//!
//! 约定：
//! 1. 字段使用 snake_case，与数据库列名保持一致，减少映射代码；
//! 2. 查询结果结构体实现 `serde::Serialize`，写入参数实现 `serde::Deserialize`；
//! 3. 时间字段以 ISO 8601 字符串存储，与 `chrono` 序列化格式保持一致。
//!
//! 当前已实现：课程、知识点、笔记、标签、知识点关联、首页、搜索、备份结果与云端备份结构。

#[allow(dead_code)] // 助手模型在 A2–A6 逐步接入
pub mod assistant;
pub mod ai_cards;
pub mod backup;
#[allow(dead_code)] // 云端备份模型在 T3–T11 逐步接入
pub mod cloud_backup;
pub mod course;
pub mod course_transfer;
pub mod dashboard;
pub mod knowledge_point;
#[allow(dead_code)]
pub mod mastery;
pub mod note;
#[allow(dead_code)]
pub mod notes;
pub mod rag;
pub mod relation;
#[allow(dead_code)] // 间隔重复模型在 T2–T12 逐步接入
pub mod review;
pub mod search;
pub mod tag;
