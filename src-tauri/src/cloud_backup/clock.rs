#![allow(dead_code)]

use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};

/// 应用启动后延迟首次检查的秒数
pub(crate) const STARTUP_DELAY_SECONDS: i64 = 60;
/// 调度器轮询间隔的秒数
pub(crate) const CHECK_INTERVAL_SECONDS: i64 = 60;

pub(crate) trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// 测试用可注入时钟，不依赖真实等待
pub(crate) struct MockClock {
    now: Mutex<DateTime<Utc>>,
}

impl MockClock {
    pub(crate) fn new(now: DateTime<Utc>) -> Self {
        Self {
            now: Mutex::new(now.with_timezone(&Utc)),
        }
    }

    pub(crate) fn set(&self, now: DateTime<Utc>) {
        *self
            .now
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = now.with_timezone(&Utc);
    }

    pub(crate) fn advance(&self, duration: Duration) {
        let mut guard = self
            .now
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = *guard + duration;
    }
}

impl Clock for MockClock {
    fn now(&self) -> DateTime<Utc> {
        *self
            .now
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
