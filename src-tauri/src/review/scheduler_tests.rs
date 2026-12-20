use chrono::{DateTime, Duration, FixedOffset, Utc};

use super::scheduler::*;
use crate::models::review::ReviewSettingsRow;

fn fixed_offset(east_hours: i32) -> TimeZoneSpec {
    TimeZoneSpec::Fixed(FixedOffset::east_opt(east_hours * 3600).expect("合法固定偏移"))
}

fn utc(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .expect("合法 RFC 3339 时间")
        .with_timezone(&Utc)
}

fn default_settings() -> SchedulerSettings {
    SchedulerSettings::default()
}

fn assert_golden_branch(
    preview: &RatingPreview,
    stability_bits: u32,
    difficulty_bits: u32,
    stability_fast_bits: u32,
    interval_bits: u32,
) {
    assert_eq!(
        preview.memory.stability.to_bits(),
        stability_bits,
        "{} stability 位模式不一致",
        preview.label
    );
    assert_eq!(
        preview.memory.difficulty.to_bits(),
        difficulty_bits,
        "{} difficulty 位模式不一致",
        preview.label
    );
    assert_eq!(
        preview.memory.stability_fast.to_bits(),
        stability_fast_bits,
        "{} stability_fast 位模式不一致",
        preview.label
    );
    assert_eq!(
        preview.fsrs_interval_days.to_bits(),
        interval_bits,
        "{} interval 位模式不一致",
        preview.label
    );
}

fn assert_golden(outcome: &ReviewOutcome, expected: [(Rating, u32, u32, u32, u32); 4]) {
    for (index, (rating, stability, difficulty, stability_fast, interval)) in
        expected.into_iter().enumerate()
    {
        assert_eq!(outcome.previews[index].rating, rating);
        assert_golden_branch(
            &outcome.previews[index],
            stability,
            difficulty,
            stability_fast,
            interval,
        );
    }
}

fn fixture_a_good_state(now: DateTime<Utc>) -> ReviewCardState {
    let outcome = compute_review_outcome(
        &ReviewCardState::new(FSRS7_VERSION),
        Rating::Good,
        now,
        &default_settings(),
        fixed_offset(8),
    )
    .expect("计算夹具 A 失败");
    outcome.new_state
}

fn state_in_phase(phase: Phase, now: DateTime<Utc>, memory: MemoryState) -> ReviewCardState {
    match phase {
        Phase::New => ReviewCardState::new(FSRS7_VERSION),
        _ => ReviewCardState {
            phase,
            due_at: Some(now - Duration::hours(1)),
            last_reviewed_at: Some(now - Duration::days(1)),
            memory: Some(memory),
            interval_days: 1.0,
            reps: 1,
            lapses: 0,
            model_version: FSRS7_VERSION.to_string(),
        },
    }
}

#[test]
fn golden_fixture_a_new_card_matches_t0_vectors() {
    let now = utc("2026-12-19T02:00:00Z");
    let settings = default_settings();
    let timezone = fixed_offset(8);
    let state = ReviewCardState::new(FSRS7_VERSION);
    let outcome =
        compute_review_outcome(&state, Rating::Good, now, &settings, timezone).expect("计算失败");

    assert_eq!(
        outcome.elapsed_days.to_bits(),
        0.0_f32.to_bits(),
        "新卡 elapsed_days 必须为 0.0"
    );
    assert_eq!(outcome.day_key, "2026-12-19");
    assert_eq!(outcome.scheduled_days, 5.0);
    assert_eq!(outcome.new_state.phase, Phase::Review);
    assert_eq!(outcome.new_state.reps, 1);
    assert_eq!(outcome.new_state.lapses, 0);

    assert_golden(
        &outcome,
        [
            (
                Rating::Again,
                0x3de21965,
                0x40c5652c,
                0x3db4e11e,
                0x38208a24,
            ),
            (Rating::Hard, 0x400f53f8, 0x40a85c64, 0x3fe55327, 0x3f18f320),
            (Rating::Good, 0x407b03b0, 0x4061f763, 0x4048cfc0, 0x4098e31f),
            (Rating::Easy, 0x413c8bac, 0x3f800000, 0x4116d623, 0x42577a42),
        ],
    );

    let again = outcome.preview_for(Rating::Again);
    assert_eq!(again.phase_after, Phase::Learning);
    assert_eq!(again.interval_days, 10.0 / 1440.0);
    assert_eq!(again.interval_label, "10 分钟后");
    assert_eq!(again.due_at, now + Duration::minutes(10));

    let hard = outcome.preview_for(Rating::Hard);
    assert_eq!(hard.phase_after, Phase::Review);
    assert_eq!(hard.interval_days, hard.fsrs_interval_days as f64);
    assert_eq!(hard.interval_label, "14 小时后");
    let hard_nanos = ((hard.interval_days * 86_400.0) * 1_000_000_000.0).round() as i64;
    assert_eq!(hard.due_at, now + Duration::nanoseconds(hard_nanos));

    let good = outcome.preview_for(Rating::Good);
    assert_eq!(good.phase_after, Phase::Review);
    assert_eq!(good.interval_days, 5.0);
    assert_eq!(good.interval_label, "5 天");
    assert_eq!(good.due_at, utc("2026-12-23T20:00:00Z"));

    let easy = outcome.preview_for(Rating::Easy);
    assert_eq!(easy.phase_after, Phase::Review);
    assert_eq!(easy.interval_days, 54.0);
    assert_eq!(easy.interval_label, "54 天");
    assert_eq!(easy.due_at, utc("2027-02-10T20:00:00Z"));

    assert_eq!(outcome.new_state.due_at, Some(good.due_at));
    assert_eq!(outcome.new_state.memory, Some(good.memory));
    assert_eq!(outcome.new_state.interval_days, 5.0);
}

