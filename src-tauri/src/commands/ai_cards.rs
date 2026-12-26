//! AI 选文制卡命令层：提案查询、应用、拒绝与撤销（D3 / §4.4.6–7 / §6.2）。
//!
//! Tauri 命令只负责参数转发、获取连接 / 服务；核心逻辑拆为 `*_in_conn`
//! 便于离线测试。应用 / 撤销均在单事务内复核状态与哈希，提交后触发索引钩子。

use std::collections::{BTreeMap, HashSet};

use chrono::Utc;
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use tauri::{AppHandle, Manager};

use crate::assistant::card_generation::CardGenerationService;
use crate::commands::note::{
    SaveNotePayload, find_note, save_note_with_summary_in_transaction,
};
use crate::db::{db_error, get_connection};
use crate::models::ai_cards::{
    AiCardApplyResultRecord, AiCardCandidateRecord, AiCardProposalView, AiCardSelectionInput,
    AiCardUndoRecord, ApplyAiCardProposalResult, StartAiCardGenerationInput,
    StartAiCardGenerationResult, UndoAiCardProposalResult,
};
use crate::models::notes::{HistoryPolicy, NoteVersionSource};
use crate::rag::hooks;
use crate::rag::indexer::IndexService;
use crate::review::ai_cards::{
    AI_CARD_PROPOSAL_CONFLICT, AI_CARD_PROPOSAL_NOT_FOUND, AI_CARD_PROPOSAL_STATE,
    AI_CARD_UNDO_CONFLICT, ProposalRow, ValidatedCandidate, build_insertion_content,
    expire_proposal_if_stale, get_proposal_row, parse_candidates_document,
    proposal_view_from_row, validate_candidate_input,
};
use crate::review::history::compute_content_hash;
use crate::review::trash::{ensure_note_active, format_utc};

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn selection_invalid(detail: impl AsRef<str>) -> String {
    format!(
        "AI_CARD_SELECTION_INVALID: 候选卡片校验失败：{}",
        detail.as_ref()
    )
}

fn proposal_not_found() -> String {
    AI_CARD_PROPOSAL_NOT_FOUND.to_string()
}

fn proposal_state_error() -> String {
    AI_CARD_PROPOSAL_STATE.to_string()
}

fn load_proposal_or_not_found(conn: &Connection, proposal_id: &str) -> Result<ProposalRow, String> {
    let id = proposal_id.trim();
    if id.is_empty() {
        return Err(proposal_not_found());
    }
    get_proposal_row(conn, id)?.ok_or_else(proposal_not_found)
}

/// `get_ai_card_proposal` 核心：读取视图，并对超过 24h 的 pending 提案惰性过期。
pub fn get_ai_card_proposal_in_conn(
    conn: &Connection,
    proposal_id: &str,
) -> Result<AiCardProposalView, String> {
    let row = load_proposal_or_not_found(conn, proposal_id)?;
    let now = Utc::now();
    let row = if row.status == "pending" && expire_proposal_if_stale(conn, &row, now)? {
        get_proposal_row(conn, &row.id)?.ok_or_else(proposal_not_found)?
    } else {
        row
    };
    proposal_view_from_row(&row)
}

struct PreparedSelection {
    candidate: ValidatedCandidate,
}

fn prepare_selections(
    row: &ProposalRow,
    selections: Vec<AiCardSelectionInput>,
) -> Result<Vec<PreparedSelection>, String> {
    if selections.is_empty() {
        return Err(selection_invalid("请至少选择一张要插入的卡片"));
    }
    let document = parse_candidates_document(&row.candidates_json)?;
    let records: BTreeMap<i64, &AiCardCandidateRecord> = document
        .candidates
        .iter()
        .map(|record| (record.view.index as i64, record))
        .collect();

    let mut sorted = selections;
    sorted.sort_by_key(|selection| selection.candidate_index);

    let mut seen_indices: HashSet<i64> = HashSet::new();
    let mut seen_paragraphs: HashSet<String> = HashSet::new();
    let mut prepared: Vec<PreparedSelection> = Vec::with_capacity(sorted.len());

    for selection in sorted {
        if !seen_indices.insert(selection.candidate_index) {
            return Err(selection_invalid("候选索引不能重复"));
        }
        let record = records
            .get(&selection.candidate_index)
            .ok_or_else(|| selection_invalid("候选索引不属于当前提案"))?;
        if selection.kind != row.card_kind || record.view.kind != row.card_kind {
            return Err(selection_invalid("候选卡片类型与提案不一致"));
        }
        let evidence = selection
            .evidence
            .as_deref()
            .unwrap_or(record.view.evidence.as_str());
        let mut validated = validate_candidate_input(
            &selection.kind,
            selection.front.as_deref(),
            selection.back.as_deref(),
            selection.text.as_deref(),
            evidence,
            &row.selected_text,
        )
        .map_err(selection_invalid)?;
        if !validated.evidence_verified {
            return Err(selection_invalid("原文依据未在选中文字中找到"));
        }
        if !seen_paragraphs.insert(validated.paragraph.clone()) {
            return Err(selection_invalid(
                "同一批候选中存在完全相同的卡片段落",
            ));
        }
        validated.index = record.view.index;
        validated.duplicate_of_card_id = record.view.duplicate_of_card_id.clone();
        validated.duplicate_of_front_md = record.view.duplicate_of_front_md.clone();
        validated.duplicate_of_index = record.view.duplicate_of_index;
        prepared.push(PreparedSelection {
            candidate: validated,
        });
    }
    Ok(prepared)
}

