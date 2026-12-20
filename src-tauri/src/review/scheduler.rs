//! FSRS 调度适配、阶段状态机与到期时间落地。
//!
//! 本模块是唯一接触 `fsrs` crate 的位置，所有核心函数均为纯函数：
//! 显式接收 `now`、设置与时区，不读取系统时钟，也不访问数据库。

use std::fmt;

use chrono::{
    DateTime, Duration, FixedOffset, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc,
};
use fsrs::DEFAULT_PARAMETERS;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::models::review::{ReviewSettingsRow, ReviewStateRow};

pub const DEFAULT_MODEL_VERSION: &str = "fsrs-7";
pub const FSRS7_VERSION: &str = "fsrs-7";
pub const FSRS6_VERSION: &str = "fsrs-6";
pub const FSRS7_PARAMETER_COUNT: usize = 34;
pub const FSRS6_PARAMETER_COUNT: usize = 21;

pub const MIN_DESIRED_RETENTION: f64 = 0.70;
pub const MAX_DESIRED_RETENTION: f64 = 0.97;
pub const MIN_DAY_CUTOFF_HOUR: i64 = 0;
pub const MAX_DAY_CUTOFF_HOUR: i64 = 23;
pub const MIN_AGAIN_DELAY_MINUTES: i64 = 1;
pub const MAX_AGAIN_DELAY_MINUTES: i64 = 180;
pub const MIN_MAX_INTERVAL_DAYS: i64 = 1;
pub const MAX_MAX_INTERVAL_DAYS: i64 = 36500;

/// 调度核心错误。`Display` 输出符合 `REVIEW_<CODE>: 中文提示` 约定，便于命令层直接映射。
#[derive(Debug, Clone, PartialEq)]
pub enum SchedulerError {
    ModelMismatch {
        state_version: String,
        settings_version: String,
    },
    ModelVersionMissing {
        side: &'static str,
    },
    UnsupportedModelVersion(String),
    InvalidSettings {
        field: &'static str,
        reason: String,
    },
    InvalidParameters(String),
    InvalidRating(i64),
    InvalidState(String),
    InvalidInterval(f32),
    Fsrs(String),
}

impl SchedulerError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::ModelMismatch { .. }
            | Self::ModelVersionMissing { .. }
            | Self::UnsupportedModelVersion(_) => "REVIEW_MODEL_MISMATCH",
            Self::InvalidSettings { .. } | Self::InvalidParameters(_) => "REVIEW_SETTINGS_INVALID",
            Self::InvalidRating(_) => "REVIEW_INVALID_RATING",
            Self::InvalidState(_) | Self::InvalidInterval(_) | Self::Fsrs(_) => {
                "REVIEW_VALIDATION_FAILED"
            }
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::ModelMismatch {
                state_version,
                settings_version,
            } => format!(
                "卡片状态模型版本与复习设置不一致（卡片：{state_version}，设置：{settings_version}），请先重建或迁移卡片状态"
            ),
            Self::ModelVersionMissing { side } => {
                format!("{side}缺少模型版本（model_version），无法计算复习结果")
            }
            Self::UnsupportedModelVersion(version) => {
                format!("不支持的模型版本「{version}」：v1 仅支持 fsrs-7")
            }
            Self::InvalidSettings { field, reason } => {
                format!("复习设置项 {field} 非法：{reason}")
            }
            Self::InvalidParameters(reason) => format!("FSRS 参数非法：{reason}"),
            Self::InvalidRating(value) => format!("评分非法：{value}（仅允许 1..=4）"),
            Self::InvalidState(reason) => format!("卡片复习状态非法：{reason}"),
            Self::InvalidInterval(value) => format!("排期间隔非法：{value}"),
            Self::Fsrs(reason) => reason.clone(),
        }
    }

    pub fn to_prefixed_message(&self) -> String {
        format!("{}: {}", self.code(), self.message())
    }
}

impl fmt::Display for SchedulerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

impl std::error::Error for SchedulerError {}

/// 复习阶段
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    New,
    Learning,
    Relearning,
    Review,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Learning => "learning",
            Self::Relearning => "relearning",
            Self::Review => "review",
        }
    }

    pub fn from_db_str(value: &str) -> Result<Self, SchedulerError> {
        match value {
            "new" => Ok(Self::New),
            "learning" => Ok(Self::Learning),
            "relearning" => Ok(Self::Relearning),
            "review" => Ok(Self::Review),
            other => Err(SchedulerError::InvalidState(format!("未知阶段「{other}」"))),
        }
    }
}