#[test]
fn golden_fixture_b_second_review_matches_t0_vectors() {
    let first_now = utc("2026-12-19T02:00:00Z");
    let state = fixture_a_good_state(first_now);
    let now = first_now + Duration::days(5);
    let settings = default_settings();
    let timezone = fixed_offset(8);
    let outcome =
        compute_review_outcome(&state, Rating::Good, now, &settings, timezone).expect("计算失败");

    assert_eq!(outcome.elapsed_days.to_bits(), 0x40a00000);
    assert_eq!(outcome.day_key, "2026-12-24");

    assert_golden(
        &outcome,
        [
            (
                Rating::Again,
                0x3f9c6922,
                0x410ba4f5,
                0x3e87e534,
                0x3aaa6563,
            ),
            (Rating::Hard, 0x4107d27f, 0x40c3be48, 0x42db92a8, 0x4105720f),
            (Rating::Good, 0x4130f586, 0x405fda99, 0x4330366c, 0x41d44970),
            (Rating::Easy, 0x4130f586, 0x3f800000, 0x433f40b8, 0x425624f8),
        ],
    );

    let again = outcome.preview_for(Rating::Again);
    assert_eq!(again.phase_after, Phase::Relearning);
    assert_eq!(again.interval_days, 10.0 / 1440.0);
    assert_eq!(again.interval_label, "10 分钟后");
    assert_eq!(again.due_at, now + Duration::minutes(10));
    assert_eq!(outcome.new_state.phase, Phase::Review);
    assert_eq!(outcome.new_state.lapses, 0);
    assert_eq!(outcome.new_state.reps, 2);

    let hard = outcome.preview_for(Rating::Hard);
    assert_eq!(hard.phase_after, Phase::Review);
    assert_eq!(hard.interval_days, 8.0);
    assert_eq!(hard.interval_label, "8 天");

    let good = outcome.preview_for(Rating::Good);
    assert_eq!(good.phase_after, Phase::Review);
    assert_eq!(good.interval_days, 27.0);
    assert_eq!(good.interval_label, "27 天");
    assert_eq!(outcome.new_state.interval_days, 27.0);

    let easy = outcome.preview_for(Rating::Easy);
    assert_eq!(easy.phase_after, Phase::Review);
    assert_eq!(easy.interval_days, 54.0);
    assert_eq!(easy.interval_label, "54 天");

    let again_outcome =
        compute_review_outcome(&state, Rating::Again, now, &settings, timezone).expect("计算失败");
    assert_eq!(again_outcome.new_state.phase, Phase::Relearning);
    assert_eq!(again_outcome.new_state.lapses, state.lapses + 1);
    assert_eq!(again_outcome.new_state.interval_days, 10.0 / 1440.0);
    assert_eq!(
        again_outcome.new_state.memory,
        Some(again_outcome.preview_for(Rating::Again).memory)
    );
    assert_eq!(
        again_outcome.new_state.due_at,
        Some(now + Duration::minutes(10))
    );
}

#[test]
fn golden_fixture_c_same_day_recovery_matches_t0_vectors() {
    let first_now = utc("2026-12-19T02:00:00Z");
    let state = fixture_a_good_state(first_now);
    let now = first_now + Duration::seconds(600);
    let settings = default_settings();
    let timezone = fixed_offset(8);
    let outcome =
        compute_review_outcome(&state, Rating::Good, now, &settings, timezone).expect("计算失败");

    assert_eq!(outcome.elapsed_days.to_bits(), 0x3be38e39);
    assert_eq!(
        outcome.elapsed_days.to_bits(),
        ((600.0_f64 / 86_400.0) as f32).to_bits()
    );
    assert_golden(
        &outcome,
        [
            (
                Rating::Again,
                0x3f932210,
                0x4111ef9e,
                0x3e000a8c,
                0x39e3cb79,
            ),
            (Rating::Hard, 0x40a1bba2, 0x40c3be48, 0x41a88e24, 0x404fd665),
            (Rating::Good, 0x40b620ab, 0x405fda99, 0x4200f3e4, 0x41212484),
            (Rating::Easy, 0x40b620ab, 0x3f800000, 0x420b116a, 0x41b0f574),
        ],
    );

    let again = outcome.preview_for(Rating::Again);
    assert_eq!(again.due_at, now + Duration::minutes(10));
    assert_eq!(again.interval_days, 10.0 / 1440.0);
}

#[test]
fn golden_supplementary_elapsed_one_day_matches_t0_vectors() {
    let first_now = utc("2026-12-19T02:00:00Z");
    let state = fixture_a_good_state(first_now);
    let now = first_now + Duration::days(1);
    let outcome = compute_review_outcome(
        &state,
        Rating::Good,
        now,
        &default_settings(),
        fixed_offset(8),
    )
    .expect("计算失败");

    assert_eq!(outcome.elapsed_days.to_bits(), 0x3f800000);
    assert_golden(
        &outcome,
        [
            (
                Rating::Again,
                0x3f978ada,
                0x410ee5d5,
                0x3e70d3d1,
                0x3a7d2b49,
            ),
            (Rating::Hard, 0x40d562ca, 0x40c3be48, 0x42a9bb3a, 0x40b9e215),
            (Rating::Good, 0x41036e27, 0x405fda99, 0x4307c51b, 0x41900981),
            (Rating::Easy, 0x41036e27, 0x3f800000, 0x43134bb2, 0x42148ef4),
        ],
    );
}