/// `apply_ai_card_proposal` 核心：事务内复核提案 / 笔记 / 哈希，插入段落并同步卡片。
pub fn apply_ai_card_proposal_in_conn(
    conn: &Connection,
    proposal_id: &str,
    selections: Vec<AiCardSelectionInput>,
    service: Option<&IndexService>,
) -> Result<ApplyAiCardProposalResult, String> {
    let row = load_proposal_or_not_found(conn, proposal_id)?;
    let now = Utc::now();
    if row.status == "pending" && expire_proposal_if_stale(conn, &row, now)? {
        return Err(proposal_state_error());
    }
    if row.status != "pending" {
        return Err(proposal_state_error());
    }
    let row = get_proposal_row(conn, &row.id)?.ok_or_else(proposal_not_found)?;

    let prepared = prepare_selections(&row, selections)?;
    let paragraphs: Vec<String> = prepared
        .iter()
        .map(|item| item.candidate.paragraph.clone())
        .collect();
    let inserted_count = paragraphs.len() as i64;

    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|error| db_error("开始应用制卡提案事务", error))?;
    let latest_row = get_proposal_row(&transaction, &row.id)?.ok_or_else(proposal_not_found)?;
    if latest_row.status != "pending" {
        return Err(proposal_state_error());
    }
    ensure_note_active(&transaction, &latest_row.note_id)?;
    let note = find_note(&transaction, &latest_row.note_id)?
        .ok_or_else(|| "NOTE_NOT_FOUND: 笔记不存在或已被删除".to_string())?;
    if compute_content_hash(&note.content) != latest_row.base_content_hash {
        return Err(AI_CARD_PROPOSAL_CONFLICT.to_string());
    }

    let previous_content = note.content.clone();
    let previous_title = note.title.clone();
    let applied_content = build_insertion_content(
        &note.content,
        latest_row.selection_end.max(0) as usize,
        &paragraphs,
    );
    let now = Utc::now();
    let now_text = format_utc(now);

    let (saved_note, sync) = save_note_with_summary_in_transaction(
        &transaction,
        SaveNotePayload {
            note_id: Some(note.id.clone()),
            knowledge_point_id: note.knowledge_point_id.clone(),
            title: note.title.clone(),
            content: applied_content.clone(),
        },
        now,
        HistoryPolicy::Forced(NoteVersionSource::AiCards),
    )?;

    let applied_content_hash = compute_content_hash(&saved_note.content);
    let applied_records: Vec<AiCardCandidateRecord> = prepared
        .iter()
        .map(|item| item.candidate.to_record())
        .collect();
    let applied_candidates_json = serde_json::to_string(&applied_records)
        .map_err(|_| proposal_state_error())?;
    let result_json = serde_json::to_string(&AiCardApplyResultRecord {
        inserted_count,
        sync: sync.clone(),
    })
    .map_err(|_| proposal_state_error())?;
    let undo_json = serde_json::to_string(&AiCardUndoRecord {
        previous_content,
        applied_content: saved_note.content.clone(),
        previous_title,
    })
    .map_err(|_| proposal_state_error())?;

    let updated = transaction
        .execute(
            "UPDATE ai_card_proposals
             SET status = 'applied',
                 applied_content_hash = ?1,
                 applied_candidates_json = ?2,
                 result_json = ?3,
                 undo_json = ?4,
                 updated_at = ?5,
                 decided_at = ?5
             WHERE id = ?6 AND status = 'pending'",
            params![
                applied_content_hash,
                applied_candidates_json,
                result_json,
                undo_json,
                now_text,
                latest_row.id
            ],
        )
        .map_err(|error| db_error("更新制卡提案为已应用", error))?;
    if updated != 1 {
        return Err(proposal_state_error());
    }
    transaction
        .commit()
        .map_err(|error| db_error("提交应用制卡提案事务", error))?;

    if let Err(error) = hooks::on_note_saved(conn, &saved_note.id, service) {
        eprintln!("索引钩子（应用 AI 制卡）失败：{error}");
    }

    Ok(ApplyAiCardProposalResult {
        note: saved_note,
        proposal_id: latest_row.id,
        inserted_count,
        actual_new_count: sync.cards_created,
        restored_count: sync.cards_restored,
        sync,
        undo_available: true,
    })
}

/// `reject_ai_card_proposal` 核心：仅 pending → rejected；已 rejected 幂等成功。
pub fn reject_ai_card_proposal_in_conn(
    conn: &Connection,
    proposal_id: &str,
) -> Result<(), String> {
    let row = load_proposal_or_not_found(conn, proposal_id)?;
    let now = Utc::now();
    if row.status == "pending" {
        if expire_proposal_if_stale(conn, &row, now)? {
            return Err(proposal_state_error());
        }
        let now_text = format_utc(now);
        let updated = conn
            .execute(
                "UPDATE ai_card_proposals
                 SET status = 'rejected', updated_at = ?1, decided_at = ?1
                 WHERE id = ?2 AND status = 'pending'",
                params![now_text, row.id],
            )
            .map_err(|error| db_error("拒绝制卡提案", error))?;
        if updated == 0 {
            let latest = load_proposal_or_not_found(conn, &row.id)?;
            if latest.status == "rejected" {
                return Ok(());
            }
            return Err(proposal_state_error());
        }
        return Ok(());
    }
    if row.status == "rejected" {
        return Ok(());
    }
    Err(proposal_state_error())
}