/// 评分：1=Again（忘记）、2=Hard（困难）、3=Good（良好）、4=Easy（简单）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rating {
    Again,
    Hard,
    Good,
    Easy,
}

impl Rating {
    pub const ALL: [Self; 4] = [Self::Again, Self::Hard, Self::Good, Self::Easy];

    pub fn from_i64(value: i64) -> Result<Self, SchedulerError> {
        match value {
            1 => Ok(Self::Again),
            2 => Ok(Self::Hard),
            3 => Ok(Self::Good),
            4 => Ok(Self::Easy),
            other => Err(SchedulerError::InvalidRating(other)),
        }
    }

    pub fn value(self) -> i64 {
        match self {
            Self::Again => 1,
            Self::Hard => 2,
            Self::Good => 3,
            Self::Easy => 4,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Again => 0,
            Self::Hard => 1,
            Self::Good => 2,
            Self::Easy => 3,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Again => "忘记",
            Self::Hard => "困难",
            Self::Good => "良好",
            Self::Easy => "简单",
        }
    }
}

/// 与 `review_states` 三列对应的 FSRS 记忆状态。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemoryState {
    pub stability: f32,
    pub difficulty: f32,
    pub stability_fast: f32,
}

impl MemoryState {
    pub fn new(stability: f32, difficulty: f32, stability_fast: f32) -> Self {
        Self {
            stability,
            difficulty,
            stability_fast,
        }
    }

    /// 由 `review_states` 的三个可空列还原记忆状态。
    /// 参数顺序与表列顺序一致：`stability, stability_fast, difficulty`。
    pub fn from_columns(
        stability: Option<f64>,
        stability_fast: Option<f64>,
        difficulty: Option<f64>,
    ) -> Result<Option<Self>, SchedulerError> {
        match (stability, stability_fast, difficulty) {
            (None, None, None) => Ok(None),
            (Some(stability), Some(stability_fast), Some(difficulty)) => {
                if !stability.is_finite() || !stability_fast.is_finite() || !difficulty.is_finite()
                {
                    return Err(SchedulerError::InvalidState(
                        "记忆状态包含非有限数值".to_string(),
                    ));
                }
                let memory = Self {
                    stability: stability as f32,
                    difficulty: difficulty as f32,
                    stability_fast: stability_fast as f32,
                };
                memory.validate()?;
                Ok(Some(memory))
            }
            _ => Err(SchedulerError::InvalidState(
                "记忆状态三列必须同时为空或同时有值".to_string(),
            )),
        }
    }

    pub fn from_state_row(row: &ReviewStateRow) -> Result<Option<Self>, SchedulerError> {
        Self::from_columns(row.stability, row.stability_fast, row.difficulty)
    }

    /// 转回 `review_states` 三列，顺序与表列一致：`(stability, stability_fast, difficulty)`。
    pub fn to_columns(self) -> (f64, f64, f64) {
        (
            self.stability as f64,
            self.stability_fast as f64,
            self.difficulty as f64,
        )
    }

    pub fn apply_to_state_row(self, row: &mut ReviewStateRow) {
        let (stability, stability_fast, difficulty) = self.to_columns();
        row.stability = Some(stability);
        row.stability_fast = Some(stability_fast);
        row.difficulty = Some(difficulty);
    }

    pub fn clear_state_row(row: &mut ReviewStateRow) {
        row.stability = None;
        row.stability_fast = None;
        row.difficulty = None;
    }

    fn validate(self) -> Result<(), SchedulerError> {
        if !self.stability.is_finite() || self.stability <= 0.0 {
            return Err(SchedulerError::InvalidState(format!(
                "stability 非法：{}",
                self.stability
            )));
        }
        if !self.stability_fast.is_finite() || self.stability_fast <= 0.0 {
            return Err(SchedulerError::InvalidState(format!(
                "stability_fast 非法：{}",
                self.stability_fast
            )));
        }
        if !self.difficulty.is_finite() || !(1.0..=10.0).contains(&self.difficulty) {
            return Err(SchedulerError::InvalidState(format!(
                "difficulty 非法：{}",
                self.difficulty
            )));
        }
        Ok(())
    }

    fn from_fsrs(memory: fsrs::MemoryState) -> Self {
        Self {
            stability: memory.stability,
            difficulty: memory.difficulty,
            stability_fast: memory.stability_fast,
        }
    }