#[test]
fn state_machine_covers_all_transition_rows() {
    let now = utc("2026-12-19T02:00:00Z");
    let settings = default_settings();
    let timezone = fixed_offset(8);
    let memory = fixture_a_good_state(now).memory.expect("夹具记忆状态");

    for phase in [
        Phase::New,
        Phase::Learning,
        Phase::Relearning,
        Phase::Review,
    ] {
        let state = state_in_phase(phase, now, memory);
        for rating in Rating::ALL {
            let outcome = compute_review_outcome(&state, rating, now, &settings, timezone)
                .expect("状态迁移计算失败");
            let expected_phase = match (phase, rating) {
                (Phase::New, Rating::Again) => Phase::Learning,
                (Phase::New, _) => Phase::Review,
                (Phase::Learning, Rating::Again) => Phase::Learning,
                (Phase::Learning, _) => Phase::Review,
                (Phase::Relearning, Rating::Again) => Phase::Relearning,
                (Phase::Relearning, _) => Phase::Review,
                (Phase::Review, Rating::Again) => Phase::Relearning,
                (Phase::Review, _) => Phase::Review,
            };
            let expected_lapses =
                state.lapses + i64::from(phase == Phase::Review && rating == Rating::Again);

            assert_eq!(
                outcome.new_state.phase, expected_phase,
                "{phase:?} + {rating:?} 阶段迁移错误"
            );
            assert_eq!(
                outcome.new_state.phase,
                outcome.preview_for(rating).phase_after
            );
            assert_eq!(outcome.new_state.reps, state.reps + 1);
            assert_eq!(outcome.new_state.lapses, expected_lapses);
            assert_eq!(outcome.new_state.last_reviewed_at, Some(now));
            assert_eq!(outcome.new_state.model_version, FSRS7_VERSION);
            assert_ne!(outcome.new_state.phase, Phase::New);
            assert_eq!(
                outcome.new_state.due_at,
                Some(outcome.preview_for(rating).due_at)
            );
            assert_eq!(
                outcome.new_state.interval_days,
                outcome.preview_for(rating).interval_days
            );
            assert_eq!(
                outcome.new_state.memory,
                Some(outcome.preview_for(rating).memory)
            );
            assert_eq!(outcome.scheduled_days, outcome.new_state.interval_days);

            for preview in &outcome.previews {
                let expected_preview_phase = match (phase, preview.rating) {
                    (Phase::New, Rating::Again) => Phase::Learning,
                    (Phase::New, _) => Phase::Review,
                    (Phase::Learning, Rating::Again) => Phase::Learning,
                    (Phase::Learning, _) => Phase::Review,
                    (Phase::Relearning, Rating::Again) => Phase::Relearning,
                    (Phase::Relearning, _) => Phase::Review,
                    (Phase::Review, Rating::Again) => Phase::Relearning,
                    (Phase::Review, _) => Phase::Review,
                };
                assert_eq!(preview.phase_after, expected_preview_phase);
            }
        }
    }
}

#[test]
fn again_override_applies_to_every_phase_and_ignores_max_interval() {
    let now = utc("2026-12-19T02:00:00Z");
    let timezone = fixed_offset(8);
    let memory = fixture_a_good_state(now).memory.expect("夹具记忆状态");

    for delay in [1_i64, 10, 180] {
        let mut settings = default_settings();
        settings.again_delay_minutes = delay;
        settings.max_interval_days = 1;
        for phase in [
            Phase::New,
            Phase::Learning,
            Phase::Relearning,
            Phase::Review,
        ] {
            let state = state_in_phase(phase, now, memory);
            let outcome = compute_review_outcome(&state, Rating::Again, now, &settings, timezone)
                .expect("Again 计算失败");
            let expected_interval = delay as f64 / 1440.0;
            let expected_due = now + Duration::minutes(delay);
            let preview = outcome.preview_for(Rating::Again);

            assert_eq!(outcome.new_state.due_at, Some(expected_due));
            assert_eq!(outcome.new_state.interval_days, expected_interval);
            assert_eq!(outcome.scheduled_days, expected_interval);
            assert_eq!(preview.due_at, expected_due);
            assert_eq!(preview.interval_days, expected_interval);
            assert_eq!(preview.interval_label, format!("{delay} 分钟后"));
            assert!(
                preview.fsrs_interval_days > 0.0 && preview.fsrs_interval_days < 1.0,
                "Again 仍应保留 FSRS 原始短间隔用于记忆状态"
            );
        }
    }
}

#[test]
fn hard_success_never_counts_as_lapse() {
    let now = utc("2026-12-19T02:00:00Z");
    let timezone = fixed_offset(8);
    let memory = fixture_a_good_state(now).memory.expect("夹具记忆状态");
    let mut review_state = state_in_phase(Phase::Review, now, memory);
    review_state.lapses = 3;
    review_state.reps = 7;
    let settings = default_settings();

    for rating in [Rating::Hard, Rating::Good, Rating::Easy] {
        let outcome = compute_review_outcome(&review_state, rating, now, &settings, timezone)
            .expect("成功评分计算失败");
        assert_eq!(outcome.new_state.phase, Phase::Review);
        assert_eq!(outcome.new_state.lapses, 3, "{rating:?} 不应增加 lapses");
        assert_eq!(outcome.new_state.reps, 8);
    }

    let again_outcome =
        compute_review_outcome(&review_state, Rating::Again, now, &settings, timezone)
            .expect("Again 计算失败");
    assert_eq!(again_outcome.new_state.phase, Phase::Relearning);
    assert_eq!(again_outcome.new_state.lapses, 4);
    assert_eq!(again_outcome.new_state.reps, 8);

    let new_hard = compute_review_outcome(
        &ReviewCardState::new(FSRS7_VERSION),
        Rating::Hard,
        now,
        &settings,
        timezone,
    )
    .expect("新卡 Hard 计算失败");
    assert_eq!(new_hard.new_state.phase, Phase::Review);
    assert_eq!(new_hard.new_state.lapses, 0);
}