/// `undo_ai_card_proposal` 核心：校验 applied 与哈希，写 pre_restore 快照并恢复原文。
pub fn undo_ai_card_proposal_in_conn(
    conn: &Connection,
    proposal_id: &str,
    service: Option<&IndexService>,
) -> Result<UndoAiCardProposalResult, String> {
    let row = load_proposal_or_not_found(conn, proposal_id)?;

    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|error| db_error("开始撤销制卡提案事务", error))?;
    let latest_row = get_proposal_row(&transaction, &row.id)?.ok_or_else(proposal_not_found)?;
    if latest_row.status != "applied" {
        return Err(proposal_state_error());
    }
    let undo_raw = latest_row.undo_json.as_deref().ok_or_else(proposal_state_error)?;
    let undo: AiCardUndoRecord =
        serde_json::from_str(undo_raw).map_err(|_| proposal_state_error())?;
    ensure_note_active(&transaction, &latest_row.note_id)?;
    let note = find_note(&transaction, &latest_row.note_id)?
        .ok_or_else(|| "NOTE_NOT_FOUND: 笔记不存在或已被删除".to_string())?;
    let applied_hash = latest_row
        .applied_content_hash
        .as_deref()
        .ok_or_else(proposal_state_error)?;
    if compute_content_hash(&note.content) != applied_hash {
        return Err(AI_CARD_UNDO_CONFLICT.to_string());
    }

    let now = Utc::now();
    let now_text = format_utc(now);
    crate::review::history::write_snapshot(
        &transaction,
        &note.id,
        &note.title,
        &note.content,
        NoteVersionSource::PreRestore,
        None,
        now,
    )?;
    let (restored_note, sync) = save_note_with_summary_in_transaction(
        &transaction,
        SaveNotePayload {
            note_id: Some(note.id.clone()),
            knowledge_point_id: note.knowledge_point_id.clone(),
            title: note.title.clone(),
            content: undo.previous_content,
        },
        now,
        HistoryPolicy::None,
    )?;
    let updated = transaction
        .execute(
            "UPDATE ai_card_proposals
             SET status = 'undone', updated_at = ?1, decided_at = ?1
             WHERE id = ?2 AND status = 'applied'",
            params![now_text, latest_row.id],
        )
        .map_err(|error| db_error("更新制卡提案为已撤销", error))?;
    if updated != 1 {
        return Err(proposal_state_error());
    }
    transaction
        .commit()
        .map_err(|error| db_error("提交撤销制卡提案事务", error))?;

    if let Err(error) = hooks::on_note_saved(conn, &restored_note.id, service) {
        eprintln!("索引钩子（撤销 AI 制卡）失败：{error}");
    }

    Ok(UndoAiCardProposalResult {
        note: restored_note,
        sync,
    })
}

