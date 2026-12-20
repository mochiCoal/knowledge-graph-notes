//! 学习助手后端模块（P1 RAG 问答 / P2 笔记整理）。

#[allow(dead_code)] // 闸门解析结果在 A4–A6 接入运行编排与命令层
pub mod gate;
#[allow(dead_code)] // 提示词与检索上下文在 A5 接入运行编排
pub mod prompt;
pub mod recovery;
#[allow(dead_code)] // 服务入口待 A6 命令层与测试全面接入
pub mod service;
#[allow(dead_code)] // 传输层与 SSE 解析器在 A5 接入运行编排
pub mod transport;