#[test]
fn clock_rollback_clamps_elapsed_days_to_zero() {
    let now = utc("2026-12-19T02:00:00Z");
    assert_eq!(elapsed_days_f32(None, now).to_bits(), 0.0_f32.to_bits());
    assert_eq!(
        elapsed_days_f32(Some(now - Duration::seconds(600)), now).to_bits(),
        0x3be38e39
    );
    assert_eq!(
        elapsed_days_f32(Some(now + Duration::days(2)), now).to_bits(),
        0.0_f32.to_bits()
    );

    let memory = fixture_a_good_state(now).memory.expect("夹具记忆状态");
    let mut rolled_back = state_in_phase(Phase::Review, now, memory);
    rolled_back.last_reviewed_at = Some(now + Duration::hours(5));
    let mut at_now = rolled_back.clone();
    at_now.last_reviewed_at = Some(now);

    let settings = default_settings();
    let timezone = fixed_offset(8);
    let rolled_outcome =
        compute_review_outcome(&rolled_back, Rating::Good, now, &settings, timezone)
            .expect("时钟回拨计算失败");
    let now_outcome = compute_review_outcome(&at_now, Rating::Good, now, &settings, timezone)
        .expect("正常计算失败");

    assert_eq!(rolled_outcome.elapsed_days.to_bits(), 0.0_f32.to_bits());
    assert_eq!(rolled_outcome.new_state, now_outcome.new_state);
    assert_eq!(rolled_outcome.previews.len(), 4);
}

#[test]
fn elapsed_days_uses_second_precision_and_fractional_days() {
    let now = utc("2026-12-19T02:00:00Z");
    assert_eq!(
        elapsed_days_f32(Some(now - Duration::seconds(600)), now).to_bits(),
        0x3be38e39
    );
    assert_eq!(
        elapsed_days_f32(Some(now - Duration::seconds(10)), now).to_bits(),
        ((10.0_f64 / 86_400.0) as f32).to_bits()
    );
    assert_eq!(
        elapsed_days_f32(Some(now - Duration::seconds(86_400)), now).to_bits(),
        0x3f800000
    );
    assert_eq!(
        elapsed_days_f32(Some(now - Duration::milliseconds(600)), now).to_bits(),
        0.0_f32.to_bits(),
        "毫秒级差异按秒截断"
    );
}

#[test]
fn retention_boundaries_and_invalid_values_are_validated() {
    let now = utc("2026-12-19T02:00:00Z");
    let timezone = fixed_offset(8);
    let state = ReviewCardState::new(FSRS7_VERSION);

    for retention in [0.70_f64, 0.90, 0.97] {
        let mut settings = default_settings();
        settings.desired_retention = retention;
        let outcome = compute_review_outcome(&state, Rating::Good, now, &settings, timezone)
            .unwrap_or_else(|error| panic!("保留率 {retention} 应合法：{error}"));
        assert_eq!(outcome.day_key, "2026-12-19");
    }

    for retention in [
        0.699_999_f64,
        0.970_001,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        let mut settings = default_settings();
        settings.desired_retention = retention;
        let error = compute_review_outcome(&state, Rating::Good, now, &settings, timezone)
            .expect_err("非法保留率必须失败");
        assert_eq!(error.code(), "REVIEW_SETTINGS_INVALID");
        assert!(matches!(
            error,
            SchedulerError::InvalidSettings {
                field: "desired_retention",
                ..
            }
        ));
    }

    let invalid_cases: [(&str, Box<dyn Fn(&mut SchedulerSettings)>); 5] = [
        ("day_cutoff_hour", Box::new(|s| s.day_cutoff_hour = -1)),
        ("day_cutoff_hour", Box::new(|s| s.day_cutoff_hour = 24)),
        (
            "again_delay_minutes",
            Box::new(|s| s.again_delay_minutes = 0),
        ),
        (
            "again_delay_minutes",
            Box::new(|s| s.again_delay_minutes = 181),
        ),
        ("max_interval_days", Box::new(|s| s.max_interval_days = 0)),
    ];
    for (field, mutate) in invalid_cases {
        let mut settings = default_settings();
        mutate(&mut settings);
        let error = compute_review_outcome(&state, Rating::Good, now, &settings, timezone)
            .expect_err("非法设置必须失败");
        assert_eq!(error.code(), "REVIEW_SETTINGS_INVALID");
        match error {
            SchedulerError::InvalidSettings { field: actual, .. } => assert_eq!(actual, field),
            other => panic!("错误类型不符：{other:?}"),
        }
    }

    for invalid_rating in [0_i64, 5, -1] {
        let error = Rating::from_i64(invalid_rating).expect_err("非法评分必须失败");
        assert_eq!(error.code(), "REVIEW_INVALID_RATING");
    }
    for rating in [1_i64, 2, 3, 4] {
        assert_eq!(Rating::from_i64(rating).expect("合法评分").value(), rating);
    }
}

#[test]
fn short_interval_due_at_preserves_precise_instant() {
    let now = utc("2026-12-19T02:00:00Z");
    let settings = default_settings();
    let timezone = fixed_offset(8);

    for interval in [0.25_f32, 0.000_694_444_4, 0.5] {
        let due =
            compute_due_at(now, interval, false, &settings, timezone).expect("短间隔计算失败");
        let nanos = ((interval as f64 * 86_400.0) * 1_000_000_000.0).round() as i64;
        assert_eq!(due.due_at, now + Duration::nanoseconds(nanos));
        assert_eq!(due.effective_interval_days, interval as f64);
    }

    let zero = compute_due_at(now, 0.0, false, &settings, timezone).expect("零间隔计算失败");
    assert_eq!(zero.due_at, now);
    assert_eq!(zero.effective_interval_days, 0.0);

    let negative = compute_due_at(now, -0.5, false, &settings, timezone).expect("负间隔应截断为 0");
    assert_eq!(negative.due_at, now);
    assert_eq!(negative.effective_interval_days, 0.0);

    let nan_error =
        compute_due_at(now, f32::NAN, false, &settings, timezone).expect_err("NaN 间隔必须失败");
    assert!(matches!(nan_error, SchedulerError::InvalidInterval(_)));
}