fn card_generation_service_from_app(app: &AppHandle) -> Result<CardGenerationService, String> {
    app.try_state::<CardGenerationService>()
        .map(|state| state.inner().clone())
        .ok_or_else(|| {
            "AI_CARD_PROVIDER_UNAVAILABLE: AI 制卡服务尚未初始化".to_string()
        })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn start_ai_card_generation(
    app: AppHandle,
    note_id: String,
    selection_start: i64,
    selection_end: i64,
    selected_text: String,
    base_content_hash: Option<String>,
    card_kind: String,
    requested_count: i64,
    provider_id: Option<String>,
) -> Result<StartAiCardGenerationResult, String> {
    if note_id.trim().is_empty() {
        return Err(validation_error("noteId 不能为空"));
    }
    let service = card_generation_service_from_app(&app)?;
    service.start_generation(StartAiCardGenerationInput {
        note_id,
        selection_start,
        selection_end,
        selected_text,
        base_content_hash,
        card_kind,
        requested_count,
        provider_id,
    })
}

#[tauri::command]
pub fn cancel_ai_card_generation(app: AppHandle, job_id: String) -> Result<(), String> {
    let service = card_generation_service_from_app(&app)?;
    service.cancel_generation(&job_id)
}

#[tauri::command]
pub fn get_ai_card_proposal(
    app: AppHandle,
    proposal_id: String,
) -> Result<AiCardProposalView, String> {
    let conn = get_connection(&app)?;
    get_ai_card_proposal_in_conn(&conn, &proposal_id)
}

#[tauri::command]
pub fn apply_ai_card_proposal(
    app: AppHandle,
    proposal_id: String,
    selections: Vec<AiCardSelectionInput>,
) -> Result<ApplyAiCardProposalResult, String> {
    let conn = get_connection(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    apply_ai_card_proposal_in_conn(&conn, &proposal_id, selections, service.as_ref())
}

#[tauri::command]
pub fn reject_ai_card_proposal(app: AppHandle, proposal_id: String) -> Result<(), String> {
    let conn = get_connection(&app)?;
    reject_ai_card_proposal_in_conn(&conn, &proposal_id)
}

#[tauri::command]
pub fn undo_ai_card_proposal(
    app: AppHandle,
    proposal_id: String,
) -> Result<UndoAiCardProposalResult, String> {
    let conn = get_connection(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    undo_ai_card_proposal_in_conn(&conn, &proposal_id, service.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::note::{delete_note_with_hooks, save_note_with_hooks};
    use crate::review::ai_cards::{
        PendingProposalInsert, annotate_duplicates, build_insertion_content,
        insert_pending_proposal, load_active_card_refs, parse_model_response_candidates,
        serialize_candidates_document, utf16_len,
    };
    use crate::test_support::{
        FIXTURE_KP_LINKED, FIXTURE_NOTE_B, FIXTURE_NOTE_B_CONTENT, FIXTURE_OLLAMA_PROVIDER,
        FixtureDb, open_fixture_db,
    };
    use rusqlite::params;
    use serde_json::json;

    const SELECTED: &str = "单链表插入节点前需要先找到它的前驱。";

    fn offsets_of(content: &str, needle: &str) -> (i64, i64) {
        let byte_start = content
            .find(needle)
            .expect("测试选区子串必须存在于笔记正文中");
        let start = utf16_len(&content[..byte_start]) as i64;
        let end = start + utf16_len(needle) as i64;
        (start, end)
    }

    fn basic_response(count: usize) -> String {
        let cards: Vec<serde_json::Value> = (1..=count)
            .map(|index| {
                json!({
                    "type": "basic",
                    "front": format!("问题{index}？"),
                    "back": format!("答案{index}"),
                    "evidence": SELECTED
                })
            })
            .collect();
        json!({ "cards": cards }).to_string()
    }

    fn parse_candidates(response: &str, requested: usize) -> Vec<ValidatedCandidate> {
        parse_model_response_candidates(response, SELECTED, requested)
            .expect("解析夹具模型响应失败")
            .0
    }

    fn insert_proposal(
        fixture: &FixtureDb,
        note_id: &str,
        content: &str,
        response: &str,
        requested: i64,
    ) -> String {
        let conn = fixture.open_connection().expect("打开夹具连接失败");
        let (start, end) = offsets_of(content, SELECTED);
        let (mut candidates, batch_diagnostics) =
            parse_model_response_candidates(response, SELECTED, requested as usize)
                .expect("解析夹具模型响应失败");
        let existing = load_active_card_refs(&conn, note_id).expect("读取活跃卡片失败");
        annotate_duplicates(&mut candidates, &existing);
        let candidates_json =
            serialize_candidates_document(&candidates, &batch_diagnostics).expect("序列化候选失败");
        let note = find_note(&conn, note_id)
            .expect("读取笔记失败")
            .expect("夹具笔记不存在");
        let base_hash = compute_content_hash(content);
        insert_pending_proposal(
            &conn,
            PendingProposalInsert {
                note_id,
                knowledge_point_id: &note.knowledge_point_id,
                selection_start: start,
                selection_end: end,
                selected_text: SELECTED,
                card_kind: "basic",
                requested_count: requested,
                provider_id: Some(FIXTURE_OLLAMA_PROVIDER),
                model: Some("fixture-qwen"),
                base_content_hash: &base_hash,
                base_updated_at: &note.updated_at,
                candidates_json: &candidates_json,
            },
            Utc::now(),
        )
        .expect("写入待处理提案失败")
    }

    fn selection_of(
        candidate: &ValidatedCandidate,
        front: Option<String>,
        back: Option<String>,
        text: Option<String>,
        evidence: Option<String>,
    ) -> AiCardSelectionInput {
        AiCardSelectionInput {
            candidate_index: candidate.index as i64,
            kind: candidate.kind.clone(),
            front,
            back,
            text,
            evidence,
        }
    }

    fn selections_from_response(response: &str, indices: &[usize]) -> Vec<AiCardSelectionInput> {
        let candidates = parse_candidates(response, 5);
        indices
            .iter()
            .map(|&index| {
                let candidate = &candidates[index];
                AiCardSelectionInput {
                    candidate_index: candidate.index as i64,
                    kind: candidate.kind.clone(),
                    front: candidate.front.clone(),
                    back: candidate.back.clone(),
                    text: candidate.text.clone(),
                    evidence: Some(candidate.evidence.clone()),
                }
            })
            .collect()
    }

    fn note_content(conn: &Connection, note_id: &str) -> String {
        conn.query_row(
            "SELECT content FROM notes WHERE id = ?1",
            [note_id],
            |row| row.get(0),
        )
        .expect("读取笔记正文失败")
    }

    fn scalar_i64(conn: &Connection, sql: &str, params: impl rusqlite::Params) -> i64 {
        conn.query_row(sql, params, |row| row.get(0))
            .expect("统计查询失败")
    }

    fn version_sources(conn: &Connection, note_id: &str) -> Vec<(String, String)> {
        let mut stmt = conn
            .prepare(
                "SELECT source, content FROM note_versions
                 WHERE note_id = ?1 ORDER BY created_at ASC, rowid ASC",
            )
            .expect("准备版本查询失败");
        stmt.query_map([note_id], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("查询版本失败")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("收集版本失败")
    }

    #[test]
    fn apply_five_select_two_then_undo_roundtrip_with_snapshots_and_sync() {
        let fixture = open_fixture_db();
        let conn = fixture.open_connection().expect("打开夹具连接失败");
        let response = basic_response(5);
        let proposal_id = insert_proposal(
            &fixture,
            FIXTURE_NOTE_B,
            FIXTURE_NOTE_B_CONTENT,
            &response,
            5,
        );
        let candidates = parse_candidates(&response, 5);
        let expected_paragraphs = vec![
            candidates[0].paragraph.clone(),
            candidates[2].paragraph.clone(),
        ];
        let (_, selection_end) = offsets_of(FIXTURE_NOTE_B_CONTENT, SELECTED);
        let expected_content = build_insertion_content(
            FIXTURE_NOTE_B_CONTENT,
            selection_end as usize,
            &expected_paragraphs,
        );

        let apply = apply_ai_card_proposal_in_conn(
            &conn,
            &proposal_id,
            selections_from_response(&response, &[2, 0]),
            None,
        )
        .expect("应用提案失败");
        assert_eq!(apply.proposal_id, proposal_id);
        assert_eq!(apply.inserted_count, 2);
        assert_eq!(apply.actual_new_count, apply.sync.cards_created);
        assert_eq!(apply.sync.cards_created, 2);
        assert_eq!(apply.restored_count, 0);
        assert!(apply.undo_available);
        assert_eq!(apply.note.id, FIXTURE_NOTE_B);
        assert_eq!(apply.note.title, "链表笔记（新版）");
        assert_eq!(apply.note.content, expected_content);
        assert!(apply.note.content.starts_with(FIXTURE_NOTE_B_CONTENT));
        let first_pos = apply.note.content.find(&expected_paragraphs[0]).expect("缺少第 0 张段落");
        let second_pos = apply.note.content.find(&expected_paragraphs[1]).expect("缺少第 2 张段落");
        assert!(first_pos < second_pos, "应按候选索引升序插入");
        assert_eq!(
            scalar_i64(
                &conn,
                "SELECT COUNT(*) FROM review_cards WHERE note_id = ?1 AND status = 'active'",
                [FIXTURE_NOTE_B],
            ),
            3
        );

        let row = get_proposal_row(&conn, &proposal_id)
            .expect("读取提案失败")
            .expect("提案不存在");
        assert_eq!(row.status, "applied");
        assert_eq!(
            row.applied_content_hash.as_deref(),
            Some(compute_content_hash(&expected_content).as_str())
        );
        let applied_records: Vec<AiCardCandidateRecord> = serde_json::from_str(
            row.applied_candidates_json.as_deref().expect("缺少 applied_candidates_json"),
        )
        .expect("解析 applied_candidates_json 失败");
        assert_eq!(applied_records.len(), 2);
        assert_eq!(applied_records[0].paragraph, expected_paragraphs[0]);
        assert_eq!(applied_records[1].paragraph, expected_paragraphs[1]);
        let result_record: AiCardApplyResultRecord = serde_json::from_str(
            row.result_json.as_deref().expect("缺少 result_json"),
        )
        .expect("解析 result_json 失败");
        assert_eq!(result_record.inserted_count, 2);
        assert_eq!(result_record.sync.cards_created, 2);
        let undo_record: AiCardUndoRecord = serde_json::from_str(
            row.undo_json.as_deref().expect("缺少 undo_json"),
        )
        .expect("解析 undo_json 失败");
        assert_eq!(undo_record.previous_content, FIXTURE_NOTE_B_CONTENT);
        assert_eq!(undo_record.applied_content, expected_content);
        assert_eq!(undo_record.previous_title, "链表笔记（新版）");

        let versions = version_sources(&conn, FIXTURE_NOTE_B);
        assert_eq!(
            versions,
            vec![("ai_cards".to_string(), FIXTURE_NOTE_B_CONTENT.to_string())]
        );

        let view = get_ai_card_proposal_in_conn(&conn, &proposal_id).expect("读取提案视图失败");
        assert_eq!(view.status, "applied");
        assert_eq!(view.candidates.len(), 5);
        assert!(view.decided_at.is_some());

        let undo = undo_ai_card_proposal_in_conn(&conn, &proposal_id, None).expect("撤销失败");
        assert_eq!(undo.note.content, FIXTURE_NOTE_B_CONTENT);
        assert_eq!(undo.note.title, "链表笔记（新版）");
        assert_eq!(undo.sync.cards_created, 0);
        assert_eq!(undo.sync.cards_orphaned, 2);
        assert_eq!(
            scalar_i64(
                &conn,
                "SELECT COUNT(*) FROM review_cards WHERE note_id = ?1 AND status = 'active'",
                [FIXTURE_NOTE_B],
            ),
            1
        );
        let final_row = get_proposal_row(&conn, &proposal_id)
            .expect("读取提案失败")
            .expect("提案不存在");
        assert_eq!(final_row.status, "undone");
        let versions_after = version_sources(&conn, FIXTURE_NOTE_B);
        assert_eq!(
            versions_after,
            vec![
                ("ai_cards".to_string(), FIXTURE_NOTE_B_CONTENT.to_string()),
                ("pre_restore".to_string(), expected_content.clone()),
            ]
        );

        assert_eq!(
            apply_ai_card_proposal_in_conn(
                &conn,
                &proposal_id,
                selections_from_response(&response, &[0]),
                None,
            )
            .expect_err("已撤销提案不可再次应用"),
            AI_CARD_PROPOSAL_STATE
        );
        assert_eq!(
            reject_ai_card_proposal_in_conn(&conn, &proposal_id)
                .expect_err("已撤销提案不可拒绝"),
            AI_CARD_PROPOSAL_STATE
        );
        assert_eq!(
            undo_ai_card_proposal_in_conn(&conn, &proposal_id, None)
                .expect_err("已撤销提案不可再次撤销"),
            AI_CARD_PROPOSAL_STATE
        );
    }

    #[test]
    fn apply_revalidates_edited_candidates_and_rejects_invalid_batches() {
        let fixture = open_fixture_db();
        let conn = fixture.open_connection().expect("打开夹具连接失败");
        let response = basic_response(2);
        let proposal_id = insert_proposal(
            &fixture,
            FIXTURE_NOTE_B,
            FIXTURE_NOTE_B_CONTENT,
            &response,
            2,
        );
        let candidates = parse_candidates(&response, 2);

        let empty_front = vec![selection_of(
            &candidates[0],
            Some("   ".to_string()),
            Some("答案".to_string()),
            None,
            Some(SELECTED.to_string()),
        )];
        let error = apply_ai_card_proposal_in_conn(&conn, &proposal_id, empty_front, None)
            .expect_err("空正面应校验失败");
        assert!(
            error.starts_with("AI_CARD_SELECTION_INVALID: 候选卡片校验失败："),
            "错误串：{error}"
        );
        assert!(error.contains("正面不能为空"), "错误串：{error}");

        let unverified_evidence = vec![selection_of(
            &candidates[0],
            Some("问题一？".to_string()),
            Some("答案一".to_string()),
            None,
            Some("选区之外的依据".to_string()),
        )];
        let error = apply_ai_card_proposal_in_conn(&conn, &proposal_id, unverified_evidence, None)
            .expect_err("未核对依据应校验失败");
        assert!(
            error.starts_with("AI_CARD_SELECTION_INVALID: "),
            "错误串：{error}"
        );
        assert!(error.contains("原文依据"), "错误串：{error}");

        let duplicate_batch = vec![
            selection_of(
                &candidates[0],
                Some("重复问题？".to_string()),
                Some("重复答案".to_string()),
                None,
                Some(SELECTED.to_string()),
            ),
            selection_of(
                &candidates[1],
                Some("重复问题？".to_string()),
                Some("重复答案".to_string()),
                None,
                Some(SELECTED.to_string()),
            ),
        ];
        let error = apply_ai_card_proposal_in_conn(&conn, &proposal_id, duplicate_batch, None)
            .expect_err("同批重复段落应校验失败");
        assert!(
            error.starts_with("AI_CARD_SELECTION_INVALID: "),
            "错误串：{error}"
        );
        assert!(error.contains("完全相同"), "错误串：{error}");

        let unknown_index = vec![selection_of(
            &candidates[0],
            Some("问题一？".to_string()),
            Some("答案一".to_string()),
            None,
            Some(SELECTED.to_string()),
        )
        .with_index_for_test(99)];
        let error = apply_ai_card_proposal_in_conn(&conn, &proposal_id, unknown_index, None)
            .expect_err("未知索引应校验失败");
        assert!(error.starts_with("AI_CARD_SELECTION_INVALID: "), "错误串：{error}");

        let duplicate_index = vec![
            selection_of(
                &candidates[0],
                Some("问题一？".to_string()),
                Some("答案一".to_string()),
                None,
                Some(SELECTED.to_string()),
            ),
            selection_of(
                &candidates[0],
                Some("问题一？".to_string()),
                Some("答案一".to_string()),
                None,
                Some(SELECTED.to_string()),
            ),
        ];
        let error = apply_ai_card_proposal_in_conn(&conn, &proposal_id, duplicate_index, None)
            .expect_err("重复索引应校验失败");
        assert!(error.starts_with("AI_CARD_SELECTION_INVALID: "), "错误串：{error}");

        let error = apply_ai_card_proposal_in_conn(&conn, &proposal_id, vec![], None)
            .expect_err("空选择应校验失败");
        assert!(error.starts_with("AI_CARD_SELECTION_INVALID: "), "错误串：{error}");

        assert_eq!(note_content(&conn, FIXTURE_NOTE_B), FIXTURE_NOTE_B_CONTENT);
        assert!(version_sources(&conn, FIXTURE_NOTE_B).is_empty());
        assert_eq!(
            scalar_i64(
                &conn,
                "SELECT COUNT(*) FROM review_cards WHERE note_id = ?1 AND status = 'active'",
                [FIXTURE_NOTE_B],
            ),
            1
        );

        let edited = vec![
            selection_of(
                &candidates[1],
                Some("编辑后的问题二".to_string()),
                Some("编辑后的答案二".to_string()),
                None,
                Some(SELECTED.to_string()),
            ),
            selection_of(
                &candidates[0],
                Some("编辑后的问题一\n换行".to_string()),
                Some("编辑后的答案一".to_string()),
                None,
                Some(SELECTED.to_string()),
            ),
        ];
        let apply = apply_ai_card_proposal_in_conn(&conn, &proposal_id, edited, None)
            .expect("编辑后的合法候选应允许应用");
        let (_, selection_end) = offsets_of(FIXTURE_NOTE_B_CONTENT, SELECTED);
        let expected_content = build_insertion_content(
            FIXTURE_NOTE_B_CONTENT,
            selection_end as usize,
            &[
                "编辑后的问题一 换行 :: 编辑后的答案一 #card".to_string(),
                "编辑后的问题二 :: 编辑后的答案二 #card".to_string(),
            ],
        );
        assert_eq!(apply.inserted_count, 2);
        assert_eq!(apply.note.content, expected_content);
        let row = get_proposal_row(&conn, &proposal_id)
            .expect("读取提案失败")
            .expect("提案不存在");
        let applied_records: Vec<AiCardCandidateRecord> = serde_json::from_str(
            row.applied_candidates_json.as_deref().expect("缺少 applied_candidates_json"),
        )
        .expect("解析 applied_candidates_json 失败");
        assert_eq!(
            applied_records[0].paragraph,
            "编辑后的问题一 换行 :: 编辑后的答案一 #card"
        );
        assert_eq!(
            applied_records[1].paragraph,
            "编辑后的问题二 :: 编辑后的答案二 #card"
        );
    }

    trait WithIndexForTest {
        fn with_index_for_test(self, index: i64) -> Self;
    }

    impl WithIndexForTest for AiCardSelectionInput {
        fn with_index_for_test(mut self, index: i64) -> Self {
            self.candidate_index = index;
            self
        }
    }

    #[test]
    fn apply_conflict_trashed_note_and_missing_proposal_errors() {
        let fixture = open_fixture_db();
        let conn = fixture.open_connection().expect("打开夹具连接失败");
        let response = basic_response(2);
        let proposal_id = insert_proposal(
            &fixture,
            FIXTURE_NOTE_B,
            FIXTURE_NOTE_B_CONTENT,
            &response,
            2,
        );

        let modified = format!("{FIXTURE_NOTE_B_CONTENT}\n用户补充一段。\n");
        save_note_with_hooks(
            &conn,
            Some(FIXTURE_NOTE_B.to_string()),
            FIXTURE_KP_LINKED.to_string(),
            "链表笔记（新版）".to_string(),
            modified.clone(),
            None,
        )
        .expect("模拟用户修改笔记失败");
        let versions_before_conflict = version_sources(&conn, FIXTURE_NOTE_B);
        let error = apply_ai_card_proposal_in_conn(
            &conn,
            &proposal_id,
            selections_from_response(&response, &[0]),
            None,
        )
        .expect_err("原文变化应冲突");
        assert_eq!(error, AI_CARD_PROPOSAL_CONFLICT);
        assert_eq!(note_content(&conn, FIXTURE_NOTE_B), modified);
        assert_eq!(
            version_sources(&conn, FIXTURE_NOTE_B),
            versions_before_conflict
        );
        assert_eq!(
            get_proposal_row(&conn, &proposal_id)
                .expect("读取提案失败")
                .expect("提案不存在")
                .status,
            "pending"
        );

        let missing = "missing-proposal";
        assert_eq!(
            get_ai_card_proposal_in_conn(&conn, missing).expect_err("缺失提案应报错"),
            AI_CARD_PROPOSAL_NOT_FOUND
        );
        assert_eq!(
            apply_ai_card_proposal_in_conn(
                &conn,
                missing,
                selections_from_response(&response, &[0]),
                None,
            )
            .expect_err("缺失提案应用应报错"),
            AI_CARD_PROPOSAL_NOT_FOUND
        );
        assert_eq!(
            reject_ai_card_proposal_in_conn(&conn, missing).expect_err("缺失提案拒绝应报错"),
            AI_CARD_PROPOSAL_NOT_FOUND
        );
        assert_eq!(
            undo_ai_card_proposal_in_conn(&conn, missing, None).expect_err("缺失提案撤销应报错"),
            AI_CARD_PROPOSAL_NOT_FOUND
        );

        let pending_proposal = insert_proposal(
            &fixture,
            FIXTURE_NOTE_B,
            FIXTURE_NOTE_B_CONTENT,
            &response,
            2,
        );
        assert_eq!(
            undo_ai_card_proposal_in_conn(&conn, &pending_proposal, None)
                .expect_err("未应用提案不可撤销"),
            AI_CARD_PROPOSAL_STATE
        );
    }

    #[test]
    fn apply_rejects_trashed_note_and_reject_lifecycle_is_idempotent() {
        let fixture = open_fixture_db();
        let conn = fixture.open_connection().expect("打开夹具连接失败");
        let response = basic_response(2);
        let proposal_id = insert_proposal(
            &fixture,
            FIXTURE_NOTE_B,
            FIXTURE_NOTE_B_CONTENT,
            &response,
            2,
        );
        delete_note_with_hooks(&conn, FIXTURE_NOTE_B, None).expect("移入回收站失败");

        let error = apply_ai_card_proposal_in_conn(
            &conn,
            &proposal_id,
            selections_from_response(&response, &[0]),
            None,
        )
        .expect_err("回收站笔记应拒绝应用");
        assert!(error.starts_with("NOTE_TRASHED:"), "错误串：{error}");
        assert_eq!(note_content(&conn, FIXTURE_NOTE_B), FIXTURE_NOTE_B_CONTENT);
        assert_eq!(
            get_proposal_row(&conn, &proposal_id)
                .expect("读取提案失败")
                .expect("提案不存在")
                .status,
            "pending"
        );

        reject_ai_card_proposal_in_conn(&conn, &proposal_id).expect("拒绝提案失败");
        assert_eq!(
            get_proposal_row(&conn, &proposal_id)
                .expect("读取提案失败")
                .expect("提案不存在")
                .status,
            "rejected"
        );
        reject_ai_card_proposal_in_conn(&conn, &proposal_id).expect("重复拒绝应幂等成功");
        assert_eq!(
            apply_ai_card_proposal_in_conn(
                &conn,
                &proposal_id,
                selections_from_response(&response, &[0]),
                None,
            )
            .expect_err("已拒绝提案不可应用"),
            AI_CARD_PROPOSAL_STATE
        );
        assert_eq!(
            undo_ai_card_proposal_in_conn(&conn, &proposal_id, None)
                .expect_err("已拒绝提案不可撤销"),
            AI_CARD_PROPOSAL_STATE
        );
    }

    #[test]
    fn stale_pending_proposal_expires_lazily_on_read_apply_and_reject() {
        let fixture = open_fixture_db();
        let conn = fixture.open_connection().expect("打开夹具连接失败");
        let response = basic_response(1);

        let read_proposal = insert_proposal(
            &fixture,
            FIXTURE_NOTE_B,
            FIXTURE_NOTE_B_CONTENT,
            &response,
            1,
        );
        conn.execute(
            "UPDATE ai_card_proposals SET created_at = '2026-01-01T00:00:00Z' WHERE id = ?1",
            params![read_proposal],
        )
        .expect("回填过期创建时间失败");
        let view = get_ai_card_proposal_in_conn(&conn, &read_proposal)
            .expect("读取过期提案失败");
        assert_eq!(view.status, "expired");
        assert!(view.decided_at.is_some());
        let row = get_proposal_row(&conn, &read_proposal)
            .expect("读取提案失败")
            .expect("提案不存在");
        assert_eq!(row.status, "expired");

        let apply_proposal = insert_proposal(
            &fixture,
            FIXTURE_NOTE_B,
            FIXTURE_NOTE_B_CONTENT,
            &response,
            1,
        );
        conn.execute(
            "UPDATE ai_card_proposals SET created_at = '2026-01-01T00:00:00Z' WHERE id = ?1",
            params![apply_proposal],
        )
        .expect("回填过期创建时间失败");
        assert_eq!(
            apply_ai_card_proposal_in_conn(
                &conn,
                &apply_proposal,
                selections_from_response(&response, &[0]),
                None,
            )
            .expect_err("过期提案不可应用"),
            AI_CARD_PROPOSAL_STATE
        );
        assert_eq!(
            get_proposal_row(&conn, &apply_proposal)
                .expect("读取提案失败")
                .expect("提案不存在")
                .status,
            "expired"
        );

        let reject_proposal = insert_proposal(
            &fixture,
            FIXTURE_NOTE_B,
            FIXTURE_NOTE_B_CONTENT,
            &response,
            1,
        );
        conn.execute(
            "UPDATE ai_card_proposals SET created_at = '2026-01-01T00:00:00Z' WHERE id = ?1",
            params![reject_proposal],
        )
        .expect("回填过期创建时间失败");
        assert_eq!(
            reject_ai_card_proposal_in_conn(&conn, &reject_proposal)
                .expect_err("过期提案拒绝应返回状态错误"),
            AI_CARD_PROPOSAL_STATE
        );
        assert_eq!(
            get_proposal_row(&conn, &reject_proposal)
                .expect("读取提案失败")
                .expect("提案不存在")
                .status,
            "expired"
        );
        assert_eq!(note_content(&conn, FIXTURE_NOTE_B), FIXTURE_NOTE_B_CONTENT);
    }

    #[test]
    fn undo_conflict_and_trashed_note_do_not_modify_content() {
        let fixture = open_fixture_db();
        let conn = fixture.open_connection().expect("打开夹具连接失败");
        let response = basic_response(2);
        let proposal_id = insert_proposal(
            &fixture,
            FIXTURE_NOTE_B,
            FIXTURE_NOTE_B_CONTENT,
            &response,
            2,
        );
        let apply = apply_ai_card_proposal_in_conn(
            &conn,
            &proposal_id,
            selections_from_response(&response, &[0]),
            None,
        )
        .expect("应用提案失败");
        let applied_content = apply.note.content.clone();

        let further_modified = format!("{applied_content}\n撤销前又修改了一段。\n");
        save_note_with_hooks(
            &conn,
            Some(FIXTURE_NOTE_B.to_string()),
            FIXTURE_KP_LINKED.to_string(),
            "链表笔记（新版）".to_string(),
            further_modified.clone(),
            None,
        )
        .expect("模拟撤销前修改失败");
        let versions_before = version_sources(&conn, FIXTURE_NOTE_B);
        let error = undo_ai_card_proposal_in_conn(&conn, &proposal_id, None)
            .expect_err("撤销前内容变化应冲突");
        assert_eq!(error, AI_CARD_UNDO_CONFLICT);
        assert_eq!(note_content(&conn, FIXTURE_NOTE_B), further_modified);
        assert_eq!(
            version_sources(&conn, FIXTURE_NOTE_B),
            versions_before,
            "撤销冲突不得写入 pre_restore 快照"
        );
        assert_eq!(
            get_proposal_row(&conn, &proposal_id)
                .expect("读取提案失败")
                .expect("提案不存在")
                .status,
            "applied"
        );

        let second_fixture = open_fixture_db();
        let second_conn = second_fixture
            .open_connection()
            .expect("打开第二个夹具连接失败");
        let trash_response = basic_response(2);
        let trash_proposal = insert_proposal(
            &second_fixture,
            FIXTURE_NOTE_B,
            FIXTURE_NOTE_B_CONTENT,
            &trash_response,
            2,
        );
        let applied = apply_ai_card_proposal_in_conn(
            &second_conn,
            &trash_proposal,
            selections_from_response(&trash_response, &[0]),
            None,
        )
        .expect("应用提案失败");
        delete_note_with_hooks(&second_conn, FIXTURE_NOTE_B, None)
            .expect("移入回收站失败");
        let error = undo_ai_card_proposal_in_conn(&second_conn, &trash_proposal, None)
            .expect_err("回收站笔记不可撤销");
        assert!(error.starts_with("NOTE_TRASHED:"), "错误串：{error}");
        assert_eq!(
            note_content(&second_conn, FIXTURE_NOTE_B),
            applied.note.content
        );
        assert_eq!(
            get_proposal_row(&second_conn, &trash_proposal)
                .expect("读取提案失败")
                .expect("提案不存在")
                .status,
            "applied"
        );
    }
}
