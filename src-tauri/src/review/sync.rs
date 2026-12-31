//! 复习卡片同步、身份匹配、孤儿清理与旧数据回填。
//!
//! 核心函数 `sync_note_cards` 不自行开启或提交事务，由调用方保证处于写事务中；
//! `sync_note_cards_with_transaction` 提供独立的 `BEGIN IMMEDIATE` 包装入口。

use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use uuid::Uuid;

use crate::models::review::{CardDiagnostic, ExtractedCard, ReviewCardRow, ReviewSyncSummary};
use crate::review::markdown::parse_note_cards;
use crate::review::retention::ORPHAN_CARDS;

pub const BACKFILL_SETTING_KEY: &str = "review.backfill_v1";

const CARD_ACTIVE: &str = "active";
const CARD_ORPHANED: &str = "orphaned";

/// 普通文字追加时复习增量必须为空，不能顺带重建已有卡片或回收孤儿卡。
pub(crate) fn check_unchanged_cards(before: &str, after: &str) -> Result<(), String> {
    if parse_note_cards(after).cards != parse_note_cards(before).cards {
        return Err("新增文字会改变复习卡片，请检查标记或改存独立笔记".into());
    }
    Ok(())
}

fn db_error(context: &str, error: impl std::fmt::Display) -> String {
    format!("{context}失败：{error}")
}

fn log_diagnostics(note_id: &str, diagnostics: &[CardDiagnostic]) {
    for diagnostic in diagnostics {
        eprintln!(
            "[review] 笔记 {note_id} 制卡诊断 {}（{}:{}，{}）：{}",
            diagnostic.code,
            diagnostic.line,
            diagnostic.column,
            diagnostic.severity,
            diagnostic.message
        );
    }
}

fn load_note_cards(conn: &Connection, note_id: &str) -> Result<Vec<ReviewCardRow>, String> {
    let mut statement = conn
        .prepare(
            "SELECT id, note_id, kind, cloze_index, block_index, heading_path,
                    front_md, back_md, content_hash, front_hash, status, orphaned_at,
                    created_at, updated_at
             FROM review_cards
             WHERE note_id = ?1
             ORDER BY CASE status WHEN 'active' THEN 0 ELSE 1 END,
                      created_at ASC, id ASC",
        )
        .map_err(|e| db_error("读取复习卡片", e))?;

    let rows = statement
        .query_map(params![note_id], |row| {
            Ok(ReviewCardRow {
                id: row.get(0)?,
                note_id: row.get(1)?,
                kind: row.get(2)?,
                cloze_index: row.get(3)?,
                block_index: row.get(4)?,
                heading_path: row.get(5)?,
                front_md: row.get(6)?,
                back_md: row.get(7)?,
                content_hash: row.get(8)?,
                front_hash: row.get(9)?,
                status: row.get(10)?,
                orphaned_at: row.get(11)?,
                created_at: row.get(12)?,
                updated_at: row.get(13)?,
            })
        })
        .map_err(|e| db_error("读取复习卡片", e))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| db_error("读取复习卡片", e))
}

fn load_model_version(conn: &Connection) -> Result<String, String> {
    conn.query_row(
        "SELECT model_version FROM review_settings WHERE id = 1",
        [],
        |row| row.get(0),
    )
    .map_err(|e| db_error("读取复习设置", e))
}

fn load_notes(
    conn: &Connection,
    note_ids: Option<&[String]>,
) -> Result<Vec<(String, String)>, String> {
    if let Some(ids) = note_ids {
        let mut statement = conn
            .prepare(
                "SELECT content FROM notes
                 WHERE id = ?1
                   AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = notes.id)",
            )
            .map_err(|e| db_error("读取笔记", e))?;
        let mut notes = Vec::new();

        for id in ids {
            let content = statement
                .query_row(params![id], |row| row.get::<_, String>(0))
                .optional()
                .map_err(|e| db_error("读取笔记", e))?;
            if let Some(content) = content {
                notes.push((id.clone(), content));
            }
        }

        return Ok(notes);
    }

    let mut statement = conn
        .prepare(
            "SELECT id, content FROM notes
             WHERE NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = notes.id)
             ORDER BY created_at ASC, id ASC",
        )
        .map_err(|e| db_error("读取笔记", e))?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| db_error("读取笔记", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| db_error("读取笔记", e))
}