#[test]
fn day_interval_rounds_aligns_to_cutoff_and_clamps_max_interval() {
    let now = utc("2026-12-19T02:00:00Z"); // 本地 +08:00 10:00
    let timezone = fixed_offset(8);
    let mut settings = default_settings();

    let one_day = compute_due_at(now, 1.0, false, &settings, timezone).expect("1 天计算失败");
    assert_eq!(one_day.effective_interval_days, 1.0);
    assert_eq!(one_day.due_at, utc("2026-12-19T20:00:00Z"));

    for (interval, expected_days, expected_utc) in [
        (1.2_f32, 1.0_f64, "2026-12-19T20:00:00Z"),
        (1.49, 1.0, "2026-12-19T20:00:00Z"),
        (1.5, 2.0, "2026-12-20T20:00:00Z"),
        (2.5, 3.0, "2026-12-21T20:00:00Z"),
    ] {
        let due = compute_due_at(now, interval, false, &settings, timezone)
            .unwrap_or_else(|error| panic!("间隔 {interval} 计算失败：{error}"));
        assert_eq!(due.effective_interval_days, expected_days);
        assert_eq!(due.due_at, utc(expected_utc));
        assert_eq!(
            interval_label(
                due.effective_interval_days,
                false,
                settings.again_delay_minutes
            ),
            format!("{} 天", expected_days as i64)
        );
    }

    settings.max_interval_days = 10;
    let clamped =
        compute_due_at(now, 53.869_392, false, &settings, timezone).expect("上限截断计算失败");
    assert_eq!(clamped.effective_interval_days, 10.0);
    assert_eq!(clamped.due_at, utc("2026-12-28T20:00:00Z"));
    assert_eq!(
        interval_label(
            clamped.effective_interval_days,
            false,
            settings.again_delay_minutes
        ),
        "10 天"
    );

    settings.max_interval_days = 2;
    let clamped_from_short =
        compute_due_at(now, 4.7, false, &settings, timezone).expect("上限截断计算失败");
    assert_eq!(clamped_from_short.effective_interval_days, 2.0);
    assert_eq!(clamped_from_short.due_at, utc("2026-12-20T20:00:00Z"));

    settings.max_interval_days = 1;
    let clamped_to_one_day =
        compute_due_at(now, 1.5, false, &settings, timezone).expect("上限截断到 1 天计算失败");
    assert_eq!(clamped_to_one_day.effective_interval_days, 1.0);
    assert_eq!(clamped_to_one_day.due_at, utc("2026-12-19T20:00:00Z"));

    let below_one_not_raised =
        compute_due_at(now, 0.8, false, &settings, timezone).expect("低于 1 天不应被抬高");
    assert_eq!(below_one_not_raised.effective_interval_days, 0.8_f32 as f64);
    let expected_nanos = (((0.8_f32 as f64) * 86_400.0) * 1_000_000_000.0).round() as i64;
    assert_eq!(
        below_one_not_raised.due_at,
        now + Duration::nanoseconds(expected_nanos)
    );
}

#[test]
fn cutoff_boundary_month_year_rollovers_are_aligned() {
    let timezone = fixed_offset(8);

    let before_cutoff = utc("2026-12-18T19:59:00Z"); // 本地 2026-12-19 03:59
    let at_cutoff = utc("2026-12-18T20:00:00Z"); // 本地 2026-12-19 04:00
    assert_eq!(
        review_day_key(before_cutoff, 4, timezone).expect("日 key 计算失败"),
        "2026-12-18"
    );
    assert_eq!(
        review_day_key(at_cutoff, 4, timezone).expect("日 key 计算失败"),
        "2026-12-19"
    );
    assert_eq!(
        next_reset_at(before_cutoff, 4, timezone).expect("重置时间计算失败"),
        utc("2026-12-18T20:00:00Z")
    );
    assert_eq!(
        next_reset_at(at_cutoff, 4, timezone).expect("重置时间计算失败"),
        utc("2026-12-19T20:00:00Z")
    );

    let settings = default_settings();
    let due_before =
        compute_due_at(before_cutoff, 1.0, false, &settings, timezone).expect("日界线前计算失败");
    assert_eq!(due_before.due_at, utc("2026-12-18T20:00:00Z"));
    let due_at =
        compute_due_at(at_cutoff, 1.0, false, &settings, timezone).expect("日界线时计算失败");
    assert_eq!(due_at.due_at, utc("2026-12-19T20:00:00Z"));

    let end_of_month = utc("2026-01-31T15:00:00Z"); // 本地 2026-01-31 23:00
    assert_eq!(
        review_day_key(end_of_month, 4, timezone).expect("日 key 计算失败"),
        "2026-01-31"
    );
    assert_eq!(
        compute_due_at(end_of_month, 1.0, false, &settings, timezone)
            .expect("跨月计算失败")
            .due_at,
        utc("2026-01-31T20:00:00Z")
    );

    let end_of_year = utc("2026-12-31T15:00:00Z"); // 本地 2026-12-31 23:00
    assert_eq!(
        review_day_key(end_of_year, 4, timezone).expect("日 key 计算失败"),
        "2026-12-31"
    );
    assert_eq!(
        compute_due_at(end_of_year, 1.0, false, &settings, timezone)
            .expect("跨年计算失败")
            .due_at,
        utc("2026-12-31T20:00:00Z")
    );

    let early_new_year = utc("2026-12-31T19:59:00Z"); // 本地 2027-01-01 03:59
    assert_eq!(
        review_day_key(early_new_year, 4, timezone).expect("日 key 计算失败"),
        "2026-12-31"
    );
    assert_eq!(
        compute_due_at(early_new_year, 1.0, false, &settings, timezone)
            .expect("跨年日界线计算失败")
            .due_at,
        utc("2026-12-31T20:00:00Z")
    );
}

