//! 间隔重复复习核心模块。
//!
//! T2 先落地纯逻辑的 Markdown 制卡解析器；同步、调度、队列与统计在后续任务接入。

#[allow(dead_code)] // 解析器在 T3/T7 接入前先保留模块级接口
pub mod markdown;
#[allow(dead_code)]
pub mod scheduler;
#[allow(dead_code)]
pub mod sync;
pub mod queue;
pub mod stats;

#[cfg(test)]
mod markdown_tests;
#[cfg(test)]
mod scheduler_tests;
#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod queue_tests;
#[cfg(test)]
mod stats_tests;