fn find_first_matching<F>(
    existing: &[ReviewCardRow],
    matched: &[bool],
    predicate: F,
) -> Option<usize>
where
    F: Fn(&ReviewCardRow) -> bool,
{
    existing
        .iter()
        .enumerate()
        .find(|(index, card)| !matched[*index] && predicate(card))
        .map(|(index, _)| index)
}

fn find_block_matching(
    existing: &[ReviewCardRow],
    matched: &[bool],
    card: &ExtractedCard,
) -> Option<usize> {
    let mut best: Option<(usize, bool, bool, &str, &str)> = None;

    for (index, candidate) in existing.iter().enumerate() {
        if matched[index]
            || candidate.kind != card.kind.as_str()
            || candidate.cloze_index != card.cloze_index
            || candidate.block_index != card.block_index
        {
            continue;
        }

        let heading_differs = candidate.heading_path != card.heading_path;
        let is_orphaned = candidate.status != CARD_ACTIVE;
        let is_better = match best {
            None => true,
            Some((_, best_heading_differs, best_orphaned, best_created, best_id)) => {
                (
                    heading_differs,
                    is_orphaned,
                    candidate.created_at.as_str(),
                    candidate.id.as_str(),
                ) < (best_heading_differs, best_orphaned, best_created, best_id)
            }
        };

        if is_better {
            best = Some((
                index,
                heading_differs,
                is_orphaned,
                candidate.created_at.as_str(),
                candidate.id.as_str(),
            ));
        }
    }

    best.map(|(index, _, _, _, _)| index)
}

fn purge_expired_orphans(
    conn: &Connection,
    note_id: &str,
    now: DateTime<Utc>,
) -> Result<i64, String> {
    let orphaned_rows = {
        let mut statement = conn
            .prepare(
                "SELECT id, orphaned_at
                 FROM review_cards
                 WHERE note_id = ?1 AND status = 'orphaned'",
            )
            .map_err(|e| db_error("读取孤儿卡片", e))?;
        let rows = statement
            .query_map(params![note_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })
            .map_err(|e| db_error("读取孤儿卡片", e))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| db_error("读取孤儿卡片", e))?
    };

    if orphaned_rows.is_empty() {
        return Ok(0);
    }
    let cutoff = now - Duration::days(ORPHAN_CARDS.read(conn)?);
    let mut purged = 0_i64;
    for (card_id, orphaned_at) in orphaned_rows {
        let Some(orphaned_at) = orphaned_at else {
            continue;
        };
        let expired = DateTime::parse_from_rfc3339(&orphaned_at)
            .map(|parsed| parsed.with_timezone(&Utc) < cutoff)
            .unwrap_or(false);
        if !expired {
            continue;
        }

        let removed = conn
            .execute(
                "DELETE FROM review_cards
                 WHERE id = ?1 AND note_id = ?2 AND status = 'orphaned'",
                params![card_id, note_id],
            )
            .map_err(|e| db_error("清理过期孤儿卡片", e))?;
        purged += removed as i64;
    }

    Ok(purged)
}

/// 全局清理孤儿卡片：`older_than_days = 0` 表示清理全部孤儿态卡片。
pub fn purge_orphaned_cards(
    conn: &Connection,
    older_than_days: i64,
    now: DateTime<Utc>,
) -> Result<i64, String> {
    if older_than_days < 0 {
        return Err("REVIEW_REQUEST_INVALID: olderThanDays 不能为负数".to_string());
    }

    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开启孤儿清理事务", e))?;

    let purged = if older_than_days == 0 {
        transaction
            .execute("DELETE FROM review_cards WHERE status = 'orphaned'", [])
            .map_err(|e| db_error("清理孤儿卡片", e))? as i64
    } else {
        let cutoff = now - Duration::days(older_than_days);
        let orphaned_rows = {
            let mut statement = transaction
                .prepare(
                    "SELECT id, orphaned_at
                     FROM review_cards
                     WHERE status = 'orphaned'",
                )
                .map_err(|e| db_error("读取孤儿卡片", e))?;
            let rows = statement
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                })
                .map_err(|e| db_error("读取孤儿卡片", e))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| db_error("读取孤儿卡片", e))?
        };

        let mut purged = 0_i64;
        for (card_id, orphaned_at) in orphaned_rows {
            let Some(orphaned_at) = orphaned_at else {
                continue;
            };
            let expired = DateTime::parse_from_rfc3339(&orphaned_at)
                .map(|parsed| parsed.with_timezone(&Utc) < cutoff)
                .unwrap_or(false);
            if !expired {
                continue;
            }

            let removed = transaction
                .execute(
                    "DELETE FROM review_cards WHERE id = ?1 AND status = 'orphaned'",
                    params![card_id],
                )
                .map_err(|e| db_error("清理过期孤儿卡片", e))?;
            purged += removed as i64;
        }
        purged
    };

    transaction
        .commit()
        .map_err(|e| db_error("提交孤儿清理事务", e))?;
    Ok(purged)
}