#[test]
fn fixed_offset_dst_fixture_switches_local_conversion() {
    let now = utc("2026-03-08T07:30:00Z");
    let before_switch = TimeZoneSpec::Fixed(FixedOffset::west_opt(5 * 3600).expect("偏移"));
    let after_switch = TimeZoneSpec::Fixed(FixedOffset::west_opt(4 * 3600).expect("偏移"));
    let settings = default_settings();

    assert_eq!(
        review_day_key(now, 4, before_switch).expect("日 key 计算失败"),
        "2026-03-07"
    );
    assert_eq!(
        review_day_key(now, 4, after_switch).expect("日 key 计算失败"),
        "2026-03-07"
    );

    let due_before =
        compute_due_at(now, 1.0, false, &settings, before_switch).expect("切换前到期计算失败");
    let due_after =
        compute_due_at(now, 1.0, false, &settings, after_switch).expect("切换后到期计算失败");
    assert_eq!(due_before.due_at, utc("2026-03-08T09:00:00Z"));
    assert_eq!(due_after.due_at, utc("2026-03-08T08:00:00Z"));
    assert_eq!(due_before.effective_interval_days, 1.0);
    assert_eq!(due_after.effective_interval_days, 1.0);

    let local_before = before_switch.local_datetime(now);
    let local_after = after_switch.local_datetime(now);
    assert_eq!(
        local_before.format("%Y-%m-%d %H:%M").to_string(),
        "2026-03-08 02:30"
    );
    assert_eq!(
        local_after.format("%Y-%m-%d %H:%M").to_string(),
        "2026-03-08 03:30"
    );
}

#[test]
fn interval_label_covers_all_branches_with_chinese_text() {
    assert_eq!(interval_label(10.0 / 1440.0, true, 10), "10 分钟后");
    assert_eq!(interval_label(0.0, true, 1), "1 分钟后");
    assert_eq!(interval_label(1.0, true, 180), "180 分钟后");

    assert_eq!(interval_label(0.0, false, 10), "约 1 分钟后");
    assert_eq!(interval_label(1.0 / 1440.0, false, 10), "约 1 分钟后");
    assert_eq!(interval_label(5.0 / 1440.0, false, 10), "约 5 分钟后");
    assert_eq!(interval_label(30.0 / 1440.0, false, 10), "约 30 分钟后");
    assert_eq!(interval_label(59.0 / 1440.0, false, 10), "约 59 分钟后");

    assert_eq!(interval_label(1.0 / 24.0, false, 10), "1 小时后");
    assert_eq!(interval_label(1.4 / 24.0, false, 10), "1 小时后");
    assert_eq!(interval_label(1.6 / 24.0, false, 10), "2 小时后");
    assert_eq!(interval_label(23.0 / 24.0, false, 10), "23 小时后");

    assert_eq!(interval_label(1.0, false, 10), "1 天");
    assert_eq!(interval_label(5.0, false, 10), "5 天");
    assert_eq!(interval_label(53.869_392, false, 10), "54 天");
}

#[test]
fn parameters_hash_is_stable_and_sensitive_to_params_and_version() {
    let engine = FsrsEngine::default_fsrs7().expect("默认引擎构造失败");
    let hash = engine.parameters_hash().to_string();
    assert_eq!(engine.model_version(), "fsrs-7");
    assert_eq!(engine.parameters().len(), FSRS7_PARAMETER_COUNT);
    assert_eq!(hash.len(), 64);
    assert!(hash.chars().all(|ch| ch.is_ascii_hexdigit()));
    assert_eq!(hash, compute_parameters_hash("fsrs-7", engine.parameters()));
    assert_eq!(
        FsrsEngine::default_fsrs7()
            .expect("默认引擎构造失败")
            .parameters_hash(),
        hash
    );
    assert_eq!(
        hash,
        "c961e18d99268aa00d55c4744ce65396f670709522e008d1fff6e6ed500d6cc2"
    );

    let default_params = engine.parameters().to_vec();
    let json_params = serde_json::to_string(&default_params).expect("序列化默认参数失败");
    let mut custom_settings = default_settings();
    custom_settings.fsrs_parameters = Some(json_params);
    let custom_engine = FsrsEngine::from_settings(&custom_settings).expect("默认 JSON 参数应合法");
    assert_eq!(custom_engine.parameters_hash(), hash);

    let mut changed_params = default_params.clone();
    changed_params[0] += 0.0001;
    let changed_hash = compute_parameters_hash("fsrs-7", &changed_params);
    assert_ne!(changed_hash, hash);

    let version_changed_hash = compute_parameters_hash("fsrs-6", &default_params);
    assert_ne!(version_changed_hash, hash);

    let mut changed_settings = default_settings();
    changed_settings.fsrs_parameters =
        Some(serde_json::to_string(&changed_params).expect("序列化修改参数失败"));
    let changed_engine = FsrsEngine::from_settings(&changed_settings).expect("修改参数应可构造");
    assert_ne!(changed_engine.parameters_hash(), hash);
}