    fn to_fsrs(self) -> fsrs::MemoryState {
        fsrs::MemoryState {
            stability: self.stability,
            difficulty: self.difficulty,
            stability_fast: self.stability_fast,
        }
    }
}

/// 调度所需的复习设置。字段语义与 `review_settings` 表一致。
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerSettings {
    pub desired_retention: f64,
    pub day_cutoff_hour: i64,
    pub again_delay_minutes: i64,
    pub max_interval_days: i64,
    pub model_version: String,
    pub fsrs_parameters: Option<String>,
}

impl Default for SchedulerSettings {
    fn default() -> Self {
        Self {
            desired_retention: 0.9,
            day_cutoff_hour: 4,
            again_delay_minutes: 10,
            max_interval_days: 36500,
            model_version: DEFAULT_MODEL_VERSION.to_string(),
            fsrs_parameters: None,
        }
    }
}

impl From<&ReviewSettingsRow> for SchedulerSettings {
    fn from(row: &ReviewSettingsRow) -> Self {
        Self {
            desired_retention: row.desired_retention,
            day_cutoff_hour: row.day_cutoff_hour,
            again_delay_minutes: row.again_delay_minutes,
            max_interval_days: row.max_interval_days,
            model_version: row.model_version.clone(),
            fsrs_parameters: row.fsrs_parameters.clone(),
        }
    }
}

impl SchedulerSettings {
    pub fn validate(&self) -> Result<(), SchedulerError> {
        if !self.desired_retention.is_finite()
            || !(MIN_DESIRED_RETENTION..=MAX_DESIRED_RETENTION).contains(&self.desired_retention)
        {
            return Err(SchedulerError::InvalidSettings {
                field: "desired_retention",
                reason: format!(
                    "{} 不在 {MIN_DESIRED_RETENTION}..={MAX_DESIRED_RETENTION} 范围内",
                    self.desired_retention
                ),
            });
        }
        if !(MIN_DAY_CUTOFF_HOUR..=MAX_DAY_CUTOFF_HOUR).contains(&self.day_cutoff_hour) {
            return Err(SchedulerError::InvalidSettings {
                field: "day_cutoff_hour",
                reason: format!(
                    "{} 不在 {MIN_DAY_CUTOFF_HOUR}..={MAX_DAY_CUTOFF_HOUR} 范围内",
                    self.day_cutoff_hour
                ),
            });
        }
        if !(MIN_AGAIN_DELAY_MINUTES..=MAX_AGAIN_DELAY_MINUTES).contains(&self.again_delay_minutes)
        {
            return Err(SchedulerError::InvalidSettings {
                field: "again_delay_minutes",
                reason: format!(
                    "{} 不在 {MIN_AGAIN_DELAY_MINUTES}..={MAX_AGAIN_DELAY_MINUTES} 范围内",
                    self.again_delay_minutes
                ),
            });
        }
        if !(MIN_MAX_INTERVAL_DAYS..=MAX_MAX_INTERVAL_DAYS).contains(&self.max_interval_days) {
            return Err(SchedulerError::InvalidSettings {
                field: "max_interval_days",
                reason: format!(
                    "{} 不在 {MIN_MAX_INTERVAL_DAYS}..={MAX_MAX_INTERVAL_DAYS} 范围内",
                    self.max_interval_days
                ),
            });
        }
        if self.model_version.trim().is_empty() {
            return Err(SchedulerError::ModelVersionMissing {
                side: "复习设置"
            });
        }
        Ok(())
    }
}

/// 卡片当前调度状态（与 `review_states` 行互转）。
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewCardState {
    pub phase: Phase,
    pub due_at: Option<DateTime<Utc>>,
    pub last_reviewed_at: Option<DateTime<Utc>>,
    pub memory: Option<MemoryState>,
    pub interval_days: f64,
    pub reps: i64,
    pub lapses: i64,
    pub model_version: String,
}

impl ReviewCardState {
    pub fn new(model_version: impl Into<String>) -> Self {
        Self {
            phase: Phase::New,
            due_at: None,
            last_reviewed_at: None,
            memory: None,
            interval_days: 0.0,
            reps: 0,
            lapses: 0,
            model_version: model_version.into(),
        }
    }