fn merge_summary(total: &mut ReviewSyncSummary, part: ReviewSyncSummary) {
    total.notes_scanned += part.notes_scanned;
    total.cards_created += part.cards_created;
    total.cards_updated += part.cards_updated;
    total.cards_orphaned += part.cards_orphaned;
    total.cards_restored += part.cards_restored;
    total.orphans_purged += part.orphans_purged;
}

/// 同步单篇笔记的卡片，必须在调用方事务内执行。
pub fn sync_note_cards(
    conn: &Connection,
    note_id: &str,
    content: &str,
    now: DateTime<Utc>,
) -> Result<ReviewSyncSummary, String> {
    let parse_result = parse_note_cards(content);
    log_diagnostics(note_id, &parse_result.diagnostics);

    let existing = load_note_cards(conn, note_id)?;
    let model_version = load_model_version(conn)?;
    let new_cards = parse_result.cards;

    let mut new_to_existing: Vec<Option<usize>> = vec![None; new_cards.len()];
    let mut existing_matched = vec![false; existing.len()];

    for (new_index, card) in new_cards.iter().enumerate() {
        if let Some(existing_index) = find_first_matching(&existing, &existing_matched, |row| {
            row.kind == card.kind.as_str()
                && row.cloze_index == card.cloze_index
                && row.content_hash == card.content_hash
        }) {
            new_to_existing[new_index] = Some(existing_index);
            existing_matched[existing_index] = true;
        }
    }

    for (new_index, card) in new_cards.iter().enumerate() {
        if new_to_existing[new_index].is_some() {
            continue;
        }
        if let Some(existing_index) = find_first_matching(&existing, &existing_matched, |row| {
            row.kind == card.kind.as_str()
                && row.cloze_index == card.cloze_index
                && row.front_hash == card.prefix_hash
        }) {
            new_to_existing[new_index] = Some(existing_index);
            existing_matched[existing_index] = true;
        }
    }

    for (new_index, card) in new_cards.iter().enumerate() {
        if new_to_existing[new_index].is_some() {
            continue;
        }
        if let Some(existing_index) = find_block_matching(&existing, &existing_matched, card) {
            new_to_existing[new_index] = Some(existing_index);
            existing_matched[existing_index] = true;
        }
    }

    let cards_orphaned = existing
        .iter()
        .enumerate()
        .filter(|(index, row)| !existing_matched[*index] && row.status == CARD_ACTIVE)
        .count() as i64;

    let now_text = now.to_rfc3339();

    if existing.iter().any(|row| row.status == CARD_ACTIVE) {
        conn.execute(
            "UPDATE review_cards
             SET status = 'orphaned', orphaned_at = ?1, updated_at = ?1
             WHERE note_id = ?2 AND status = 'active'",
            params![now_text.as_str(), note_id],
        )
        .map_err(|e| db_error("释放活动卡片槽位", e))?;
    }

    let mut cards_created = 0_i64;
    let mut cards_updated = 0_i64;
    let mut cards_restored = 0_i64;

    for (new_index, card) in new_cards.iter().enumerate() {
        if let Some(existing_index) = new_to_existing[new_index] {
            let existing_row = &existing[existing_index];
            conn.execute(
                "UPDATE review_cards
                 SET front_md = ?1, back_md = ?2, content_hash = ?3, front_hash = ?4,
                     block_index = ?5, heading_path = ?6, status = 'active',
                     orphaned_at = NULL, updated_at = ?7
                 WHERE id = ?8",
                params![
                    card.front_md,
                    card.back_md,
                    card.content_hash,
                    card.prefix_hash,
                    card.block_index,
                    card.heading_path,
                    now_text.as_str(),
                    existing_row.id,
                ],
            )
            .map_err(|e| db_error("更新复习卡片", e))?;

            cards_updated += 1;
            if existing_row.status == CARD_ORPHANED {
                cards_restored += 1;
            }
        } else {
            let card_id = Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO review_cards
                    (id, note_id, kind, cloze_index, block_index, heading_path,
                     front_md, back_md, content_hash, front_hash, status, orphaned_at,
                     created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'active', NULL, ?11, ?11)",
                params![
                    card_id,
                    note_id,
                    card.kind.as_str(),
                    card.cloze_index,
                    card.block_index,
                    card.heading_path,
                    card.front_md,
                    card.back_md,
                    card.content_hash,
                    card.prefix_hash,
                    now_text.as_str(),
                ],
            )
            .map_err(|e| db_error("插入复习卡片", e))?;

            conn.execute(
                "INSERT INTO review_states
                    (card_id, phase, interval_days, reps, lapses, model_version, updated_at)
                 VALUES (?1, 'new', 0, 0, 0, ?2, ?3)",
                params![card_id, model_version, now_text.as_str()],
            )
            .map_err(|e| db_error("初始化复习状态", e))?;

            cards_created += 1;
        }
    }

    let orphans_purged = purge_expired_orphans(conn, note_id, now)?;

    Ok(ReviewSyncSummary {
        notes_scanned: 1,
        cards_created,
        cards_updated,
        cards_orphaned,
        cards_restored,
        orphans_purged,
    })
}

