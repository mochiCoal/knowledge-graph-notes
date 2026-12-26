//! 学习助手后端模块（P1 RAG 问答 / P2 笔记整理）。

pub mod actions;
pub mod card_generation;
#[allow(dead_code)] // 能力查询与枚举辅助仍有 B4 及测试未接入项
pub mod gate;
pub mod mentions;
#[allow(dead_code)] // 部分提示词便捷封装当前仅供测试与后续复用
pub mod prompt;
pub mod recovery;
#[allow(dead_code)] // 事件记录器、空实现与部分服务入口供测试 / 后续命令接入
pub mod service;
#[allow(dead_code)] // 部分工具元数据访问器与参数序列化当前仅供测试 / 后续复用
pub mod tools;
#[allow(dead_code)] // Scripted 测试传输与部分请求 / 快照辅助当前仅测试使用
pub mod transport;