    pub fn from_state_row(row: &ReviewStateRow) -> Result<Self, SchedulerError> {
        let phase = Phase::from_db_str(&row.phase)?;
        let due_at = parse_optional_rfc3339(row.due_at.as_deref(), "due_at")?;
        let last_reviewed_at =
            parse_optional_rfc3339(row.last_reviewed_at.as_deref(), "last_reviewed_at")?;
        let memory = MemoryState::from_state_row(row)?;
        if !row.interval_days.is_finite() || row.interval_days < 0.0 {
            return Err(SchedulerError::InvalidState(format!(
                "interval_days 非法：{}",
                row.interval_days
            )));
        }
        if row.reps < 0 || row.lapses < 0 {
            return Err(SchedulerError::InvalidState(format!(
                "reps/lapses 非法：reps={}，lapses={}",
                row.reps, row.lapses
            )));
        }
        Ok(Self {
            phase,
            due_at,
            last_reviewed_at,
            memory,
            interval_days: row.interval_days,
            reps: row.reps,
            lapses: row.lapses,
            model_version: row.model_version.clone(),
        })
    }

    pub fn to_state_row(
        &self,
        card_id: impl Into<String>,
        updated_at: DateTime<Utc>,
    ) -> ReviewStateRow {
        let (stability, stability_fast, difficulty) = match self.memory {
            Some(memory) => {
                let (stability, stability_fast, difficulty) = memory.to_columns();
                (Some(stability), Some(stability_fast), Some(difficulty))
            }
            None => (None, None, None),
        };
        ReviewStateRow {
            card_id: card_id.into(),
            phase: self.phase.as_str().to_string(),
            due_at: self.due_at.map(|value| value.to_rfc3339()),
            last_reviewed_at: self.last_reviewed_at.map(|value| value.to_rfc3339()),
            stability,
            stability_fast,
            difficulty,
            interval_days: self.interval_days,
            reps: self.reps,
            lapses: self.lapses,
            model_version: self.model_version.clone(),
            updated_at: updated_at.to_rfc3339(),
        }
    }

    pub fn apply_to_state_row(&self, row: &mut ReviewStateRow, updated_at: DateTime<Utc>) {
        row.phase = self.phase.as_str().to_string();
        row.due_at = self.due_at.map(|value| value.to_rfc3339());
        row.last_reviewed_at = self.last_reviewed_at.map(|value| value.to_rfc3339());
        match self.memory {
            Some(memory) => memory.apply_to_state_row(row),
            None => MemoryState::clear_state_row(row),
        }
        row.interval_days = self.interval_days;
        row.reps = self.reps;
        row.lapses = self.lapses;
        row.model_version = self.model_version.clone();
        row.updated_at = updated_at.to_rfc3339();
    }
}

fn parse_optional_rfc3339(
    value: Option<&str>,
    field: &'static str,
) -> Result<Option<DateTime<Utc>>, SchedulerError> {
    match value {
        None => Ok(None),
        Some(raw) if raw.trim().is_empty() => Err(SchedulerError::InvalidState(format!(
            "{field} 不能为空字符串"
        ))),
        Some(raw) => DateTime::parse_from_rfc3339(raw)
            .map(|parsed| Some(parsed.with_timezone(&Utc)))
            .map_err(|error| {
                SchedulerError::InvalidState(format!("{field} 不是合法 RFC 3339 时间：{error}"))
            }),
    }
}

/// 计算模型参数指纹：`sha256("fsrs-v1\0{model_version}\0" + 有序 f32 文本)`。
pub fn compute_parameters_hash(model_version: &str, parameters: &[f32]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"fsrs-v1\0");
    hasher.update(model_version.as_bytes());
    hasher.update(b"\0");
    for (index, parameter) in parameters.iter().enumerate() {
        if index > 0 {
            hasher.update(b",");
        }
        let normalized = if *parameter == 0.0 { 0.0 } else { *parameter };
        hasher.update(format!("{normalized:.8e}").as_bytes());
    }
    format!("{:x}", hasher.finalize())
}

/// v1 仅构造 FSRS-7 引擎；显式传入 34 参数。
#[derive(Debug, Clone)]
pub struct FsrsEngine {
    fsrs: fsrs::FSRS,
    parameters: [f32; FSRS7_PARAMETER_COUNT],
    parameters_hash: String,
}

impl FsrsEngine {
    pub fn from_settings(settings: &SchedulerSettings) -> Result<Self, SchedulerError> {
        settings.validate()?;
        if settings.model_version != FSRS7_VERSION {
            return Err(SchedulerError::UnsupportedModelVersion(
                settings.model_version.clone(),
            ));
        }
        let parameters: Vec<f32> = match &settings.fsrs_parameters {
            Some(raw) => parse_parameters_json(raw, FSRS7_PARAMETER_COUNT, FSRS7_VERSION)?,
            None => DEFAULT_PARAMETERS.to_vec(),
        };
        Self::from_fsrs7_parameters(parameters)
    }