/// 独立包装入口：开启 `BEGIN IMMEDIATE` 事务后调用核心同步函数。
pub fn sync_note_cards_with_transaction(
    conn: &Connection,
    note_id: &str,
    content: &str,
    now: DateTime<Utc>,
) -> Result<ReviewSyncSummary, String> {
    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开启卡片同步事务", e))?;
    let summary = sync_note_cards(&transaction, note_id, content, now)?;
    transaction
        .commit()
        .map_err(|e| db_error("提交卡片同步事务", e))?;
    Ok(summary)
}

fn resync_notes(
    conn: &Connection,
    note_ids: Option<&[String]>,
    now: DateTime<Utc>,
) -> Result<ReviewSyncSummary, String> {
    let notes = load_notes(conn, note_ids)?;
    let mut total = ReviewSyncSummary::default();

    for (note_id, content) in notes {
        let part = sync_note_cards(conn, &note_id, &content, now)?;
        merge_summary(&mut total, part);
    }

    Ok(total)
}

/// 对全部笔记或指定笔记重跑核心同步，返回汇总摘要。
pub fn resync_all(
    conn: &Connection,
    note_ids: Option<&[String]>,
    now: DateTime<Utc>,
) -> Result<ReviewSyncSummary, String> {
    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开启卡片重建事务", e))?;
    let summary = resync_notes(&transaction, note_ids, now)?;
    transaction
        .commit()
        .map_err(|e| db_error("提交卡片重建事务", e))?;
    Ok(summary)
}

/// 首次启动时为旧库全部笔记回填卡片，并在同一事务中写入回填标记。
pub fn backfill_if_needed(conn: &Connection) -> Result<(), String> {
    let already_backfilled: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM app_settings WHERE key = ?1)",
            params![BACKFILL_SETTING_KEY],
            |row| row.get(0),
        )
        .map_err(|e| db_error("检查复习卡片回填标记", e))?;
    if already_backfilled {
        return Ok(());
    }

    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开启复习卡片回填事务", e))?;
    let now = Utc::now();
    resync_notes(&transaction, None, now)?;

    transaction
        .execute(
            "INSERT INTO app_settings (key, value, updated_at)
             VALUES (?1, '1', ?2)
             ON CONFLICT(key) DO UPDATE SET value = '1', updated_at = excluded.updated_at",
            params![BACKFILL_SETTING_KEY, now.to_rfc3339()],
        )
        .map_err(|e| db_error("写入复习卡片回填标记", e))?;

    transaction
        .commit()
        .map_err(|e| db_error("提交复习卡片回填事务", e))
}