#[test]
fn custom_parameters_and_fsrs6_validation_entry_behave_as_specified() {
    let now = utc("2026-12-19T02:00:00Z");
    let timezone = fixed_offset(8);
    let state = ReviewCardState::new(FSRS7_VERSION);
    let default_outcome =
        compute_review_outcome(&state, Rating::Good, now, &default_settings(), timezone)
            .expect("默认参数计算失败");

    let default_json = serde_json::to_string(
        &FsrsEngine::default_fsrs7()
            .expect("默认引擎")
            .parameters()
            .to_vec(),
    )
    .expect("默认参数转 JSON");
    let mut settings = default_settings();
    settings.fsrs_parameters = Some(default_json);
    let json_outcome = compute_review_outcome(&state, Rating::Good, now, &settings, timezone)
        .expect("JSON 默认参数计算失败");
    assert_eq!(json_outcome, default_outcome);

    let invalid_json_cases = [
        "not json".to_string(),
        "[]".to_string(),
        serde_json::to_string(&vec![0.1_f64; 33]).expect("序列化"),
        serde_json::to_string(&vec![0.1_f64; 35]).expect("序列化"),
        r#"["0.1"]"#.to_string(),
        format!(
            "[{}, null]",
            (0..33).map(|_| "1.0").collect::<Vec<_>>().join(",")
        ),
        format!(
            "[{}, 1e40]",
            (0..33).map(|_| "1.0").collect::<Vec<_>>().join(",")
        ),
    ];
    for raw in invalid_json_cases {
        let mut settings = default_settings();
        settings.fsrs_parameters = Some(raw.clone());
        let error = FsrsEngine::from_settings(&settings).expect_err("非法参数必须失败");
        assert!(
            matches!(error, SchedulerError::InvalidParameters(_)),
            "输入 {raw} 错误类型不符：{error:?}"
        );
        assert_eq!(error.code(), "REVIEW_SETTINGS_INVALID");
    }

    let valid_fsrs6 = format!(
        "[{}]",
        (0..FSRS6_PARAMETER_COUNT)
            .map(|_| "0.0")
            .collect::<Vec<_>>()
            .join(",")
    );
    FsrsEngine::validate_fsrs6_parameters_json(&valid_fsrs6)
        .expect("fsrs-6 校验入口应接受 21 参数数组");
    let wrong_len = format!(
        "[{}]",
        (0..FSRS7_PARAMETER_COUNT)
            .map(|_| "0.0")
            .collect::<Vec<_>>()
            .join(",")
    );
    let error = FsrsEngine::validate_fsrs6_parameters_json(&wrong_len)
        .expect_err("fsrs-6 参数长度错误必须失败");
    assert!(matches!(error, SchedulerError::InvalidParameters(_)));

    let mut fsrs6_settings = default_settings();
    fsrs6_settings.model_version = FSRS6_VERSION.to_string();
    let mut fsrs6_state = ReviewCardState::new(FSRS6_VERSION);
    fsrs6_state.model_version = FSRS6_VERSION.to_string();
    let error = compute_review_outcome(&fsrs6_state, Rating::Good, now, &fsrs6_settings, timezone)
        .expect_err("v1 不得开启 fsrs-6 运算");
    assert_eq!(error.code(), "REVIEW_MODEL_MISMATCH");
    assert!(matches!(
        error,
        SchedulerError::UnsupportedModelVersion(ref version) if version == FSRS6_VERSION
    ));
}

#[test]
fn model_version_missing_or_mismatch_returns_clear_errors() {
    let now = utc("2026-12-19T02:00:00Z");
    let timezone = fixed_offset(8);
    let settings = default_settings();

    let mut missing_state_version = ReviewCardState::new("");
    missing_state_version.model_version.clear();
    let error = compute_review_outcome(
        &missing_state_version,
        Rating::Good,
        now,
        &settings,
        timezone,
    )
    .expect_err("卡片版本缺失必须失败");
    assert_eq!(error.code(), "REVIEW_MODEL_MISMATCH");
    assert!(matches!(
        error,
        SchedulerError::ModelVersionMissing {
            side: "卡片状态"
        }
    ));
    assert!(error.message().contains("缺少模型版本"));
    assert!(error.to_string().starts_with("REVIEW_MODEL_MISMATCH: "));

    let mut missing_settings_version = default_settings();
    missing_settings_version.model_version.clear();
    let error = compute_review_outcome(
        &ReviewCardState::new(FSRS7_VERSION),
        Rating::Good,
        now,
        &missing_settings_version,
        timezone,
    )
    .expect_err("设置版本缺失必须失败");
    assert_eq!(error.code(), "REVIEW_MODEL_MISMATCH");
    assert!(matches!(
        error,
        SchedulerError::ModelVersionMissing {
            side: "复习设置"
        }
    ));

    let mut mismatched_state = ReviewCardState::new(FSRS6_VERSION);
    mismatched_state.model_version = FSRS6_VERSION.to_string();
    let error = compute_review_outcome(&mismatched_state, Rating::Good, now, &settings, timezone)
        .expect_err("版本不一致必须失败");
    assert_eq!(error.code(), "REVIEW_MODEL_MISMATCH");
    match &error {
        SchedulerError::ModelMismatch {
            state_version,
            settings_version,
        } => {
            assert_eq!(state_version, FSRS6_VERSION);
            assert_eq!(settings_version, FSRS7_VERSION);
        }
        other => panic!("错误类型不符：{other:?}"),
    }
    assert!(error.message().contains(FSRS6_VERSION));
    assert!(error.message().contains(FSRS7_VERSION));

    let mut unknown_settings = default_settings();
    unknown_settings.model_version = "fsrs-8".to_string();
    let mut unknown_state = ReviewCardState::new("fsrs-8");
    unknown_state.model_version = "fsrs-8".to_string();
    let error = compute_review_outcome(
        &unknown_state,
        Rating::Good,
        now,
        &unknown_settings,
        timezone,
    )
    .expect_err("未知版本必须失败");
    assert_eq!(error.code(), "REVIEW_MODEL_MISMATCH");
    assert!(matches!(error, SchedulerError::UnsupportedModelVersion(_)));
}