    pub fn default_fsrs7() -> Result<Self, SchedulerError> {
        Self::from_settings(&SchedulerSettings::default())
    }

    fn from_fsrs7_parameters(parameters: Vec<f32>) -> Result<Self, SchedulerError> {
        let parameter_array: [f32; FSRS7_PARAMETER_COUNT] =
            parameters.as_slice().try_into().map_err(|_| {
                SchedulerError::InvalidParameters(format!(
                    "fsrs-7 需要恰好 {FSRS7_PARAMETER_COUNT} 个参数，实际 {} 个",
                    parameters.len()
                ))
            })?;
        let fsrs = fsrs::FSRS::new(&parameters).map_err(|error| {
            SchedulerError::InvalidParameters(format!("构造 FSRS 引擎失败：{error}"))
        })?;
        if fsrs.version() != fsrs::ModelVersion::Fsrs7 {
            return Err(SchedulerError::InvalidParameters(
                "参数数组未能选择 FSRS-7 模型".to_string(),
            ));
        }
        let parameters_hash = compute_parameters_hash(FSRS7_VERSION, &parameter_array);
        Ok(Self {
            fsrs,
            parameters: parameter_array,
            parameters_hash,
        })
    }

    /// fsrs-6 只保留参数校验入口，v1 不构造、不对外开启 FSRS-6 引擎。
    pub fn validate_fsrs6_parameters_json(raw: &str) -> Result<(), SchedulerError> {
        let parameters = parse_parameters_json(raw, FSRS6_PARAMETER_COUNT, FSRS6_VERSION)?;
        let fsrs = fsrs::FSRS::new(&parameters).map_err(|error| {
            SchedulerError::InvalidParameters(format!("校验 fsrs-6 参数失败：{error}"))
        })?;
        if fsrs.version() != fsrs::ModelVersion::Fsrs6 {
            return Err(SchedulerError::InvalidParameters(
                "参数数组未能选择 FSRS-6 模型".to_string(),
            ));
        }
        Ok(())
    }

    pub fn model_version(&self) -> &'static str {
        FSRS7_VERSION
    }

    pub fn parameters(&self) -> &[f32; FSRS7_PARAMETER_COUNT] {
        &self.parameters
    }

    pub fn parameters_hash(&self) -> &str {
        &self.parameters_hash
    }

    fn next_states(
        &self,
        current_memory: Option<MemoryState>,
        desired_retention: f32,
        elapsed_days: f32,
    ) -> Result<fsrs::NextStates, SchedulerError> {
        self.fsrs
            .next_states_with_elapsed_days(
                current_memory.map(MemoryState::to_fsrs),
                desired_retention,
                elapsed_days,
            )
            .map_err(|error| SchedulerError::Fsrs(format!("FSRS 计算下一状态失败：{error}")))
    }
}

fn parse_parameters_json(
    raw: &str,
    expected_len: usize,
    model_label: &str,
) -> Result<Vec<f32>, SchedulerError> {
    let parsed: Vec<f64> = serde_json::from_str(raw).map_err(|error| {
        SchedulerError::InvalidParameters(format!("{model_label} 参数 JSON 解析失败：{error}"))
    })?;
    if parsed.len() != expected_len {
        return Err(SchedulerError::InvalidParameters(format!(
            "{model_label} 需要恰好 {expected_len} 个参数，实际 {} 个",
            parsed.len()
        )));
    }
    let mut parameters = Vec::with_capacity(expected_len);
    for (index, value) in parsed.into_iter().enumerate() {
        if !value.is_finite() {
            return Err(SchedulerError::InvalidParameters(format!(
                "第 {} 个参数不是有限数值",
                index + 1
            )));
        }
        let narrowed = value as f32;
        if !narrowed.is_finite() {
            return Err(SchedulerError::InvalidParameters(format!(
                "第 {} 个参数超出 f32 范围",
                index + 1
            )));
        }
        parameters.push(narrowed);
    }
    Ok(parameters)
}

/// 时区注入：生产用系统本地时区，测试用固定偏移（可用前后偏移模拟夏令时切换）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeZoneSpec {
    System,
    Fixed(FixedOffset),
}

impl TimeZoneSpec {
    pub fn local_datetime(self, now: DateTime<Utc>) -> DateTime<FixedOffset> {
        match self {
            Self::System => now.with_timezone(&Local).fixed_offset(),
            Self::Fixed(offset) => now.with_timezone(&offset),
        }
    }

    pub fn local_to_utc(self, naive: NaiveDateTime) -> Result<DateTime<Utc>, SchedulerError> {
        match self {
            Self::Fixed(offset) => offset
                .from_local_datetime(&naive)
                .single()
                .map(|value| value.with_timezone(&Utc))
                .ok_or_else(|| {
                    SchedulerError::InvalidState("固定偏移时区无法转换本地时间".to_string())
                }),
            Self::System => Local
                .from_local_datetime(&naive)
                .earliest()
                .map(|value| value.with_timezone(&Utc))
                .ok_or_else(|| {
                    SchedulerError::InvalidState(format!("本地时间不存在（夏令时跳变）：{naive}"))
                }),
        }
    }
}

/// 由于实际时间差得到的小数天数；负值（时钟回拨）钳制为 0。
pub fn elapsed_days_f32(last_reviewed_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> f32 {
    match last_reviewed_at {
        Some(last) => ((now - last).num_seconds() as f64 / 86_400.0).max(0.0) as f32,
        None => 0.0,
    }
}

fn validate_day_cutoff_hour(day_cutoff_hour: i64) -> Result<(), SchedulerError> {
    if !(MIN_DAY_CUTOFF_HOUR..=MAX_DAY_CUTOFF_HOUR).contains(&day_cutoff_hour) {
        return Err(SchedulerError::InvalidSettings {
            field: "day_cutoff_hour",
            reason: format!(
                "{} 不在 {MIN_DAY_CUTOFF_HOUR}..={MAX_DAY_CUTOFF_HOUR} 范围内",
                day_cutoff_hour
            ),
        });
    }
    Ok(())
}

fn review_day_date(local: DateTime<FixedOffset>, day_cutoff_hour: i64) -> NaiveDate {
    let date = local.date_naive();
    if (local.hour() as i64) < day_cutoff_hour {
        date - Duration::days(1)
    } else {
        date
    }
}

/// 本地复习日 key（`YYYY-MM-DD`），本地小时小于日界线小时归前一天。
pub fn review_day_key(
    now: DateTime<Utc>,
    day_cutoff_hour: i64,
    timezone: TimeZoneSpec,
) -> Result<String, SchedulerError> {
    validate_day_cutoff_hour(day_cutoff_hour)?;
    let local = timezone.local_datetime(now);
    let day = review_day_date(local, day_cutoff_hour);
    Ok(day.format("%Y-%m-%d").to_string())
}

/// 下一次日界重置时刻（UTC）：当前本地时刻早于今日 cutoff 取今日 cutoff，否则取次日 cutoff。
pub fn next_reset_at(
    now: DateTime<Utc>,
    day_cutoff_hour: i64,
    timezone: TimeZoneSpec,
) -> Result<DateTime<Utc>, SchedulerError> {
    validate_day_cutoff_hour(day_cutoff_hour)?;
    let local = timezone.local_datetime(now);
    let cutoff_hour = day_cutoff_hour as u32;
    let cutoff_time = local
        .date_naive()
        .and_hms_opt(cutoff_hour, 0, 0)
        .ok_or_else(|| SchedulerError::InvalidSettings {
            field: "day_cutoff_hour",
            reason: format!("无法构造日界时间：{day_cutoff_hour}"),
        })?;
    let target = if local.time() < cutoff_time.time() {
        cutoff_time
    } else {
        let next_date = local
            .date_naive()
            .checked_add_days(chrono::Days::new(1))
            .ok_or_else(|| SchedulerError::InvalidState("日期溢出".to_string()))?;
        next_date
            .and_hms_opt(cutoff_hour, 0, 0)
            .ok_or_else(|| SchedulerError::InvalidSettings {
                field: "day_cutoff_hour",
                reason: format!("无法构造日界时间：{day_cutoff_hour}"),
            })?
    };
    timezone.local_to_utc(target)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DueAtResult {
    pub due_at: DateTime<Utc>,
    pub effective_interval_days: f64,
}

/// 把 FSRS 候选间隔落成 UTC 到期时刻与实际采用的有效间隔。
pub fn compute_due_at(
    now: DateTime<Utc>,
    interval_days: f32,
    is_again: bool,
    settings: &SchedulerSettings,
    timezone: TimeZoneSpec,
) -> Result<DueAtResult, SchedulerError> {
    settings.validate()?;

    if is_again {
        let minutes = settings.again_delay_minutes;
        let due_at = now
            .checked_add_signed(Duration::minutes(minutes))
            .ok_or_else(|| SchedulerError::InvalidState("Again 到期时间溢出".to_string()))?;
        return Ok(DueAtResult {
            due_at,
            effective_interval_days: minutes as f64 / 1440.0,
        });
    }

    if interval_days.is_nan() {
        return Err(SchedulerError::InvalidInterval(interval_days));
    }

    let max_interval_days = settings.max_interval_days as f32;
    let clamped = if interval_days <= 0.0 {
        0.0
    } else if interval_days > max_interval_days {
        max_interval_days
    } else {
        interval_days
    };

    if clamped < 1.0 {
        let seconds = clamped as f64 * 86_400.0;
        let nanos = (seconds * 1_000_000_000.0).round();
        let due_at = now
            .checked_add_signed(Duration::nanoseconds(nanos as i64))
            .ok_or_else(|| SchedulerError::InvalidState("短间隔到期时间溢出".to_string()))?;
        return Ok(DueAtResult {
            due_at,
            effective_interval_days: clamped as f64,
        });
    }

    let days = clamped.round().max(1.0) as i64;
    let effective_interval_days = days as f64;
    let local = timezone.local_datetime(now);
    let review_day = review_day_date(local, settings.day_cutoff_hour);
    let due_date = review_day
        .checked_add_days(chrono::Days::new(days as u64))
        .ok_or_else(|| SchedulerError::InvalidState("到期日期溢出".to_string()))?;
    let due_naive = due_date
        .and_hms_opt(settings.day_cutoff_hour as u32, 0, 0)
        .ok_or_else(|| SchedulerError::InvalidSettings {
            field: "day_cutoff_hour",
            reason: format!("无法构造到期日界时间：{}", settings.day_cutoff_hour),
        })?;
    let due_at = timezone.local_to_utc(due_naive)?;
    Ok(DueAtResult {
        due_at,
        effective_interval_days,
    })
}

/// 四档按钮间隔中文文案固定规则。
pub fn interval_label(interval_days: f64, is_again: bool, again_delay_minutes: i64) -> String {
    if is_again {
        return format!("{again_delay_minutes} 分钟后");
    }
    if interval_days < 1.0 {
        let hours = interval_days * 24.0;
        if hours < 1.0 {
            let minutes = (interval_days * 1440.0).round().max(1.0) as i64;
            format!("约 {minutes} 分钟后")
        } else {
            let rounded_hours = hours.round().max(1.0) as i64;
            format!("{rounded_hours} 小时后")
        }
    } else {
        let days = interval_days.round().max(1.0) as i64;
        format!("{days} 天")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RatingPreview {
    pub rating: Rating,
    pub label: &'static str,
    pub phase_after: Phase,
    pub memory: MemoryState,
    pub fsrs_interval_days: f32,
    pub interval_days: f64,
    pub interval_label: String,
    pub due_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReviewOutcome {
    pub rating: Rating,
    pub previews: [RatingPreview; 4],
    pub new_state: ReviewCardState,
    pub elapsed_days: f32,
    pub scheduled_days: f64,
    pub day_key: String,
}

impl ReviewOutcome {
    pub fn preview_for(&self, rating: Rating) -> &RatingPreview {
        &self.previews[rating.index()]
    }
}

fn transition_phase(before: Phase, rating: Rating) -> (Phase, i64) {
    match (before, rating) {
        (Phase::New, Rating::Again) => (Phase::Learning, 0),
        (Phase::New, _) => (Phase::Review, 0),
        (Phase::Learning, Rating::Again) => (Phase::Learning, 0),
        (Phase::Learning, _) => (Phase::Review, 0),
        (Phase::Relearning, Rating::Again) => (Phase::Relearning, 0),
        (Phase::Relearning, _) => (Phase::Review, 0),
        (Phase::Review, Rating::Again) => (Phase::Relearning, 1),
        (Phase::Review, _) => (Phase::Review, 0),
    }
}

fn validate_state_for_scheduling(state: &ReviewCardState) -> Result<(), SchedulerError> {
    if !state.interval_days.is_finite() || state.interval_days < 0.0 {
        return Err(SchedulerError::InvalidState(format!(
            "interval_days 非法：{}",
            state.interval_days
        )));
    }
    if state.reps < 0 || state.lapses < 0 {
        return Err(SchedulerError::InvalidState(format!(
            "reps/lapses 非法：reps={}，lapses={}",
            state.reps, state.lapses
        )));
    }
    if let Some(memory) = state.memory {
        memory.validate()?;
    }
    match state.phase {
        Phase::New => {
            if state.memory.is_some() {
                return Err(SchedulerError::InvalidState(
                    "new 状态不应包含记忆状态".to_string(),
                ));
            }
            if state.last_reviewed_at.is_some() {
                return Err(SchedulerError::InvalidState(
                    "new 状态不应包含 last_reviewed_at".to_string(),
                ));
            }
        }
        Phase::Learning | Phase::Relearning | Phase::Review => {
            if state.memory.is_none() {
                return Err(SchedulerError::InvalidState(format!(
                    "{} 状态缺少记忆状态",
                    state.phase.as_str()
                )));
            }
            if state.last_reviewed_at.is_none() {
                return Err(SchedulerError::InvalidState(format!(
                    "{} 状态缺少 last_reviewed_at",
                    state.phase.as_str()
                )));
            }
        }
    }
    Ok(())
}

/// 计算四档预览与选中评分的新状态；预览与提交共用本函数，全程无副作用。
pub fn compute_review_outcome(
    state: &ReviewCardState,
    rating: Rating,
    now: DateTime<Utc>,
    settings: &SchedulerSettings,
    timezone: TimeZoneSpec,
) -> Result<ReviewOutcome, SchedulerError> {
    settings.validate()?;
    if state.model_version.trim().is_empty() {
        return Err(SchedulerError::ModelVersionMissing {
            side: "卡片状态"
        });
    }
    if state.model_version != settings.model_version {
        return Err(SchedulerError::ModelMismatch {
            state_version: state.model_version.clone(),
            settings_version: settings.model_version.clone(),
        });
    }
    validate_state_for_scheduling(state)?;
    let engine = FsrsEngine::from_settings(settings)?;

    let (current_memory, elapsed_days) = if state.phase == Phase::New {
        (None, 0.0_f32)
    } else {
        let memory = state
            .memory
            .ok_or_else(|| SchedulerError::InvalidState("已复习卡缺少记忆状态".to_string()))?;
        let last_reviewed_at = state.last_reviewed_at.ok_or_else(|| {
            SchedulerError::InvalidState("已复习卡缺少 last_reviewed_at".to_string())
        })?;
        (Some(memory), elapsed_days_f32(Some(last_reviewed_at), now))
    };

    let next = engine.next_states(
        current_memory,
        settings.desired_retention as f32,
        elapsed_days,
    )?;
    let day_key = review_day_key(now, settings.day_cutoff_hour, timezone)?;

    let branches = [
        (Rating::Again, next.again),
        (Rating::Hard, next.hard),
        (Rating::Good, next.good),
        (Rating::Easy, next.easy),
    ];

    let mut previews = Vec::with_capacity(4);
    for (branch_rating, item) in branches {
        let is_again = branch_rating == Rating::Again;
        let due = compute_due_at(now, item.interval, is_again, settings, timezone)?;
        let (phase_after, _) = transition_phase(state.phase, branch_rating);
        let label = interval_label(
            due.effective_interval_days,
            is_again,
            settings.again_delay_minutes,
        );
        previews.push(RatingPreview {
            rating: branch_rating,
            label: branch_rating.label(),
            phase_after,
            memory: MemoryState::from_fsrs(item.memory),
            fsrs_interval_days: item.interval,
            interval_days: due.effective_interval_days,
            interval_label: label,
            due_at: due.due_at,
        });
    }
    let previews: [RatingPreview; 4] = previews
        .try_into()
        .map_err(|_| SchedulerError::InvalidState("四档预览数量异常".to_string()))?;

    let selected = &previews[rating.index()];
    let (phase_after, lapses_delta) = transition_phase(state.phase, rating);
    let reps = state
        .reps
        .checked_add(1)
        .ok_or_else(|| SchedulerError::InvalidState("reps 溢出".to_string()))?;
    let lapses = state
        .lapses
        .checked_add(lapses_delta)
        .ok_or_else(|| SchedulerError::InvalidState("lapses 溢出".to_string()))?;

    let new_state = ReviewCardState {
        phase: phase_after,
        due_at: Some(selected.due_at),
        last_reviewed_at: Some(now),
        memory: Some(selected.memory),
        interval_days: selected.interval_days,
        reps,
        lapses,
        model_version: settings.model_version.clone(),
    };
    let scheduled_days = new_state.interval_days;

    Ok(ReviewOutcome {
        rating,
        previews,
        new_state,
        elapsed_days,
        scheduled_days,
        day_key,
    })
}