#[test]
fn state_row_and_memory_state_roundtrip_bidirectionally() {
    let now = utc("2026-12-19T02:00:00Z");
    let timezone = fixed_offset(8);
    let outcome = compute_review_outcome(
        &ReviewCardState::new(FSRS7_VERSION),
        Rating::Good,
        now,
        &default_settings(),
        timezone,
    )
    .expect("计算失败");
    let new_state = outcome.new_state.clone();
    let memory = new_state.memory.expect("新状态应包含记忆状态");

    let row = new_state.to_state_row("card-1", now + Duration::seconds(30));
    assert_eq!(row.card_id, "card-1");
    assert_eq!(row.phase, "review");
    assert_eq!(
        row.due_at,
        Some(outcome.preview_for(Rating::Good).due_at.to_rfc3339())
    );
    assert_eq!(row.last_reviewed_at, Some(now.to_rfc3339()));
    assert_eq!(row.stability, Some(memory.stability as f64));
    assert_eq!(row.stability_fast, Some(memory.stability_fast as f64));
    assert_eq!(row.difficulty, Some(memory.difficulty as f64));
    assert_eq!(row.interval_days, 5.0);
    assert_eq!(row.reps, 1);
    assert_eq!(row.lapses, 0);
    assert_eq!(row.model_version, FSRS7_VERSION);
    assert_eq!(row.updated_at, (now + Duration::seconds(30)).to_rfc3339());

    let parsed = ReviewCardState::from_state_row(&row).expect("状态行解析失败");
    assert_eq!(parsed, new_state);
    assert_eq!(
        MemoryState::from_state_row(&row).expect("记忆映射失败"),
        Some(memory)
    );

    let mut mutated = row.clone();
    let another_memory = MemoryState::new(4.5, 3.25, 2.0);
    another_memory.apply_to_state_row(&mut mutated);
    assert_eq!(
        MemoryState::from_state_row(&mutated).expect("记忆映射失败"),
        Some(another_memory)
    );
    let (stability, stability_fast, difficulty) = another_memory.to_columns();
    assert_eq!(mutated.stability, Some(stability));
    assert_eq!(mutated.stability_fast, Some(stability_fast));
    assert_eq!(mutated.difficulty, Some(difficulty));

    MemoryState::clear_state_row(&mut mutated);
    assert_eq!(
        MemoryState::from_state_row(&mutated).expect("空记忆映射失败"),
        None
    );

    let applied = new_state.clone();
    let mut blank_row = ReviewCardState::new(FSRS7_VERSION).to_state_row("card-2", now);
    applied.apply_to_state_row(&mut blank_row, now + Duration::seconds(5));
    let expected_row = applied.to_state_row("card-2", now + Duration::seconds(5));
    assert_eq!(blank_row, expected_row);

    let new_row = ReviewCardState::new(FSRS7_VERSION).to_state_row("card-new", now);
    assert_eq!(new_row.phase, "new");
    assert_eq!(new_row.due_at, None);
    assert_eq!(new_row.last_reviewed_at, None);
    assert_eq!(new_row.stability, None);
    assert_eq!(new_row.stability_fast, None);
    assert_eq!(new_row.difficulty, None);
    assert_eq!(new_row.interval_days, 0.0);
    assert_eq!(new_row.reps, 0);
    assert_eq!(new_row.lapses, 0);
    let parsed_new = ReviewCardState::from_state_row(&new_row).expect("new 状态行解析失败");
    assert_eq!(parsed_new, ReviewCardState::new(FSRS7_VERSION));

    assert!(matches!(
        MemoryState::from_columns(Some(1.0), None, Some(2.0)),
        Err(SchedulerError::InvalidState(_))
    ));
    assert!(matches!(
        MemoryState::from_columns(Some(0.0), Some(1.0), Some(2.0)),
        Err(SchedulerError::InvalidState(_))
    ));
    assert!(matches!(
        MemoryState::from_columns(Some(1.0), Some(1.0), Some(11.0)),
        Err(SchedulerError::InvalidState(_))
    ));

    let mut bad_time_row = row.clone();
    bad_time_row.due_at = Some("not-a-time".to_string());
    assert!(matches!(
        ReviewCardState::from_state_row(&bad_time_row),
        Err(SchedulerError::InvalidState(_))
    ));
    let mut bad_phase_row = row.clone();
    bad_phase_row.phase = "unknown".to_string();
    assert!(matches!(
        ReviewCardState::from_state_row(&bad_phase_row),
        Err(SchedulerError::InvalidState(_))
    ));
    let mut negative_lapses = row.clone();
    negative_lapses.lapses = -1;
    assert!(matches!(
        ReviewCardState::from_state_row(&negative_lapses),
        Err(SchedulerError::InvalidState(_))
    ));

    let settings_row = ReviewSettingsRow {
        id: 1,
        desired_retention: 0.85,
        daily_new_limit: 20,
        daily_review_limit: 200,
        day_cutoff_hour: 5,
        again_delay_minutes: 15,
        max_interval_days: 100,
        model_version: FSRS7_VERSION.to_string(),
        fsrs_parameters: Some("[0.1]".to_string()),
        updated_at: now.to_rfc3339(),
    };
    let converted = SchedulerSettings::from(&settings_row);
    assert_eq!(converted.desired_retention, 0.85);
    assert_eq!(converted.day_cutoff_hour, 5);
    assert_eq!(converted.again_delay_minutes, 15);
    assert_eq!(converted.max_interval_days, 100);
    assert_eq!(converted.model_version, FSRS7_VERSION);
    assert_eq!(converted.fsrs_parameters, Some("[0.1]".to_string()));
}

#[test]
fn preview_and_submit_share_outcome_without_side_effects() {
    let now = utc("2026-12-19T02:00:00Z");
    let timezone = fixed_offset(8);
    let memory = fixture_a_good_state(now).memory.expect("夹具记忆状态");
    let state = state_in_phase(Phase::Review, now, memory);
    let original = state.clone();
    let settings = default_settings();

    let first =
        compute_review_outcome(&state, Rating::Easy, now, &settings, timezone).expect("计算失败");
    let second =
        compute_review_outcome(&state, Rating::Easy, now, &settings, timezone).expect("计算失败");
    assert_eq!(first, second);
    assert_eq!(state, original);

    assert_eq!(
        first
            .previews
            .iter()
            .map(|preview| preview.rating)
            .collect::<Vec<_>>(),
        Rating::ALL.to_vec()
    );
    for rating in Rating::ALL {
        let outcome =
            compute_review_outcome(&state, rating, now, &settings, timezone).expect("计算失败");
        let preview = outcome.preview_for(rating);
        assert_eq!(outcome.rating, rating);
        assert_eq!(outcome.new_state.phase, preview.phase_after);
        assert_eq!(outcome.new_state.due_at, Some(preview.due_at));
        assert_eq!(outcome.new_state.interval_days, preview.interval_days);
        assert_eq!(outcome.scheduled_days, preview.interval_days);
        assert_eq!(outcome.new_state.memory, Some(preview.memory));
        assert_eq!(preview.label, rating.label());
        assert_eq!(outcome.day_key, "2026-12-19");
    }
    assert_eq!(first.new_state.phase, Phase::Review);
    assert_eq!(first.new_state.lapses, 0);
}
