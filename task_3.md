 # 三项重点建设任务书（路线图 §3：单篇笔记历史与回收站 · AI 选文制卡 · 知识掌握度图谱）

> 依据文档：`docs/软件改进建议与版本路线图.md` §1 完整使用场景、§3（3.1–3.3）、§5、§6（v1.1–v1.3）与第一轮开发清单；`task_1.md`（云端备份）、`task_2.md`（学习助手）既有约定  
> 对应阶段：路线图 §3「三项重点建设」+ 第一轮开发清单中数据迁移与桌面全流程验收项  
> 版本：v1.0（2026-12-21）  
> 预计工期：约 13 人日（P0 0.5 + P1 5.0 + P2 3.5 + P3 3.0 + P4 1.0）  
> 状态：待开始  
> 说明：本文档不修改已完成的 2.1–2.3 与 `task_1.md` / `task_2.md` 历史任务。建议按 **P1（3.1）→ P2（3.2）→ P3（3.3）** 交付：回收站与历史快照先建立统一的隐藏/恢复与查询过滤基建，AI 制卡复用既有助手闸门/传输/卡片解析与回收站过滤，掌握度图谱读取同一口径的复习数据并在回收站过滤后统计。

---

## 阶段总览

| 阶段 | 实施任务 | 主要内容 | 对应路线图 | 人日 |
| --- | --- | --- | --- | --- |
| P0 方案确认与夹具 | C0 | 锁定默认约定、验收阈值、旧库 / 旧备份 / 多笔记测试夹具 | 前置 | 0.5 |
| P1 单篇笔记历史与回收站 | C1–C6 | 迁移 `007`、历史快照与合并策略、笔记回收站与全链路隐藏、回收站 / 历史前端、知识点与课程子树回收站（第二阶段）、备份与快照兼容 | 3.1 | 5.0 |
| P2 AI 选文制卡 | D1–D5 | 迁移 `008`、候选校验/查重/插入算法、生成服务与事件、应用/拒绝/撤销与冲突检测、笔记页弹窗与入口 | 3.2 | 3.5 |
| P3 知识掌握度图谱 | E1–E5 | 掌握度计算与证据口径、命令与复习队列作用域筛选、图谱开关/图例/徽标、详情证据与追溯跳转 | 3.3 | 3.0 |
| P4 集成与交付验收 | F1–F2 | 跨模块回归、旧库旧备份、桌面全流程验收、文档与路线图清单更新 | 第一轮开发清单 | 1.0 |
| **合计** | **C0–C6、D1–D5、E1–E5、F1–F2** | 三项重点建设首期 | | **约 13.0** |

建议交付顺序：**P0 → P1 的 C1–C4 / C6（先形成单篇历史与回收站闭环）→ C5（子树回收站）→ P2 → P3 → P4**。3.2 与 3.3 不依赖 C5 子树回收站前端，但依赖 C1 / C3 的迁移与过滤基建。

---

## 一、任务目标

### 1.1 3.1 单篇笔记历史与回收站完成后

1. 笔记在**导入覆盖、AI 改写、AI 制卡、恢复版本前**自动保留变更前快照；普通连续自动保存按 10 分钟窗口合并，不产生逐次保存的碎片版本；
2. 用户可在笔记页打开「历史版本」，比较任意两个版本或版本与当前稿，恢复前自动保留当前稿（`pre_restore`），恢复后正文、标题与复习卡片按保存 / 同步路径保持一致；
3. 删除笔记改为移入**单篇回收站**，默认保留 30 天（可调 1–365 天，仅对新删除生效）；回收站笔记从笔记列表、搜索、全局搜索 / 首页概览、AI 检索与引用、复习队列 / 统计 / 掌握度中隐藏，但笔记行、标签关系、卡片身份、复习状态与评分日志保留；
4. 恢复笔记后重新回到列表、搜索、AI 检索与复习队列，原有卡片学习进度仍在；来源已删除 / 已入回收站的旧引用仍按 2.1 口径提示来源失效，不回退到同知识点其他笔记；
5. 第二阶段支持知识点、课程整棵子树移入回收站并恢复：恢复冲突（父节点已删、同级重名、跨课程关联端点失效、原课程不存在等）在恢复前预览并选择处理方式；恢复使用原 ID，保留笔记、卡片与评分进度；
6. 数据库迁移 `007`、本地备份、云端快照（裁剪 / 指纹 / 旧快照恢复）兼容新旧数据库；旧库升级和旧备份恢复后自动具备新表，恢复单篇 A 的历史 / 回收站内容不影响笔记 B 的当前修改。

### 1.2 3.2 AI 选文制卡完成后

1. 用户选中一段笔记（1–4000 字），选择问答卡 / 挖空卡与期望数量（1–5 张），由所选提供方生成候选卡片；每张候选附原文依据（必须能在选中文字中核对），重复现有卡片或同批重复会被标出；
2. 候选以弹窗逐张预览、编辑、勾选或拒绝；确认后**只把勾选的候选**插入笔记选区所在块之后，原文选区保持不变；显示实际新增卡片数量，并允许撤销；
3. 生成期间原文发生变化时，应用前返回冲突提示且不修改原文；取消、超时、模型格式错误、未授权云端或未配置可用提供方时原文保持不变；未授权云端时手动制卡入口仍可用；
4. 复用 `task_2.md` 的提供方闸门、OpenAI 兼容 Chat 传输 / SSE 解析、取消与超时、候选卡片 Markdown 解析器与卡片同步逻辑；不改变 `chat_actions` 的既有类型约束，不新增对话 Agent 工具。

### 1.3 3.3 知识掌握度图谱完成后

1. 图谱工具栏增加「学习情况」开关（默认关闭），开启后用**可解释证据**为节点显示学习状态：`尚无卡片`、`数据不足`、`待复习`、`需要巩固`、`表现稳定`，并显示图例；关闭后恢复原有图谱视觉；
2. 学习状态不覆盖关联类型颜色，采用「图标 + 文字 + 颜色」组合；详情面板展示统计区间、直属 / 子树范围、近期总评分次数、选择「忘记」次数与占比、到期卡数、活跃卡数等证据，首期不展示不可解释的综合评分；
3. 首期只统计知识点直属活跃卡片；切换「含子知识点」时明确显示统计范围，并按子树内唯一卡片 ID 聚合，避免父节点 / 子节点重复累加同一张卡；
4. 节点操作可追溯：`尚无卡片` → 去笔记制卡；`数据不足` / `表现稳定` → 开始 / 继续学习（知识点限定复习队列或卡片列表）；`待复习` → 进入对应复习队列；`需要巩固` → 查看错卡、回看原文、进入复习队列；评分、撤销评分、笔记保存 / 删除 / 恢复 / 卡片变更后图谱重新拉取最新掌握度；
5. 回收站中的笔记、孤儿卡不进入掌握度统计；查看错卡可精确回看原文，继续沿用 2.1 的精确笔记跳转规则。

### 1.4 本期完成定义（DoD）

迁移 `007` / `008`、3.1 / 3.2 / 3.3 全部后端命令与事件、前端页面 / 弹窗 / store / service / 类型、测试夹具与自动化测试、桌面手工验收、使用说明与路线图清单更新全部完成；`cd src-tauri && cargo test`、`npm run test:unit`、`npm run build` 通过；按第九章手工验收通过并记录结果；无明文密钥、笔记正文、选中文字、提示词进入日志或错误信息。

---

## 二、范围与默认约定

### 2.1 本期包含

| 模块 | 内容 |
| --- | --- |
| 迁移与数据 | 追加 `007_note_history_trash.sql`（`note_versions`、`note_trash`、`trash_subtrees`）与 `008_ai_cards.sql`（`ai_card_proposals`）；`MIGRATIONS` 数组扩展至 8 个脚本；启动 / 恢复后清理过期回收站 |
| 笔记历史 | 保存前快照策略、10 分钟自动保存合并、手动保存重要版本、版本列表 / 详情 / 比较 / 恢复、每篇最多 50 个版本裁剪 |
| 笔记回收站 | 删除改为软删除入回收站；列表 / 搜索 / 首页 / 搜索命令 / 复习 / RAG / 引用 / 导出 / 同步过滤；恢复、彻底删除、清空、保留期限设置、到期自动清理 |
| 子树回收站（第二阶段） | 删除知识点 / 课程时保存子树 JSON 快照并物理删除可见数据；回收站列表、恢复冲突预览、带选项恢复、彻底删除、清空、共享保留期限 |
| AI 选文制卡 | `ai_card_proposals`、后台生成服务与事件、候选 JSON 校验、原文依据核对、重复检测、编辑后二次校验、仅插入勾选候选、冲突检测、实际新增数、撤销、拒绝 / 过期、云端闸门与手动兜底 |
| 掌握度图谱 | `review/mastery.rs` 聚合与状态规则、课程掌握度 / 节点详情命令、复习队列知识点作用域筛选、图谱开关 / 图例 / 徽标 / 详情面板 / 操作跳转、变更刷新 |
| 前端 | `/trash` 回收站页、`NoteHistoryDialog.vue`、`AiSelectionCardDialog.vue`、笔记页 / 图谱页 / 复习页入口与路由参数、store / service / types、纯函数工具与单测 |
| 兼容性与文档 | 本地备份、云端快照指纹与恢复兼容、旧库升级、旧备份恢复、使用说明与路线图清单更新 |

### 2.2 本期不包含

- 笔记正文的协同编辑、多人同步、附件 / 图片历史与增量同步（路线图 v1.2 / v2.0）；
- 历史版本的任意时间点回放、版本命名管理 / 手动删除单个版本、版本全文索引；版本比较仅提供行级差异；
- 回收站内容在线预览全文、按标签 / 课程筛选回收站、回收站自动到期通知 / 弹窗提醒；
- 已删除标签本身的恢复（标签不随笔记删除；只恢复仍存在的标签关系）；已删除关联类型的恢复；
- 子树回收站合并重复实体、跨课程关联自动重建到替代节点；冲突只提供预览与明确选项，不自动猜测；
- AI 制卡的多轮追问、批量跨多篇笔记、图片 / PDF 选区、挖空多个空位（每张候选仅一个挖空）、自动重试格式错误、生成历史列表页；
- 把 AI 制卡接入学习助手 Agent 工具集、聊天动作卡片 `chat_actions` 新类型；
- 掌握度综合评分、预测分数、知识理解度评估、子树汇总可视化新布局、跨课程图谱、学习路径推荐；
- 新增 Rust / 前端运行时依赖（包括 diff 库）。

### 2.3 默认约定（C0 最终确认并落盘，实施中不得静默变更）

| 编号 | 约定 |
| --- | --- |
| D1 | **迁移与幂等**：新增 `007_note_history_trash.sql`、`008_ai_cards.sql`，全部使用 `CREATE TABLE IF NOT EXISTS` / `CREATE INDEX IF NOT EXISTS` 与 `INSERT OR IGNORE`，不修改既有表结构（不使用 `ALTER TABLE ADD COLUMN`），启动与恢复可重复重放；`current_schema_version()` 变为 8。 |
| D2 | **历史快照来源**：`note_versions.source` 取 `auto`、`manual`、`import_overwrite`、`ai_update`、`ai_cards`、`pre_restore`。快照保存变更前的 `title`、`content` 及 `content_hash`；当前稿与最新快照内容 + 标题完全相同时不重复写入。 |
| D3 | **自动保存合并**：普通保存先尝试记录 `auto` 快照；若该笔记最新版本已是最新 10 分钟内产生的 `auto` 快照，则跳过新快照（连续输入合并为一次基线）。导入覆盖（`saveReason=import`）强制记录 `import_overwrite`；AI 改写 / AI 制卡 / 恢复版本前分别强制记录 `ai_update` / `ai_cards` / `pre_restore`；「保存当前为重要版本」直接记录当前稿为 `manual`（可附标签）。 |
| D4 | **版本保留与恢复**：每篇笔记最多保留 50 个版本；超出时优先裁剪最旧的 `auto` 版本，再裁剪最旧版本。恢复某版本前必须先插入当前稿的 `pre_restore` 快照，再在同一保存核心中更新标题 / 正文并同步卡片；恢复只影响目标笔记，不触碰其他笔记及其卡片。前端恢复前先 `flushSave()`，确保待保存草稿已落盘。 |
| D5 | **回收站存储**：`note_trash(note_id PK)` 作为软删除标记，保留 `notes` 行、`note_tags`、`review_cards`、`review_states`、`review_logs`。`delete_note` 改为移入回收站；彻底删除 / 清空 / 到期清理才物理 `DELETE FROM notes` 走外键级联。 |
| D6 | **隐藏范围**：`note_trash` 中的笔记必须从：`get_note`、`list_point_notes`、`list_notes` / `search_notes`、`commands/search.rs` 全局搜索与首页概览、`export_note_markdown`、复习概览 / 今日计数 / 队列 / 卡片列表 / 统计 / 下次到期 / 掌握度 / 孤儿清理扫描?（Orphan 清理仍可清理，但不计入统计）、RAG 检索与索引、AI 引用跳转中隐藏。指定 `noteId` 查找已入回收站笔记时，按来源失效处理（`resolve_point_note` 返回既有「来源笔记已失效或已被删除，请刷新后重试」），不得回退到同知识点其他笔记；仅给 `knowledgePointId` 时只选未入回收站的最新笔记。 |
| D7 | **回收站钩子与期限**：移入回收站提交后调用 `rag::hooks::on_note_deleted` 移除索引与脏源；恢复提交后调用 `rag::hooks::on_note_saved` 标记脏源并按既有策略唤醒索引。入回收站 / 恢复不做卡片同步（内容未变，卡片保持 `active` 及原状态 / 日志，仅被查询过滤）。保留期限存 `app_settings` 键 `trash.retention_days`，默认 30，允许整数 1–365；修改期限只影响**之后**的删除，既有条目的 `expire_at` 不重算。启动时、列出回收站前、清空前清理 `expire_at <= now` 的条目。 |
| D8 | **子树回收站**：`trash_subtrees` 以 JSON 快照保存完整子树后，在同一事务内物理删除原数据。知识点删除需收集全部后代替换 `ON DELETE SET NULL`，按自底向上顺序删除；课程删除走现有课程级联。快照包含：根 / 后代知识点、课程行（课程删除时）、所有关联笔记、笔记历史版本、笔记回收站标记、`note_tags`、`review_cards` / `review_states` / `review_logs`、涉及子树的 `knowledge_relations`。恢复使用原 ID，并在同一事务重建；父节点失效、同级重名、关联对端缺失、标签 / 课程缺失的处理见 §4.3。 |
| D9 | **AI 制卡边界**：首期仅支持笔记正文选区，长度 1–4000 字（按 Unicode 字符计），距当前保存版正文必须一致；选区偏移沿用编辑器 UTF-16 code unit，后端验证切片等于 `selectedText`；卡片类型 `basic` / `cloze`，数量 1–5，挖空候选必须恰好包含一个 `{{c1::...}}` 标记并解析为 1 张卡。 |
| D10 | **AI 制卡复用与存储**：生成使用独立后台任务与事件前缀 `ai-cards://`，复用 `task_2.md` 的提供方解析 / 云端闸门（要求 `capabilities.chat` 与 `streaming`，不要求 `tool_calling`）、Chat 传输与 SSE 聚合、取消、`timeout_ms`（缺省 60000）。首期不做 RAG 检索；提示词只包含笔记标题、选区类型 / 数量与选中文字。提案存 `ai_card_proposals`，不改 `chat_actions` 的 `CHECK` 约束，不新增 Agent 工具。 |
| D11 | **AI 制卡校验与冲突**：模型必须返回严格 JSON `{"cards":[...]}`；每张候选必须能经既有 Markdown 卡片解析器解析为恰好 1 张同类型卡；`evidence` 归一化空白后必须出现在选中文字中，否则标记 `evidence_verified=false` 且不可勾选。重复检测同时比较当前笔记活跃卡片 `front_hash` 与同批前序候选，标记重复但不自动删除，默认不勾选。格式错误不做自动重试，返回 `AI_CARD_FORMAT_INVALID`；取消 / 超时 / 失败不写笔记、不生成可用提案。应用时比较当前正文 SHA-256 与提案 `base_content_hash`，不一致返回冲突且不改原文。 |
| D12 | **AI 制卡插入与撤销**：后端在 Rust 中复刻 2.3 的选区制卡清洗与「选区所在块之后插入段落」规则（识别代码块、保留换行风格、清洗 `::` / `#card` / `{{`），按勾选顺序插入多个独立段落，原文选区保持不变。应用走事务内笔记保存 + 卡片同步并返回同步摘要；实际新增数 = `cards_created`，恢复数 = `cards_restored` 单独展示。撤销仅在笔记未入回收站且当前正文哈希等于应用后哈希时可用，恢复应用前正文并再次同步；笔记已变更时返回 `AI_CARD_UNDO_CONFLICT`，不覆盖用户新修改。 |
| D13 | **掌握度口径**：统计窗口为当前 `review_day_key` 起向前 7 个自然日（含当日，按既有日切小时与时区）；样本仅计**未入回收站的笔记**下的 `status='active'` 直属卡片及其评分日志，孤儿卡、回收站笔记卡片、子树外部卡片不计。状态优先级固定为：`no_cards` → `needs_consolidation` → `due` → `insufficient` → `stable`。阈值与状态见 §4.5，前后端共享同一组字段展示，不在前端重复推导状态。 |
| D14 | **子树统计去重**：`include_descendants=true` 时使用递归 CTE 收集子树并按卡片 ID 唯一聚合；每个节点的结果 DTO 明确携带 `scope: "direct" | "subtree"` 与窗口 / 阈值字段。父节点与子节点分别展示时允许各自包含同一张卡，但各自的证据必须写明统计范围，禁止把子节点聚合值再相加。 |
| D15 | **图谱集成**：`学习情况` 开关默认关闭，偏好存 `localStorage`；关闭时不请求 / 不显示掌握度层，不改变原有节点与关联边配色。徽标采用「图标 + 文字 + 状态色」且不覆盖关系类型色；图谱加载掌握度失败显示非阻塞提示与重试，不阻塞图谱本身。评分 / 撤销 / 笔记与卡片变更通过 `stores/mastery.ts` 的 `revision` 失效并在图谱可见且开关开启时重拉。 |
| D16 | **复习队列作用域**：`get_review_queue` 新增可选 `knowledgePointId` 与 `includeDescendants`（缺省 `false`，不传 `knowledgePointId` 即全局，保持既有行为）。带作用域时只缩小候选卡与返回计数 / `next_due_at` 的卡片池，**每日新卡 / 复习额度及今日已完成计数仍按全局计算**；响应带作用域信息，复习页显示「仅显示当前知识点（直属 / 含子知识点），每日额度仍为全局」提示及清除作用域按钮。 |
| D17 | **命令与命名**：Rust 模块落点：`src-tauri/src/commands/note_trash.rs`、`commands/note_history.rs`、`commands/trash_subtree.rs`、`commands/ai_cards.rs`、`review/history.rs`、`review/trash.rs`、`review/subtree_trash.rs`、`review/ai_cards.rs`、`review/mastery.rs`、`assistant/card_generation.rs`（复用传输 / 闸门）；模型 `models/notes.rs` / `models/ai_cards.rs` / `models/mastery.rs`；前端 `types/aiCards.ts`、`types/mastery.ts`、`services/noteTrash.ts`、`services/noteHistory.ts`、`services/aiCards.ts`、`services/mastery.ts`、`stores/mastery.ts`、`stores/aiCards.ts`、`utils/noteDiff.ts`、`components/notes/NoteHistoryDialog.vue`、`components/notes/AiSelectionCardDialog.vue`、`views/TrashView.vue`。输出 DTO 使用 snake_case（与 `models/review.rs` 一致），Tauri 命令入参沿用前端 camelCase 映射。 |
| D18 | **错误与隐私**：错误统一 `代码: 中文提示`；不把笔记正文、选中文字、提示词、模型原始响应、API Key 写入日志或错误串。提案将选中文字与候选 JSON 存本地 SQLite（随备份保存，属预期）；只有云端闸门通过且用户主动生成时才向所选提供方发送选中文字。 |
| D19 | **界面入口与路由**：新增 `/trash`（标题「回收站」，懒加载，非沉浸式），侧栏排序放在「复习」之后、「设置」之前（设置 order 顺延）；笔记页工具栏增加「历史版本」「AI 制卡」按钮；图谱页工具栏增加「学习情况」开关与图例，详情面板增加掌握度区块。复习页解析路由参数 `tab`、`course`、`point`、`scope=direct|subtree`，非法值忽略。 |

---

## 三、现状与可复用资产

### 3.1 现有实现要点（已核对）

| 领域 | 现状 | 复用 / 注意 |
| --- | --- | --- |
| 迁移 | `db/mod.rs` 维护 `MIGRATIONS` 数组（001–006），每次启动和恢复后 `initialize_database_at` 重放 | 新迁移必须幂等；启动维护在 `review::sync::backfill_if_needed` 前后顺序需测试 |
| 笔记保存 / 删除 | `commands/note.rs`：`save_note_in_transaction` 更新笔记并调用 `review::sync::sync_note_cards`；`save_note_with_hooks` 提交后调用 `hooks::on_note_saved`；`delete_note_with_hooks` 目前物理删除并调用 `on_note_deleted`；`resolve_point_note` 已实现 2.1 精确 noteId + 失效提示 | 保存核心需扩展为可返回 `ReviewSyncSummary` 并可指定历史策略；删除改为回收站；所有查询加回收站过滤 |
| Markdown 导入 | `MarkdownImportDialog.vue` 通过 `notesApi.saveNote` 覆盖当前笔记 | 导入调用传 `saveReason='import'`，触发 `import_overwrite` 快照 |
| AI 改写 | `assistant/actions.rs` 的 `apply_update_note` / `undo_update_note` 通过 `note::save_note_in_transaction` + hooks，并保存 `undo_json` | 传入 `ai_update` 历史策略；保持现有冲突检测与撤销行为 |
| 复习卡片 | `review/markdown.rs` 解析 `#card` / `#card/cloze`；`review/sync.rs` 的 `sync_note_cards` 按内容 / 前缀 / 块匹配保留卡片身份与状态；孤儿保留 30 天；`ReviewSyncSummary` 含 `cards_created/updated/orphaned/restored/orphans_purged` | AI 候选必须经同一解析器验证；应用 / 撤销复用同步并读取摘要；回收站笔记需从所有复习查询排除，但不改变卡片状态 |
| 复习队列 / 统计 | `review/queue.rs` 的 `today_review_counts`、`get_review_queue`、`next_due_at`；`review/stats.rs` 的概览 / 每日 / 预测 / 阶段统计；`review_logs` 有 `rating`（1=Again）、`day_key`、`reviewed_at` | 增加回收站过滤；掌握度复用 `review_day_key` / `TimeZoneSpec` 与 `review_settings`；队列增加作用域过滤而不改额度语义 |
| 搜索与首页 | `commands/search.rs` 直接查询 `notes`；`commands/note.rs::list_summaries` 供笔记库与搜索；首页概览统计笔记数 / 最近编辑 | 全部需要排除 `note_trash`；知识点 `note_count` 也应只计活跃笔记 |
| RAG 钩子 | `rag/hooks.rs` 的 `on_note_saved` / `on_note_deleted` 维护脏源、stale 与自动索引；检索 / 索引扫描笔记 | 入回收站调用删除钩子、恢复调用保存钩子；索引扫描任务本身也应额外过滤回收站笔记，防止重建索引时把回收站笔记重新索引 |
| 备份 / 云快照 | 本地备份 `VACUUM INTO` + 基础 6 表校验；云端 `snapshot.rs` 复制整库、`prune_snapshot` 仅删除 RAG 派生表与云本地表、`CORE_REQUIRED_TABLES` / `SOURCE_REQUIRED_TABLES` / `FINGERPRINT_TABLES` 固定表清单；`restore.rs` 拒绝 `meta.schema_version > current_schema_version()`，恢复后 `initialize_database_at` 重放迁移 | 新业务表随整库天然进入快照；将其加入 `FINGERPRINT_TABLES` 使内容变化触发新快照；**不要**加入 `CORE_REQUIRED_TABLES` / `SOURCE_REQUIRED_TABLES`，否则旧快照会因缺表被拒；旧快照恢复后迁移自动建新表 |
| 助手传输 / 闸门 | `assistant/gate.rs`（提供方解析、云端授权 / 凭据 / 开关闸门）、`assistant/transport.rs`（OpenAI 兼容 Chat 流式 SSE、取消、超时、错误映射）、`AssistantService` 的后台线程与事件模式、`ChatTransport` 可注入 Mock | AI 制卡复用闸门与传输，不复制协议实现；事件监听避免启动竞态 |
| 2.3 选区制卡 | `src/utils/review.ts` 的 `buildSelectionCardPlan`、`canApplySelectionCardPlan`、`isSelectionCardPreviewConfirmable` 与清洗 / 插入辅助（`sanitizeBasicFront`、`sanitizeBasicAnswer`、`escapeCardTagTokens`、`escapeClozeBraces`、`insertParagraphAt` 等）；`SelectionCardPreviewDialog.vue` 与 `NoteWorkspace.vue` 的选区捕获 / 撤销横幅 | AI 制卡沿用相同 Markdown 约定与插入位置规则，后端 Rust 侧实现等价逻辑并用测试对照；可复用预览渲染与弹窗样式 |
| 图谱 | `GraphView.vue` 工具栏 / 布局切换 / 筛选；`GraphCanvas.vue` 生成 VueFlow 节点与关系计数；`GraphNode.vue` 徽标 / 计数；`GraphDetailPanel.vue` 统计、关联、快捷去笔记；`stores/graph.ts`；`types/index.ts` 的 `GraphPoint` / `GraphNodeData` | 学习情况开关与徽标加在节点层，保留关联类型色；详情面板增加掌握度区块与操作；不改变现有布局算法 |
| 复习前端 | `ReviewView.vue` 四个 tab（today/cards/stats/settings）；`strores/review.ts` 的评分 / 撤销 / 队列；`ReviewCardBrowser.vue` 支持 course/keyword/status/phase 筛选；`noteNav.open` 精确跳转 | 增加路由 query 解析、队列作用域参数与筛选提示；撤销 / 评分成功后触发掌握度失效 |

### 3.2 已有测试资产

- 前端：`npm run test:unit`（当前 28 个测试文件 / 338 项测试）；已有 `utils/__tests__/review.test.ts`、`stores/__tests__/notes.test.ts`、`src/services/__tests__/review.test.ts`、`utils/__tests__/assistantCitations.test.ts` 等。
- Rust：`cargo test`；已有 `commands/note.rs` 保存 / 删除 / 引用解析测试、`review/{markdown,sync,queue,stats}_tests.rs`、`backup` 旧备份恢复测试、`cloud_backup/{snapshot,service,restore}_tests.rs`、`assistant` Mock 传输 / 动作测试。

---

## 四、核心行为规约

### 4.1 单篇笔记历史版本（3.1 第一阶段）

1. **捕获时机**
   - 普通保存 / 自动保存：更新前读取旧 `title/content`，按 D3 尝试写 `auto` 快照；
   - Markdown 导入覆盖：前端调用 `save_note` 带 `saveReason: "import"`，保存前强制写 `import_overwrite`；
   - AI 改写（`apply_update_note`）：保存前强制写 `ai_update`；其撤销恢复旧内容前同样保留当前稿（按 `ai_update` 或 `pre_restore`，实现统一为 `pre_restore`，避免撤销丢稿）；
   - AI 制卡应用：插入前强制写 `ai_cards`；撤销时先记录当前稿为 `pre_restore` 再恢复；
   - 恢复历史版本：无论目标版本是否与当前稿相同，先写 `pre_restore`（若与最新快照完全相同则按 D2 去重），再更新；
   - 手动「保存当前为重要版本」：`create_note_version` 记录当前**已保存**正文为 `manual`，可带 1–40 字标签；前端调用前先 `flushSave()`。
2. **去重与合并**：若待写入快照的 `title + content` 与最新一条快照相同则跳过；`auto` 合并规则见 D3。新建笔记没有旧内容时不写快照。
3. **裁剪**：每次写入后按 D4 保留最新 50 条：超过 50 时先删最旧的 `auto`，仍超再删最旧（含 `manual` / 强制快照；UI 需提示保留上限）。
4. **比较**：`get_note_version` 返回 `title` 与 `content`。前端差异工具 `utils/noteDiff.ts` 做行级 LCS diff（输出 `equal/add/remove` 行），支持选择左侧版本（含「当前稿」虚拟项）与右侧版本；空行与 CRLF 归一化后比较；无差异显示「内容一致」。比较弹窗展示双方标题、来源、时间、字数与差异行。
5. **恢复**：后端校验笔记存在且未入回收站（回收站内返回 `NOTE_IN_TRASH`）、版本属于该笔记；记录 `pre_restore` 快照后，在事务内更新 `notes.title/content/updated_at`，同步卡片、提交后调用 `on_note_saved`；返回 `{ note, sync, pre_restore_version_id }`。前端用返回笔记覆盖 `note` / `draft.title` / `draft.content`、清除脏状态并提示「已恢复到该版本，恢复前内容已保存为历史版本」；不改变其他笔记。

### 4.2 单篇笔记回收站（3.1 第一阶段）

1. **入回收站**：`delete_note(noteId)` 在事务内校验笔记存在且未入回收站，写入 `note_trash(note_id, deleted_at, expire_at)`（`expire_at = deleted_at + retention_days`）；不删除任何关联行；提交后调用 `rag::hooks::on_note_deleted`。重复删除已入回收站的笔记按幂等成功处理。
2. **隐藏查询清单**（新增公共 SQL 片段 / 查询条件，逐处落实并测试）：
   - 笔记：`get_note`（指定已回收 noteId 视为失效）、`resolve_point_note`（精确 noteId 已回收返回既有失效错误，不回退；仅知识点时只选活跃笔记）、`list_point_notes`、`list_summaries` / `list_notes` / `search_notes`、`export_note_markdown`（返回 `NOTE_IN_TRASH`）、`get_dashboard_overview`、`commands/search.rs` 全局搜索；
   - 知识点 / 课程：`note_count` 等统计只计活跃笔记；
   - 复习：`today_review_counts`、`get_review_queue`（含作用域版本）、`next_due_at`、`get_review_overview`、`get_review_stats`、`list_review_cards`、`get_note_review_summary`、`preview` / 评分不限（队列已不含回收站卡）、掌握度、孤儿清理扫描（可清理孤儿，但不得把回收站卡片标为 orphaned）；
   - RAG：`on_note_deleted` 清理索引；所有索引重建 / 增量扫描 / 检索候选查询增加 `note_trash` 排除（防止重建时重新索引）；AI 引用跳转沿用 2.1 失效提示。
3. **恢复**：`restore_note_from_trash(noteId)` 校验在回收站中；删除 `note_trash` 行，提交后调用 `rag::hooks::on_note_saved`，返回完整 `Note`；内容不变故不重新同步卡片，卡片、状态、日志原样回到队列 / 统计 / 掌握度。若原知识点 / 课程已被删除，笔记行会随外键级联不存在，恢复返回 `TRASH_ITEM_NOT_FOUND`。
4. **彻底删除 / 清空**：`purge_note_from_trash` 仅允许回收站中笔记：物理删除 `notes` 行（级联标签关系、版本、回收站标记、卡片 / 状态 / 日志），提交后再次调用 `on_note_deleted`（幂等）；`empty_trash` 清空全部过期与未过期回收站笔记及子树快照，返回 `{ notes_purged, subtrees_purged }`，逐项物理删除并清理 RAG 钩子。
5. **保留期限**：`get_trash_settings` / `update_trash_settings(retentionDays)` 读写 `app_settings` 键 `trash.retention_days`，范围 1–365；修改只影响后续删除（D7）。`initialize_database_at` 与回收站列表 / 清空前调用 `purge_expired_trash(now)`；测试函数显式传 `now`，不读系统时钟。回收站列表返回 `remaining_days`（向上取整，已过期为 0）。
6. **前端**：笔记工作区删除当前笔记成功后清空当前选择并刷新知识点笔记列表，显示提示「已移入回收站，可保留 N 天内恢复」与「查看回收站」入口；`/trash` 页「笔记」页签显示课程 / 知识点 / 标题 / 删除时间 / 到期时间 / 剩余天数 / 活跃卡片数，提供恢复、彻底删除（二次确认）、清空回收站（二次确认，注明不可恢复），顶部显示保留期限设置与说明「新期限对之后删除的笔记生效」。恢复后若当前页面知识点匹配则刷新笔记列表；旧引用不跳转逻辑保持 2.1 测试。

### 4.3 课程与知识点子树回收站（3.1 第二阶段）

1. **删除拦截**：`delete_knowledge_point` / `delete_course` 在当前事务中先校验存在，收集快照 JSON（格式版本 1，字段完整，含 `notes`、`note_versions`、`note_trash`、`note_tags`、`review_cards`、`review_states`、`review_logs`、`knowledge_points`、`knowledge_relations` 与课程行）；写入 `trash_subtrees(id, entity_type, root_id, course_id, parent_id, root_title, deleted_at, expire_at, format_version, snapshot_json, created_at)`，随后物理删除可见数据：
   - 知识点：递归收集子树 ID，按后代优先删除 `knowledge_points`，并删除对应笔记（级联卡片 / 版本 / 回收站 / 标签关系 / 关联）；不使用仅删根节点依赖 `parent_id ON DELETE SET NULL`；
   - 课程：删除 `courses` 行，既有外键级联知识点 / 笔记 / 卡片 / 关联；只快照当前仍存在的子树，不递归处理该课程下此前已单独入回收站的知识点快照（其恢复要求原课程存在，先恢复课程后仍可恢复）。
   - 提交后对快照内全部笔记调用 `on_note_deleted`（收集 note id 列表，去重）。
2. **回收站列表**：`list_trash_subtrees` 返回 `batch_id`、`entity_type`、`root_id`、`root_title`、`course_id`、`course_name`（从快照或现存课程读取；课程已删则空）、`parent_id`、`deleted_at`、`expire_at`、剩余天数、笔记数、卡片数、关联数；`/trash` 页「知识点与课程」页签与笔记页签共享保留期限设置。
3. **恢复冲突预览**：`get_trash_subtree_restore_preview(batchId)` 在只读连接解析快照并检查：
   - 原课程是否仍存在（知识点）；原父节点是否仍存在 / 是否在同批快照内；
   - 目标层级下是否存在同名同级知识点（重名列表）；
   - 关联两端：同批内部关联、外部端点仍存在关联、外部端点已失效关联数量；
   - 标签仍存在的 `note_tags` 数、缺失标签数；卡片 / 评分 / 笔记数。
4. **带选项恢复**：`restore_trash_subtree(batchId, options)`，`options` 字段：
   - `parentId?: string | null`：仅知识点使用。原父节点存在时默认原父节点（不传或传原父节点 ID）；原父节点失效或用户选择「恢复为根节点」传 `null`（挂在原课程根下）；也可传同课程现存知识点 ID 作为新父节点（校验该点存在、属于原课程、不在本次恢复快照内，UI 提供选择器）。**锁定**：知识点恢复不迁移到其他课程；原课程不存在时无论 `parentId` 取值均返回 `TRASH_RESTORE_CONFLICT: 原课程已不存在，无法恢复该知识点`，需先恢复课程或彻底删除；
   - `onDuplicateTitle: "keep" | "rename"`：同级重名时可选保留或自动改名为 `原标题（已恢复）`，若仍重名依次追加 `（已恢复 2）`…；默认 `keep`，不得静默改名；
   - `skipMissingRelations: true`（固定行为）：两端不存在的关联跳过并计入 `skipped_relations`；同批内部关联与外部仍存在端点的关联全部恢复。返回前预览须明确展示将跳过的数量，用户确认后恢复。
5. **恢复事务**：校验快照未过期（过期返回 `TRASH_ITEM_NOT_FOUND`）→ 再执行一次预览校验，冲突未解决返回 `TRASH_RESTORE_CONFLICT` → 单事务按 FK 顺序插入课程（若课程快照）、知识点（先父后子、应用改名）、笔记（含历史与回收站标记）、`note_tags`（仅现存标签）、`review_cards` / `review_states` / `review_logs`（原 ID，保留评分与状态）、关联（仅两端存在）→ 删除 `trash_subtrees` 行 → 提交 → 对恢复笔记调用 `on_note_saved`；返回 `{ restored_points, restored_notes, restored_cards, restored_relations, skipped_relations, renamed_root, root_id }`。不调用卡片同步，避免重建时改变块索引与卡片身份。
6. **彻底删除**：`purge_trash_subtree(batchId)` 仅删除快照行；`empty_trash` 一并清理。RAG 在删除时已清理，恢复时重新标记脏源。
7. **UI**：子树列表项点击「恢复」先请求预览，弹窗列出冲突与选项（父节点失效 / 同级重名 / 将跳过关联 / 原课程缺失阻断），确认后调用恢复并刷新回收站、知识点树 / 图谱 / 课程列表；彻底删除须二次确认。

### 4.4 AI 选文制卡（3.2）

1. **入口与选区**：`NoteWorkspace` 工具栏在现有手动制卡按钮旁增加「AI 制卡」；点击时若当前无选区，提示「请先在正文中选中要制卡的文字」且不打开弹窗；有选区则先 `await flushSave()`，将 `noteId`、保存后的正文内容哈希、选区 UTF-16 偏移、选中文字传入弹窗。取消 / 失败 / 关闭弹窗必须恢复焦点、选区和滚动位置，且不修改正文。
2. **请求输入**：`StartAiCardGenerationInput { noteId, selectionStart, selectionEnd, selectedText, cardKind: "basic" | "cloze", requestedCount: 1..5, providerId?: string }`。后端校验：
   - 笔记存在且不在回收站；
   - `0 <= selectionStart < selectionEnd <= content.length`（按 UTF-16 长度校验），切片严格等于 `selectedText`，字符数（Rust `chars().count()`）1–4000；保存态正文与前端发送的哈希一致（前端可传 `baseContentHash`，后端重新计算当前正文 SHA-256 比对，不一致返回 `AI_CARD_SELECTION_INVALID: 笔记已更新，请重新选择文字`）；
   - 提供方：未传则取 `chat.default_provider_id`；解析 / 启用 / 能力 / 凭据 / 云端授权闸门复用 `assistant/gate.rs`；`openai_compatible` 必须满足 `chat.cloud_enabled`、凭据存在、`privacy.cloud_consent_at` 非空、`capabilities.chat` 与 `streaming`；`ollama` 仅校验启用与 `chat` / `streaming`；`local_onnx` 拒绝。闸门失败不发起网络请求、不写提案、不写笔记。
3. **后台任务与事件**：
   - `start_ai_card_generation` 创建 `job_id`，在后台线程用独立数据库连接与所选提供方调用 Chat 传输（流式聚合最终文本，不向事件推送模型原文），登记到内存任务表；同一 `note_id` 同时最多 1 个生成任务，重复启动返回 `AI_CARD_JOB_ACTIVE`；
   - `cancel_ai_card_generation(jobId)` 设置取消标记；传输层取消或 `timeout_ms` 超时后任务结束，不生成提案、不写笔记；事件 `ai-cards://generation-finished` 负载 `{ job_id, note_id, status: "ready" | "cancelled" | "failed", proposal_id, error_code, error_message }`；取消 / 超时 / 格式错误均发 `failed` 或 `cancelled`（前端都只提示，不改正文）；
   - 成功后解析、校验候选，写入 `ai_card_proposals`（status `pending`，保存 `base_content_hash`、选区、选中文字、候选 JSON），事件返回 `proposal_id`；前端通过 `get_ai_card_proposal` 拉取完整候选视图。应用退出后内存任务丢失，不产生提案；启动时将遗留的 `pending` 提案按创建时间超过 24 小时标记 `expired`（或由应用 / 拒绝时清理）。
4. **模型提示词与响应**：系统提示词要求仅输出 JSON、不要 Markdown 代码围栏；要求恰好生成 `requestedCount` 张（允许少于请求数量但不得为 0）、每张 `evidence` 必须是选中文字中逐字连续摘录、避免与给定已有卡片重复；用户消息包含笔记标题、选中文字、类型、数量。响应 JSON：
   - 问答卡：`{ "type": "basic", "front": "问题", "back": "答案", "evidence": "原文依据" }`
   - 挖空卡：`{ "type": "cloze", "text": "包含 {{c1::答案}} 的完整句子/段落", "evidence": "原文依据" }`
   - 顶层必须为 `{"cards":[...]}`；`cards` 必须为非空数组；超过请求数量时截断到前 `requestedCount` 张并附带诊断；每个候选独立校验，无效候选丢弃并附诊断；有效候选为 0 返回 `AI_CARD_FORMAT_INVALID: 模型返回的卡片格式无效`。不做自动重试。
5. **候选构建与校验**（`review/ai_cards.rs`，与前端渲染 / 2.3 规则一致）：
   - 清洗规则复用 2.3 等价值：问答 `front` 去换行转空格、trim、顶层 `::` 替换为 `：：` 并转义 `#card` 标记（`sanitizeBasicFront` 等价），`back` 折叠换行为空格并转义 `#card` 标记（`sanitizeBasicAnswer` 等价）；规范段落 `${front} :: ${back} #card`，经 `parse_note_cards` 验证恰好产出 1 张 `basic` 卡且无 error 诊断；
   - 挖空 `text` 去首尾空白、拒绝空行 / 围栏 / 顶层 `#card` 标记，必须恰好有一个 `{{c1::答案}}` 标记（`cloze_index = 1`），不含其他 `{{c*::...}}` 标记；规范段落 `${text} #card/cloze`，解析验证恰好 1 张 `cloze` 卡且无 error 诊断；
   - `evidence` 去首尾空白并折叠连续空白后，必须在同样归一化的选中文字中找到，否则 `evidence_verified = false`；后端应用时再次校验，未通过不可应用；
   - 生成每张候选的渲染预览 `front_md` / `back_md`（经解析器得到）与诊断；生成 `front_hash` 与当前笔记 `review_cards`（`status='active'`）比较标记 `duplicate_of_card_id` / `duplicate_of_front_md`，同批前序候选同 `front_hash` 标记 `duplicate_of_index`；重复候选仍可被用户主动勾选，但默认不勾选；`evidence_verified=false` 的候选禁用勾选。
   - 应用前校验前端传回的编辑结果：重新清洗 / 解析 / 依据核对；任何无效返回 `AI_CARD_SELECTION_INVALID: 候选卡片校验失败：...`，整批不写。
6. **应用（确认）**：
   - `apply_ai_card_proposal(proposalId, selections)`：`selections` 为 `[{ candidate_index, kind, front?, back?, text?, evidence? }]`，至少 1 项；索引必须属于提案且不重复；同一批最终候选去重校验，完全相同的规范段落重复提交返回 `AI_CARD_SELECTION_INVALID`（允许相似但不同内容）；按 `candidate_index` 升序排列插入（保持预览顺序）；
   - 事务内读取最新笔记：不存在 / 已在回收站 → `NOTE_TRASHED` / `AI_CARD_PROPOSAL_STATE`；正文 SHA-256 ≠ `base_content_hash` → `AI_CARD_PROPOSAL_CONFLICT: 原文已发生变化，请重新生成卡片`，不修改原文；提案状态必须 `pending`，否则 `AI_CARD_PROPOSAL_STATE`；
   - 生成规范段落列表；计算选区 `[selectionStart, selectionEnd)` 所在块结束后的插入偏移（与 2.3 `findBlockInsertionOffset` 等价：选区位于代码块 / 普通段落 / 列表等块时插入到该块后；保留原文换行风格 `\r\n` / `\n`；段落间空行分隔）；原文内容完全保留，仅插入新段落；
   - 记录 `ai_cards` 变更前快照；在事务内调用返回 `ReviewSyncSummary` 的保存核心更新笔记并同步卡片；写入提案 `status='applied'`、`applied_content_hash`、`applied_candidates_json`、`result_json`（插入数 / 实际同步摘要）、`undo_json`（`previous_content`、`applied_content`、`previous_title`）；提交后调用 `on_note_saved`；
   - 返回 `{ note, proposal_id, inserted_count, actual_new_count, restored_count, sync, undo_available: true }`，其中 `actual_new_count = sync.cards_created`、`restored_count = sync.cards_restored`；前端用 `note` 更新笔记 store 并标记已保存、清空相关草稿脏状态（若期间用户又编辑导致草稿与正文不同，前端应用前先再次 `flushSave` 或提示冲突，后端哈希校验兜底）；
   - 成功后关闭 AI 弹窗，显示横幅「已插入 N 张卡片，实际新增 M 张复习卡（恢复 K 张）」；M=0 时明确「未新增复习卡（可能与现有卡片合并或重复）」，提供「撤销」按钮。
7. **拒绝 / 撤销 / 过期**：
   - `reject_ai_card_proposal(proposalId)` 仅允许 `pending → rejected`，不改笔记；用户取消弹窗 / 关闭时尽力调用；
   - `undo_ai_card_proposal(proposalId)` 要求提案 `applied`、笔记未入回收站、当前正文 SHA-256 等于 `applied_content_hash`；否则 `AI_CARD_UNDO_CONFLICT: 笔记内容已变化，无法自动撤销本次制卡`。通过后记录当前稿 `pre_restore` 快照，在事务内恢复 `previous_content`（标题不变），同步卡片，提案置 `undone`，提交后 `on_note_saved`，返回 `{ note, sync }`；前端更新笔记并刷新横幅提示；
   - 生成失败 / 取消 / 超时 / 格式错误：不创建可用提案，不修改笔记。
8. **无授权 / 无提供方兜底**：弹窗提供方区域显示当前可用性；提供方列表为空或云端未授权时，仍允许查看手动制卡按钮与「先选手动制卡」按钮（关闭 AI 弹窗并恢复选区，调用现有 2.3 手动预览）；生成按钮在无可用提供方时禁用并展示原因文案，不发起网络请求。

### 4.5 知识掌握度图谱（3.3）

1. **聚合输入**：读取 `review_settings`（日切小时、时区由命令传 `TimeZoneSpec::System`）、当前时刻 `now`、课程 / 知识点树；统计「活跃直属卡片」= `review_cards rc JOIN review_states rs JOIN notes n JOIN knowledge_points kp`，条件 `rc.status='active' AND n` 不在 `note_trash`（子树回收站已物理删除，无需额外判断）；`include_descendants=true` 时用递归 CTE 将 `kp.id IN subtree(point_id)` 作为集合，按 `rc.id` 去重聚合。
2. **证据字段**（`MasteryEvidence`）：
   - `active_card_count`（活跃卡数）、`due_card_count`（`phase != 'new' AND due_at <= now` 的数量，含 learning / relearning / review）、`new_card_count`（`phase='new'`）、`reviewed_card_count`（有至少 1 条评分日志的去重卡数）；
   - `total_reviews`（活跃卡全部日志数）、`recent_reviews`（窗口内总评分次数）、`recent_again_count`（窗口内 `rating=1` 次数）、`recent_again_rate`（`recent_reviews=0` 时为 0，否则 `again/total`）、`last_reviewed_at`（可空）；
   - 统计区间：`window_days=7`、`window_start_day`、`window_end_day`（`review_day_key` 值）、`computed_at`（`now` RFC3339）；
   - 附阈值常量（`min_reviews_for_stable=6`、`recent_again_min=2`、`recent_again_force=3`、`recent_again_ratio=0.25`、`window_days=7`）随结果返回，供界面解释。
3. **状态优先级与规则**（严格按顺序求值，命中即返回）：
   1. `no_cards`（尚无卡片）：`active_card_count = 0`；
   2. `needs_consolidation`（需要巩固）：`recent_again_count >= 2` 且（`recent_again_count >= 3` 或 `recent_again_count / max(recent_reviews, 1) >= 0.25`）；
   3. `due`（待复习）：`due_card_count > 0`；
   4. `insufficient`（数据不足）：`total_reviews < 6`；
   5. `stable`（表现稳定）：其余情况（`total_reviews >= 6` 且无满足阈值的近期遗忘，且当前无到期卡）。
   - 说明：优先级保证「近期多次忘记」即使样本较少也优先提示巩固；`needs_consolidation` 即使存在到期卡也显示巩固状态，证据中仍展示 `due_card_count`，详情面板操作同时提供「进入复习队列」；状态阈值集中在后端常量，不在前端重复判断。
4. **课程掌握度接口**：`get_course_mastery(courseId, includeDescendants?: boolean, now?)` 返回 `{ course_id, scope: "direct" | "subtree", window_days, thresholds, points: MasterySummary[] }`，`points` 覆盖课程内全部知识点（含子树中每个点各一条，按树顺序）；无卡片知识点也返回 `no_cards`。
5. **节点详情接口**：`get_point_mastery_detail(pointId, includeDescendants?: boolean, now?)` 返回 `{ summary: MasterySummary, scope, daily: [{ day_key, total, again }]（连续 7 天含当日，无日志补 0）, weak_cards: MasteryCardItem[], due_cards: MasteryCardItem[] }`：
   - `weak_cards`：当前统计范围内活跃卡片中，窗口内存在至少 1 次 `rating=1` 的卡片，按窗口内忘记次数降序、最近评分时间降序取前 20；字段 `card_id`、`note_id`、`knowledge_point_id`、`knowledge_point_title`、`note_title`、`front_md`、`phase`、`due_at`、`recent_again_count`、`recent_reviews`、`total_reviews`、`last_reviewed_at`；
   - `due_cards`：`phase != 'new' AND due_at <= now` 的活跃卡按 `due_at` 升序取前 20；字段同上；
   - 不存在的知识点返回 `MASTERY_POINT_NOT_FOUND: 知识点不存在或已删除`。
6. **复习队列作用域**：`get_review_queue(limit, knowledgePointId?, includeDescendants?, now?, timezone?)`：
   - 无 `knowledgePointId` 时行为与既有完全一致；
   - 有 `knowledgePointId` 时校验知识点存在，所有候选 SQL（new / learning-relearning / review）追加笔记所属知识点范围条件（直属 `n.knowledge_point_id = ?`；子树 `n.knowledge_point_id IN (WITH RECURSIVE ...)`）；`counts` 中的到期 / 新卡可入队数基于作用域内候选池与全局剩余额度计算；每日 `new_done` / `review_done` / 剩余额度仍取自全局 `today_review_counts`；`next_due_at` 同样限定在作用域内；响应增加 `scope: { knowledge_point_id, include_descendants } | null`。
7. **变更失效**：新建 `stores/mastery.ts` 持有 `revision` 与 `invalidate()`；`stores/review.ts` 在 `submitReview` 成功 / `undoLastReview` 成功 / 评分队列重置等会改变复习数据的动作后调用；`stores/notes.ts` 在保存成功、删除、回收站恢复、版本恢复、AI 制卡应用 / 撤销后调用；`GraphView` 监听 `revision`，当学习情况开关开启且课程已选时重新拉取 `get_course_mastery`；切换课程 / 开关 / 统计范围也重新拉取。仅变更涉及当前课程时仍需重拉（课程过滤在查询层，数据量小，首期不做细粒度缓存）。
8. **节点操作与跳转**：
   - `no_cards`：「从笔记制卡」→ `/notes?point=<pointId>`（沿用 2.1 笔记定位；无笔记时笔记页展示空状态与新建入口）；若该点有笔记则打开及展示制卡工具栏；
   - `insufficient`：「开始学习」→ `/review?tab=today&point=<pointId>&scope=direct|subtree`；
   - `due`：「进入复习队列」→ 同上带 `scope`；
   - `needs_consolidation`：「查看错卡」→ 详情面板展开 / 滚动到错卡列表；「回看原文」→ 每条错卡调用 `noteNav.open(card.knowledgePointId, card.noteId)` 精确打开笔记（2.1 规则）；「进入复习队列」→ 同上；
   - `stable`：「查看趋势」→ 详情面板展开 7 日评分 / 遗忘趋势；「继续学习」→ 同上带作用域队列；
   - 详情面板「查看全部卡片」可选：跳转 `/review?tab=cards&course=<courseId>&point=<pointId>`（首期 ReviewCardBrowser 只需预填课程筛选与关键词，不强制新增知识点筛选 UI；若实现则标明作用域）。

### 4.6 界面状态与错误处理

- 历史版本、回收站、AI 制卡、掌握度所有异步操作显示 loading / 空态 / 错误态与重试；错误按 `parseRagError` 同款规则解析 `CODE: 消息` 并保留可读中文。
- AI 制卡冲突（原文变化）不自动覆盖、不自动合并；弹窗展示冲突原因与「重新生成」「取消」。
- 删除 / 彻底删除 / 清空回收站 / 恢复冲突全部二次确认；不可逆操作文案明确。
- 图谱掌握度查询失败不影响关联图谱渲染；开关保持开启，显示「学习情况加载失败，重试」。
- 所有涉及正文内容的弹窗（历史比较、AI 候选）注意长文本滚动与无障碍，不因渲染 Markdown 外的用户文本产生 XSS（沿用 `renderMarkdown` 的安全配置；纯文本差异使用文本节点）。

---

## 五、数据模型与迁移

### 5.1 `007_note_history_trash.sql`

```sql
-- 单篇笔记历史版本
CREATE TABLE IF NOT EXISTS note_versions (
    id TEXT PRIMARY KEY,
    note_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    content TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    source TEXT NOT NULL CHECK (source IN (
        'auto', 'manual', 'import_overwrite', 'ai_update', 'ai_cards', 'pre_restore'
    )),
    label TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_note_versions_note_created
ON note_versions(note_id, created_at DESC);

-- 单篇笔记回收站标记（保留 notes 行及卡片 / 标签 / 日志）
CREATE TABLE IF NOT EXISTS note_trash (
    note_id TEXT PRIMARY KEY REFERENCES notes(id) ON DELETE CASCADE,
    deleted_at TEXT NOT NULL,
    expire_at TEXT NOT NULL,
    CHECK (expire_at >= deleted_at)
);
CREATE INDEX IF NOT EXISTS idx_note_trash_expire_at
ON note_trash(expire_at);

-- 课程 / 知识点整棵子树回收站快照
CREATE TABLE IF NOT EXISTS trash_subtrees (
    id TEXT PRIMARY KEY,
    entity_type TEXT NOT NULL CHECK (entity_type IN ('course', 'knowledge_point')),
    root_id TEXT NOT NULL,
    course_id TEXT,
    parent_id TEXT,
    root_title TEXT NOT NULL,
    deleted_at TEXT NOT NULL,
    expire_at TEXT NOT NULL,
    format_version INTEGER NOT NULL DEFAULT 1,
    snapshot_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    CHECK (expire_at >= deleted_at)
);
CREATE INDEX IF NOT EXISTS idx_trash_subtrees_expire_at
ON trash_subtrees(expire_at);
CREATE INDEX IF NOT EXISTS idx_trash_subtrees_deleted_at
ON trash_subtrees(deleted_at DESC);

-- 回收站保留期限（app_settings 已在 003_rag_backend.sql 创建，含 updated_at NOT NULL）
INSERT OR IGNORE INTO app_settings (key, value, updated_at)
VALUES ('trash.retention_days', '30', '2026-01-01T00:00:00Z');
```

> 说明：`app_settings(key PRIMARY KEY, value NOT NULL, updated_at NOT NULL)` 在 `003_rag_backend.sql` 已创建，迁移顺序 003 早于 007；默认值也可由设置读取函数缺省兜底。迁移不建立 `note_trash` 到 `knowledge_points` 的外键，知识点删除通过 `notes` 级联处理。

### 5.2 `008_ai_cards.sql`

```sql
CREATE TABLE IF NOT EXISTS ai_card_proposals (
    id TEXT PRIMARY KEY,
    note_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    knowledge_point_id TEXT NOT NULL,
    selection_start INTEGER NOT NULL CHECK (selection_start >= 0),
    selection_end INTEGER NOT NULL CHECK (selection_end > selection_start),
    selected_text TEXT NOT NULL,
    card_kind TEXT NOT NULL CHECK (card_kind IN ('basic', 'cloze')),
    requested_count INTEGER NOT NULL CHECK (requested_count BETWEEN 1 AND 5),
    provider_id TEXT,
    model TEXT,
    base_content_hash TEXT NOT NULL,
    base_updated_at TEXT NOT NULL,
    candidates_json TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'applied', 'rejected', 'undone', 'expired')),
    applied_content_hash TEXT,
    applied_candidates_json TEXT,
    result_json TEXT,
    undo_json TEXT,
    error_message TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    decided_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_ai_card_proposals_note_status
ON ai_card_proposals(note_id, status, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_ai_card_proposals_status_created
ON ai_card_proposals(status, created_at);
```

### 5.3 迁移与启动行为

1. `src-tauri/src/db/mod.rs`：`MIGRATIONS` 追加 007、008；`current_schema_version() == 8`；若现有测试断言版本号或表清单，更新预期。
2. `initialize_database_at` 顺序：执行迁移 → `rag::settings::ensure_defaults` → `purge_expired_trash(now)`（笔记与子树，物理删除过期项，不依赖 AppHandle）→ 将超过 24h 的 `ai_card_proposals` `pending` 置 `expired` → `review::sync::backfill_if_needed` → `assistant::recovery::recover_interrupted_messages`。清理函数使用 `Utc::now()`，测试通过显式 `now` 的纯函数验证。
3. 旧库升级：已有 v6 数据库启动时创建三张表 / 提案表，已有笔记无历史版本（按需在首次变更时记录），回收站为空；不要求回填历史。
4. 幂等：重复执行迁移不报错、不重复插入 `trash.retention_days` 默认值。

### 5.4 备份与云端快照兼容

- 本地备份：`VACUUM INTO` 包含新表；`backup::REQUIRED_TABLES` 保持基础业务表不变，旧备份仍可恢复；恢复后 `initialize_database_at` 重放迁移建新表；新增回归测试：v6 旧备份恢复成功、新备份保留历史 / 回收站 / 提案数据、恢复单篇 A 不丢 B。
- 云端快照：
  - `CORE_REQUIRED_TABLES`、`SOURCE_REQUIRED_TABLES` **不新增**新表（避免旧快照缺表被拒绝）；
  - `FINGERPRINT_TABLES` 追加 `note_versions`、`note_trash`、`trash_subtrees`、`ai_card_proposals`（必须在迁移后表存在；旧快照恢复后迁移完再计算新指纹；升级后首次快照因表结构加入可能指纹变化并生成一次新快照，属预期，记录在测试 / 说明中）；
  - `prune_snapshot` 不裁剪新表；`RAG_DERIVED_TABLES` / `CLOUD_LOCAL_TABLES` 不变；旧快照 `schema_version <= 8` 恢复流程沿用现有 `restore.rs`，恢复后自动升级到 v8；
  - 测试：旧 v6 快照 meta 恢复成功、新快照包含新表且裁剪后保留、指纹对 `note_versions` / `note_trash` / `trash_subtrees` / `ai_card_proposals` 变更敏感（更新 `snapshot.rs` / `service_tests.rs` 表清单断言与夹具）。
- `table_counts` 仍统计基础业务表，不把回收站条目计入首页 / 备份概述的笔记总数；如需展示回收站数量由回收站接口单独返回。

---

## 六、后端接口契约

> 所有命令在 `src-tauri/src/lib.rs` 的 `generate_handler!` 注册；DTO 字段 snake_case；Tauri 入参前端 camelCase。以下列出主要命令，具体字段以 `models/` 为准。

### 6.1 笔记历史与回收站（3.1）

| 命令 | 入参 | 返回 | 行为 / 错误 |
| --- | --- | --- | --- |
| `save_note`（扩展） | 既有字段 + 可选 `saveReason`：`"auto"`（默认）\|`"import"` | `Note` | 在保存核心中按 D3 记录变更前快照；`"import"` 强制 `import_overwrite`；回收站中笔记不可直接保存（`NOTE_TRASHED`） |
| `list_note_versions` | `noteId`, `limit?`, `offset?` | `NoteVersionSummary[]`（id, note_id, title, source, label, created_at, char_count, content_hash） | 仅活跃笔记；按创建时间倒序；笔记不存在返回 `NOTE_NOT_FOUND`，在回收站返回 `NOTE_TRASHED`；`limit` 缺省 50，最大 100 |
| `get_note_version` | `versionId` | `NoteVersionDetail`（含 title, content, source, label, created_at） | 所属笔记在回收站也允许读取历史（回收站恢复后可查看）；不存在 `NOTE_VERSION_NOT_FOUND` |
| `create_note_version` | `noteId`, `label?` | `NoteVersionSummary` | 当前已保存笔记写 `manual` 快照；标签 trim 后 0 或 1–40 字；回收站笔记 `NOTE_TRASHED` |
| `restore_note_version` | `noteId`, `versionId` | `RestoreNoteVersionResult { note, sync, pre_restore_version_id }` | 见 §4.1.5；版本不属于该笔记 / 笔记回收站 / 缺失返回对应错误 |
| `delete_note` | `noteId` | `void`（保持命令签名） | 改为软删除；幂等；提交后 RAG 删除钩子 |
| `list_trash_notes` | 无 | `TrashNoteItem[]`（note_id, title, excerpt, course_id, course_name, knowledge_point_id, knowledge_point_title, deleted_at, expire_at, remaining_days, active_card_count, version_count） | 先清理过期项；按删除时间倒序；`excerpt` 取正文前 120 字符去换行 |
| `restore_note_from_trash` | `noteId` | `Note` | 见 §4.2.3；不在回收站 `TRASH_ITEM_NOT_FOUND` |
| `purge_note_from_trash` | `noteId` | `void` | 仅回收站中；物理删除 + 钩子；不在回收站 `TRASH_ITEM_NOT_FOUND` |
| `empty_trash` | 无 | `TrashEmptyResult { notes_purged, subtrees_purged }` | 清空全部回收站笔记与子树快照（含未过期，UI 已二次确认）；逐项清理钩子 |
| `get_trash_settings` | 无 | `TrashSettingsView { retention_days }` | 读取 `trash.retention_days`，缺省 30 |
| `update_trash_settings` | `retentionDays` | `TrashSettingsView` | 校验整数 1–365；仅影响后续删除 |
| `list_trash_subtrees` | 无 | `TrashSubtreeItem[]`（batch_id, entity_type, root_id, root_title, course_id, course_name, parent_id, deleted_at, expire_at, remaining_days, note_count, card_count, relation_count） | 先清理过期项；按删除时间倒序 |
| `get_trash_subtree_restore_preview` | `batchId` | `TrashSubtreeRestorePreview`（entity_type, root_id, root_title, course_exists, original_parent_id, original_parent_exists, duplicate_titles, relation_total, internal_relation_count, external_valid_count, missing_relation_count, tags_missing_count, note_count, card_count） | 只读解析快照；缺失 `TRASH_ITEM_NOT_FOUND` |
| `restore_trash_subtree` | `batchId`, `options: { parentId?: string \| null, onDuplicateTitle?: "keep" \| "rename" }` | `TrashSubtreeRestoreResult`（restored_points, restored_notes, restored_cards, restored_relations, skipped_relations, renamed_root, root_id） | 见 §4.3.4–5；冲突 `TRASH_RESTORE_CONFLICT` |
| `purge_trash_subtree` | `batchId` | `void` | 删除快照行；不存在 `TRASH_ITEM_NOT_FOUND` |
| `delete_knowledge_point`（行为变更） | 既有入参 | `void` | 改为写入子树快照 + 物理删除；快照大小写 / 关系 / 日志收集完整；不改变调用签名 |
| `delete_course`（行为变更） | 既有入参 | `void` | 同上，快照含课程行；既有测试更新 |

**错误码（3.1）**：`NOTE_NOT_FOUND`、`NOTE_TRASHED`、`NOTE_VERSION_NOT_FOUND`、`TRASH_ITEM_NOT_FOUND`、`TRASH_RESTORE_CONFLICT`、`TRASH_SETTING_INVALID`、`TRASH_PURGE_FAILED`；沿用 2.1 `resolve_point_note` 的「来源笔记已失效或已被删除，请刷新后重试」中文提示（精确已删除 / 已入回收站均不 fallback）。

### 6.2 AI 选文制卡（3.2）

| 命令 / 事件 | 入参 / 负载 | 返回 / 行为 |
| --- | --- | --- |
| `start_ai_card_generation` | `{ noteId, selectionStart, selectionEnd, selectedText, baseContentHash, cardKind, requestedCount, providerId? }` | `StartAiCardGenerationResult { job_id, note_id }`；先校验选区 / 哈希 / 笔记状态 / 提供方闸门，全部通过后启动后台线程；校验失败立即同步拒绝错误；同笔记进行中任务 `AI_CARD_JOB_ACTIVE` |
| `cancel_ai_card_generation` | `jobId` | `void`；不存在 / 已结束 `AI_CARD_JOB_NOT_FOUND` 或幂等成功（实现统一幂等成功并记录）；传输层在下一分片 / 取消检查点终止 |
| `get_ai_card_proposal` | `proposalId` | `AiCardProposalView`（id, note_id, selection_start/end, selected_text, card_kind, requested_count, base_content_hash, status, candidates: AiCardCandidateView[], error_message?, created_at, decided_at?）；候选含 index, kind, front?, back?, text?, evidence, evidence_verified, duplicate_of_card_id?, duplicate_of_index?, front_md, back_md, diagnostics, selectable_default |
| `apply_ai_card_proposal` | `proposalId`, `selections: [{ candidateIndex, kind, front?, back?, text?, evidence? }]` | `ApplyAiCardProposalResult { note, proposal_id, inserted_count, actual_new_count, restored_count, sync, undo_available }`；错误见 §4.4.6：`AI_CARD_SELECTION_INVALID`、`AI_CARD_PROPOSAL_NOT_FOUND`、`AI_CARD_PROPOSAL_CONFLICT`、`AI_CARD_PROPOSAL_STATE`、`NOTE_TRASHED` |
| `reject_ai_card_proposal` | `proposalId` | `void`；仅 `pending` 允许，重复拒绝幂等 / 非 pending 返回 `AI_CARD_PROPOSAL_STATE`（C0 统一为幂等成功） |
| `undo_ai_card_proposal` | `proposalId` | `UndoAiCardProposalResult { note, sync }`；`AI_CARD_UNDO_CONFLICT`、`AI_CARD_PROPOSAL_STATE`、`AI_CARD_PROPOSAL_NOT_FOUND`、`NOTE_TRASHED` |
| 事件 `ai-cards://generation-finished` | `{ job_id, note_id, status, proposal_id, error_code, error_message, created_at }` | 每个生成任务恰好发出 1 次结束事件；`status` 为 `ready` / `cancelled` / `failed`；`ready` 时 `proposal_id` 非空；不携带模型原文 |

**提供方 / 传输错误沿用**：`CREDENTIAL_NOT_FOUND`、`CONSENT_REQUIRED`、`CLOUD_NOT_ENABLED`、提供方启用 / 能力类错误（与 `task_2.md` 一致）；新增 `AI_CARD_PROVIDER_UNAVAILABLE`、`AI_CARD_SELECTION_INVALID`、`AI_CARD_FORMAT_INVALID`、`AI_CARD_TIMEOUT`、`AI_CARD_CANCELLED`、`AI_CARD_JOB_ACTIVE`、`AI_CARD_JOB_NOT_FOUND`、`AI_CARD_PROPOSAL_NOT_FOUND`、`AI_CARD_PROPOSAL_CONFLICT`、`AI_CARD_PROPOSAL_STATE`、`AI_CARD_UNDO_CONFLICT`。传输层超时 / 取消在任务层映射为 `AI_CARD_TIMEOUT` / `AI_CARD_CANCELLED` 写入事件与 `error_message`（不落笔记）。

### 6.3 知识掌握度（3.3）

| 命令 | 入参 | 返回 | 行为 |
| --- | --- | --- | --- |
| `get_course_mastery` | `courseId`, `includeDescendants?`, `now?`（测试辅助可选，生产不传） | `CourseMasteryView { course_id, scope, window_days, thresholds, computed_at, points: MasterySummary[] }` | 见 §4.5.3–4；课程不存在 `COURSE_NOT_FOUND`（沿用既有错误约定） |
| `get_point_mastery_detail` | `pointId`, `includeDescendants?`, `now?` | `PointMasteryDetailView { summary, scope, thresholds, computed_at, daily, weak_cards, due_cards }` | 见 §4.5.5；缺失 `MASTERY_POINT_NOT_FOUND` |
| `get_review_queue`（扩展） | 既有 `limit` + 可选 `knowledgePointId`, `includeDescendants?` | `ReviewQueueResult`（新增可选 `scope`） | 见 §4.5.6；既有调用不传新参数行为不变；知识点不存在 `MASTERY_POINT_NOT_FOUND` 或 `REVIEW_SCOPE_INVALID` |

### 6.4 复用与内部接口调整

1. `commands/note.rs`：抽取 `save_note_with_summary_in_transaction(conn, payload, now, history_policy) -> Result<(Note, ReviewSyncSummary), String>`；既有 `save_note_in_transaction` 保持对外签名（内部调用新核心并舍弃摘要），避免影响 `assistant/actions.rs` 既有调用；`save_note_with_hooks` / AI 动作 / AI 制卡 / 恢复版本共用同一事务保存与钩子模式。
2. 历史钩子策略枚举：`HistoryPolicy { Auto, Forced(NoteVersionSource), None }`；返回快照 ID 可选用于恢复结果。`import` 通过 `save_note` 参数 `saveReason` 映射 `Forced(import_overwrite)`。
3. `delete_note_with_hooks` 改为软删除 + `on_note_deleted` 模式；新增 `purge_note_with_hooks` 物理删除；`trash` 提交后再触发钩子，失败不阻断主事务提交（记录错误日志但不含正文 / 密钥；与既有钩子容错策略一致）。
4. `ai_card` 生成服务从 `assistant/gate.rs` 导出可复用的提供方解析 / 闸门函数（若当前为私有，改为 `pub(crate)` 并补单测），从 `assistant/transport.rs` 复用传输；不复用对话运行注册表本身（避免污染聊天会话状态），单独内存任务表 + Tauri `AppHandle::emit`。
5. RAG 扫描：检查 `rag/indexer.rs` / `indexer` 的所有笔记来源查询，统一加 `note_trash` 排除；`on_note_saved` 在恢复时标记脏源后由既有自动索引唤醒或用户重建索引纳入恢复笔记。
6. `hooks` 在回收站 / 子树恢复时对多篇笔记批量调用时复用同一个 `IndexService`，避免重复调度；RAG profile 为空时保持零开销。

---

## 七、前端界面要求

### 7.1 笔记页：历史版本

- 工具栏增加「历史版本」按钮（位于现有保存状态 / 制卡区域附近）；点击打开 `NoteHistoryDialog.vue`（BaseModal，宽约 820）：
  - 顶部操作：「保存当前为重要版本」（可填标签 1–40 字；先 `flushSave()`，成功后刷新列表并提示）；说明「每篇最多保留 50 个版本；连续自动保存 10 分钟内合并」；
  - 版本列表：时间、来源中文标签（自动保存 / 手动重要版本 / 导入覆盖前 / AI 改写前 / AI 制卡前 / 恢复前）、标签、字数、选中用于比较；支持选择两个版本或「当前稿」；默认左侧为选中版本、右侧当前稿；
  - 比较区：展示差异行（新增 / 删除 / 未变）与左右标题 / 来源 / 字数；无差异提示；
  - 恢复：选中版本或比较中的非当前版本可点击「恢复此版本」，确认框写明「恢复前会自动保存当前稿为历史版本」；成功后关闭或刷新列表、更新笔记 store、清除脏状态并提示；恢复失败显示错误原因并保留当前稿；
  - 关闭按钮 / ESC / 遮罩不修改笔记，保留选区与滚动位置（尽量沿用现有弹窗行为）。
- `notesApi.saveNote` 增加可选 `saveReason?: 'auto' | 'import'`；`MarkdownImportDialog.vue` 调用时传 `'import'`；普通保存 / 自动保存不传（默认 auto）。

### 7.2 回收站页 `/trash`

- 路由 `/trash`，标题「回收站」，侧栏 order 排在「复习」之后、「设置」之前（设置顺延为 12）；顶部返回 / 说明：「删除的笔记与知识点 / 课程会保留在此处，到期自动清理；彻底删除不可恢复」。
- 顶部设置行：保留期限选择（1–365 天，默认 30，配「新期限从下次删除开始生效」说明）与「清空回收站」危险按钮（二次确认，提示将清空笔记与子树且不可恢复）。
- 页签：
  - **笔记**：列表展示标题与 excerpt 摘要行（首期不提供全文预览）、课程 / 知识点、删除时间、到期时间、剩余天数、卡片数、版本数；操作「恢复」「彻底删除」；空态「回收站没有笔记」；加载 / 错误重试；
  - **知识点与课程**：列表展示类型徽标、根标题、课程、删除时间 / 剩余天数、笔记数 / 卡片数 / 关联数；操作「恢复」「彻底删除」；「恢复」先拉取预览，弹窗展示冲突（原父节点失效、同级重名列表、关联将跳过数量、标签缺失数量、原课程失效阻断）并给出选项：父节点（仅知识点；原父节点存在时默认原父节点，可选「恢复为根节点」或选择同课程现存知识点；原父节点失效时默认「恢复为根节点」）、重名处理单选（保留重名 / 自动改名 `（已恢复）`）；确认后调用恢复并刷新页面与相关 store；原课程不存在时禁用恢复并提示先恢复课程；
  - 两个页签共享保留期限；彻底删除 / 清空后刷新列表。
- 笔记工作区删除成功后 toast 带「查看回收站」；进入 TrashView 时若笔记 store 当前笔记被删除，保留空状态。

### 7.3 笔记页：AI 选文制卡弹窗

- `NoteWorkspace.vue` 工具栏增加「AI 制卡」按钮，与现有卡片模板按钮并列；点击时读取当前选区并先 `flushSave()`（保存中禁用并显示状态）；无选区时提示且不打开；取消 / 关闭 / 失败时保持正文、选区、滚动位置不变。
- `AiSelectionCardDialog.vue`（BaseModal，宽约 720，可滚动）：
  - 顶部：选区摘要（折叠显示选中文字，标明字数与所在笔记标题）；`卡片类型` 分段按钮（问答卡 / 挖空卡）；`生成数量` 1–5（默认 3，用户可改）；`模型提供方` 下拉（默认 `chat.default_provider_id`，仅列可对话已启用提供方；无可用提供方显示原因与「去设置」/「手动制卡」按钮）；
  - 状态区：未开始 / 生成中（spinner +「取消生成」）/ 失败（错误信息 + 重试 + 手动制卡）/ 冲突（「原文已发生变化，请重新生成或取消」+ 重新生成 / 取消）；
  - 候选列表：每张卡显示序号、勾选框、类型、可编辑字段（问答：正面 / 背面；挖空：句子文本框，提示必须保留 `{{c1::...}}`）、原文依据（只读，未核对时警告且禁用勾选）、重复标记（「与现有卡片重复」/「与第 N 张重复」）、渲染预览（调用 `previewNoteCards` 或本地渲染 `front_md/back_md`，使用 `renderMarkdown`）、诊断；支持「拒绝」移除该候选；
  - 底部按钮：「取消」（生成中同取消生成；已生成时拒绝提案并关闭，不改正文）、主按钮「插入选中的 N 张卡片」（N=已勾选且依据核对通过的数量，N=0 禁用；提交中 busy 防重复点击）；
  - 应用成功：关闭弹窗，更新笔记 store（正文为新内容且已保存），显示横幅（沿用现有 `cardUndo` 样式）「已插入 N 张卡片，实际新增 M 张复习卡（恢复 K 张）」，附「撤销」按钮；撤销成功更新正文并提示；撤销冲突展示错误信息（说明笔记已被修改，未撤销）；实际新增为 0 时横幅文案明确提示可能重复或合并；
  - 弹窗打开期间监听 `ai-cards://generation-finished`（store 注册全局监听避免竞态），只处理当前 `job_id`；关闭 / 卸载取消订阅或按 job 过滤。
- 入口在笔记编辑区工具栏选中文字后可用；手动制卡按钮、2.3 预览弹窗保持原行为；未授权云端时不得阻断手动制卡。

### 7.4 图谱页：学习情况图层

- `GraphView.vue` 工具栏在布局 / 筛选附近增加开关「学习情况」（默认关闭，`localStorage` 持久化）、开启时显示范围切换「仅当前知识点 / 含子知识点」与图例（5 种状态：图标 + 文字 + 颜色）；加载中 / 错误非阻塞状态；图例可折叠。
- `GraphCanvas.vue` / `GraphNode.vue`：节点数据增加可选 `mastery?: MasterySummary`；节点渲染状态徽标（图标 + 短标签如「巩固」「待复习」；保持原有节点标题 / 关联徽标 / 计数布局不溢出，长标题截断）；不改变节点基础配色与关联边类型颜色；提供 `aria-label` / title 完整状态与证据摘要；无卡片节点也显示「尚无卡片」徽标；图层关闭时不传入 mastery、不渲染徽标。
- `GraphDetailPanel.vue`：选中节点时若图层开启显示「学习情况」区块：状态徽标、统计范围与 7 日窗口起止、证据行（活跃卡 / 到期卡 / 总评分次数 / 近 7 天评分次数 / 忘记次数与占比 / 最后复习时间）、规则解释（阈值文案「近 7 天忘记 ≥2 次且占比 ≥25%，或忘记 ≥3 次」）、7 日趋势（daily 数组小条形或数字列表）；按钮按 §4.5.8 状态呈现；`needs_consolidation` 显示错卡列表（正面摘要、最近忘记次数、所属笔记），每条「回看原文」调用 `noteNav.open`；`due` 显示到期卡列表与「复习此卡 / 进入队列」；错误时区块内重试，不影响关联详情。
- 交互：开启开关时加载当前课程掌握度；切换课程 / 范围重拉；`masteryStore.revision` 变化时若图谱可见且开关开启重拉；关闭后清理徽标；图谱原有布局、节点拖动、联动关系保持。

### 7.5 复习页作用域与刷新

- `ReviewView.vue` 读取 `route.query`：`tab`（today/cards/stats/settings，缺省 today）、`course`、`point`、`scope`（direct/subtree，缺省 direct）；只接受合法值，非法忽略；进入时设置 activeTab。
- 带 `point` 且在 `today` 时调用 `get_review_queue` 带 `knowledge_point_id` / `include_descendants`，顶部显示作用域提示条（知识点标题由路由参数 / 掌握度接口获取，可显示「仅显示该知识点（含子知识点）的卡片；每日额度仍按全局计算」与「查看全部队列」清除按钮，清除后回到全局队列并清空 query 参数）；作用域下队列为空时展示「当前知识点暂无待学 / 待复习卡片」与清除入口。
- 路由跳转时保留 `tab=today` 等 query；从图谱点击操作直接调用 `router.push`；`/review?tab=cards&course=...` 时复用现有卡片浏览器并预填课程筛选（可选 point 高亮提示）。
- 评分 / 撤销成功后继续既有行为；`stores/review.ts` 同步调用 `masteryStore.invalidate()`；首页 / 侧栏数字按既有 2.2 口径更新，不回归。

---

## 八、工作分解（WBS）

> 人日为估算；每项完成需附带对应单测 / 测试夹具，部分测试与 F1 交叉在各自任务中完成基础用例。状态均未开始。

### P0 方案确认与夹具（0.5 人日）

- [x] **C0 默认约定与测试夹具确认（0.5）**：核对 `app_settings` 列名与迁移顺序；锁定 D1–D19 与 §4 阈值 / 文案；准备隔离测试库夹具：同知识点多篇笔记、历史评分 / 到期卡、回收站条目、旧 v6 数据库 / 旧快照、AI 提供方 Mock、浏览器 / 桌面手工数据；记录到任务执行说明。验收：夹具可在 Rust 与前端测试中独立创建，不依赖个人数据库。

  **C0 结果：**（2026-12-21）已完成默认约定确认与隔离夹具准备，详细记录见 `docs/C0-三项重点建设约定与夹具确认记录.md`（本地 `docs/`）。核对确认 `app_settings(key PK, value NOT NULL, updated_at NOT NULL)` 建于 `003_rag_backend.sql:140`，当前 `MIGRATIONS` 为 001–006（schema v6），`initialize_database_at` 顺序为迁移 → `ensure_defaults` → `backfill_if_needed` → `recover_interrupted_messages`，C1 将在 `ensure_defaults` 后插入 `purge_expired_trash(now)` 与超过 24h 的 `pending` 提案过期清理，再执行 `backfill_if_needed`；锁定 `trash.retention_days` 在 007 中以纯字符串 `'30'` 写入 `app_settings`（`INSERT OR IGNORE`），读取缺省 30、更新严格整数 1–365 否则 `TRASH_SETTING_INVALID`。D1–D19 与 §4 阈值 / 文案全部冻结，并统一了任务书中的歧义：回收站错误统一 `NOTE_TRASHED`（含导出，不实现 `NOTE_IN_TRASH`）；`get_note_version` 回收站内可读、`restore_note_version` 回收站内返回 `NOTE_TRASHED`；`delete_note` 缺失返回 `NOTE_NOT_FOUND`、重复删除幂等成功；保留期限文案统一「新期限从下次删除开始生效」；AI 改写撤销统一写 `pre_restore`；`cancel_ai_card_generation` 对不存在 / 已结束任务统一幂等成功；`reject_ai_card_proposal` 对已 `rejected` 幂等成功、`applied/undone/expired` 返回 `AI_CARD_PROPOSAL_STATE`；`pending` 提案 24h 过期在启动与读取 / 应用 / 拒绝时惰性落库 `expired`；`get_review_queue` 知识点不存在返回 `MASTERY_POINT_NOT_FOUND`，`REVIEW_SCOPE_INVALID` 仅用于非法参数组合；掌握度阈值冻结为 `min_reviews_for_stable=6 / recent_again_min=2 / recent_again_force=3 / recent_again_ratio=0.25 / window_days=7`，优先级 `no_cards → needs_consolidation → due → insufficient → stable`，文案与规则解释以前后端共享常量落盘。新增 Rust 夹具 `src-tauri/src/test_support/mod.rs`（`#[cfg(test)]` 注册于 `lib.rs`，临时目录隔离，含 2 课程 / 4 知识点 / 同知识点 A、B 两篇笔记（B 较新）/ 6 张卡（活跃、未来、孤儿、新、回收站、OS）/ 12 条历史评分（含窗口内 11 条与 5 次 `rating=1`）/ 每日限额 10 与 50 / 回收站条目时间与 30 天保留；另提供仅重放 001–006 的 v6 数据库生成器供旧库与 C6 旧云快照使用、Ollama 与 OpenAI 兼容提供方 Mock + 仅含占位假密钥 `sk-fixture-dummy-0000000000000000` 的 `MemoryCredentialStore` + `ScriptedChatTransport` SSE 聚合）；新增前端夹具 `src/test/fixtures.ts` 与 `src/test/__tests__/fixtures.test.ts`（与 Rust 共享 ID、正文、时间、窗口、限额、回收站、掌握度与历史来源文案，摘要 / 字数与后端 `text::excerpt` / `count_characters` 等价，每次构建返回独立对象）。注意：C1 的 007 尚未合入，夹具仅在 `note_trash` 表存在时写回收站标记，`FixtureReport.trash_marker_applied` 如实反映，前端夹具则按 007 落地后的隐藏状态提供视图；旧云快照上传与实际 v6→v8 升级验证留待 C1 / C6。验证结果：`cargo test test_support` 4 passed；完整 `cargo test` 604 passed / 0 failed / 3 ignored（2 项 lib ignored + 1 项本地嵌入模型冒烟）；`npm run test:unit` 29 文件 / 342 passed；`npm run build` 通过。未新增依赖，未连接个人数据库或系统凭据，未写入任何真实密钥。

### P1 单篇笔记历史与回收站（5.0 人日）

- [x] **C1 迁移 007、模型与历史版本查询 / 裁剪（0.75）**：新增迁移 007 三表与默认设置；`models` DTO；`review/history.rs` 快照写入、去重、10 分钟 auto 合并、50 条裁剪、列表 / 详情 / 手动版本；迁移重放与旧库升级测试。验收：幂等、版本裁剪 / 合并单测通过。

  **C1 结果：**（2026-12-22）已完成迁移 `007_note_history_trash.sql`（`note_versions`、`note_trash`、`trash_subtrees` 与 `app_settings` 默认保留期限 `'30'`）并追加 `008_ai_cards.sql`（`ai_card_proposals`，供 C1 启动清理与后续 P2 使用），当前 schema 版本为 8；迁移沿用幂等 DDL / `INSERT OR IGNORE`，启动顺序按 C0 约定接入 `ensure_defaults` 后的 `purge_expired_trash(now)` 与超过 24h 的 `pending` 提案过期清理。新增 `models/notes.rs` 历史 / 回收站 / 子树 / 保留设置 DTO；`review/history.rs` 实现保存历史策略（首建笔记不写快照、标题 + 正文相同去重、10 分钟内自动版本合并、无法合并时保留 `manual`/覆盖前来源并裁剪最旧 `auto` 后裁剪最旧版本，最多 50 条）、列表 / 详情 / 手动版本创建与恢复前快照来源；`commands/note_history.rs` 暴露 `list_note_versions`、`get_note_version`、`create_note_version`、`restore_note_version`，回收站内笔记列表返回 `NOTE_TRASHED`、单版本详情仍可读。测试：`commands::note_p1_tests::migration_007_008_upgrade_v6_replay_and_startup_cleanup`（v6 旧库升级 / 重放幂等 / 启动清理）与 `history_snapshot_dedupe_merge_trim_and_query_rules`（去重、10 分钟合并、来源保留、50 条裁剪与查询限制）通过。

- [x] **C2 保存核心历史策略与版本恢复（0.75）**：抽取返回 `ReviewSyncSummary` 的保存核心与 `HistoryPolicy`；`save_note` 增加 `saveReason`；导入覆盖、AI 改写、恢复版本接入前快照；`restore_note_version` 事务 + 同步 + 钩子；配置 `MarkdownImportDialog` 传 `import`；单篇恢复不影响 B 的测试。验收：导入 / AI / 恢复前均有正确来源快照，恢复后卡片同步与钩子触发。

  **C2 结果：**（2026-12-22）`commands/note.rs` 已抽取事务内保存核心，统一返回 `ReviewSyncSummary` 与 `HistoryPolicy`；`save_note` 新增可选 `saveReason`，普通保存为 `null`、Markdown 导入传 `import` 并写入 `import_overwrite` 前快照；AI 改写应用接入 `ai_update`、撤销恢复当前稿前写 `pre_restore` 快照；`restore_note_version` 在事务内写恢复前 `pre_restore` 快照、更新笔记、触发复习卡片同步并执行 RAG 等钩子，仅影响目标笔记。`MarkdownImportDialog.vue` 保存时显式传 `import`，前端 `services/notes.ts` 透传 `saveReason`。测试：`commands::note_p1_tests::save_core_snapshots_restore_version_only_changes_a_and_triggers_hooks` 覆盖导入覆盖 / AI 改写 / 恢复前快照来源、恢复版本事务 / 同步 / 钩子及同知识点 A 恢复不影响 B；`services/__tests__/notes.test.ts` 锁定 `save_note` 参数、六种历史来源文案与版本命令映射；`stores/__tests__/notes.test.ts` 覆盖恢复前先 flush 当前保存与保存失败阻断恢复。

- [x] **C3 笔记回收站后端与全链路过滤（1.0）**：`note_trash` 软删除 / 恢复 / 清理 / 设置；公共隐藏 SQL 片段落地到笔记、搜索、首页、导出、引用、复习全部查询与 RAG 扫描；`delete_note` 行为变更与既有测试更新；保留期限与过期清理接入启动；RAG 钩子；回收站命令。验收：回收站笔记在清单全部隐藏、恢复后全部可见且卡片状态日志保留、旧引用不 fallback、清理级联正确。

  **C3 结果：**（2026-12-22）已完成 `review/trash.rs` 与 `commands/note_trash.rs`：`delete_note` 改为事务内软删除（缺失 `NOTE_NOT_FOUND`、重复删除幂等成功、命令签名保持 `void`），支持回收站列表 / 恢复 / 彻底删除 / 清空 / 保留期限读写；保留期限严格校验 1–365 整数，缺省 30，非法返回 `TRASH_SETTING_INVALID`，新期限仅对后续删除生效。公共隐藏 SQL 条件已接入笔记列表 / 详情 / 搜索 / 首页概览 / 导出 / 引用解析 / 复习查询 / RAG 扫描与检索；`resolve_point_note` 对显式回收站笔记 ID 返回失效提示不 fallback，仅知识点查询选择最新活跃笔记；恢复后清除回收站标记并标记 RAG 脏源，彻底删除与过期清理保持卡片 / 评分 / 历史版本级联规则；RAG 钩子在启动清理、清空回收站时批量单次调度。命令 `list_trash_notes`、`restore_note_from_trash`、`purge_note_from_trash`、`empty_trash`、`get_trash_settings`、`update_trash_settings` 已注册。测试：`commands::note_p1_tests` 的 `trash_settings_lifecycle_purge_and_empty_behavior`、`empty_trash_and_expired_purge_clear_notes_and_subtrees`、`trashed_notes_hidden_across_lists_search_dashboard_review_and_restore_back`、`trash_note_at_transaction_checks_state_and_retention` 与 `rag::retrieval::tests::active_chunks_exclude_trashed_notes_and_restore_visibility` 通过，并同步更新既有删除 / 复习相关测试预期。

- [x] **C4 历史与回收站前端（1.25）**：`utils/noteDiff.ts` + 单测；`NoteHistoryDialog.vue`；笔记页工具栏入口 / 删除提示 / 恢复刷新；`/trash` 路由、导航、`TrashView.vue`、服务 / store；保留期限设置与清空确认；空 / 错 / loading / 长文本样式；组件 / store 单测。验收：历史比较恢复、回收站列表恢复删除清空、保留设置、删除提示与选区 / 滚动保持可用。

  **C4 结果：**（2026-12-22）新增 `utils/noteDiff.ts`（CRLF 归一化、保留正文空行、行级 LCS 差异与原 / 新行号，标题变化纳入比较）；`NoteHistoryDialog.vue` 支持版本列表 / 双版本选择 / 标题与行级差异 / 内容一致提示 / 创建带标签手动重要版本 / 确认后恢复所选版本；`NoteWorkspace.vue` 工具栏增加「历史版本」入口，打开前先落盘，恢复后刷新笔记并提示恢复前内容已保存为历史版本；删除提示改为「已移入回收站，可保留 N 天内恢复」并提供「查看回收站」链接，删除确认与复习卡片提示改为保留语义；`services/trash.ts`、`stores/trash.ts`、`views/TrashView.vue` 实现回收站页签（笔记 / 知识点与课程）、恢复、彻底删除、清空确认、保留期限设置与空 / 错 / loading / 长文本样式；`router/routes.ts` 新增 `/trash` 路由与底部导航项（设置顺序顺延）。测试：`noteDiff.test.ts` 5 项、`services/__tests__/notes.test.ts` 7 项、`stores/__tests__/trash.test.ts` 8 项、`stores/__tests__/notes.test.ts` 新增恢复顺序测试、`NoteHistoryDialog.test.ts` 5 项、`TrashSubtreeRestoreDialog.test.ts` 4 项均通过；完整 `npm run test:unit` 为 34 文件 / 373 passed / 0 failed，`npm run build`（vue-tsc + vite build）通过。说明：前端未在真实桌面浏览器中手工走查，交互由 fake renderer 组件测试、store / service 单测与生产构建验证。

- [x] **C5 子树回收站后端与前端冲突处理（0.75）**：`review/subtree_trash.rs` 快照捕获 / 物理删除 / 预览 / 带选项恢复 / 清理；`delete_knowledge_point` / `delete_course` 行为变更与测试更新；回收站「知识点与课程」页签与恢复冲突弹窗；RAG 多笔记钩子；父子重名关联失效恢复测试。验收：整棵子树恢复保留笔记 / 卡片 / 评分 / 版本，冲突选项按约定生效，原课程缺失阻断。

  **C5 结果：**（2026-12-22）已完成第二阶段子树回收站：`review/subtree_trash.rs` 实现版本 1 JSON 快照捕获、物理删除、恢复预览、带选项恢复与彻底删除 / 过期清理；`commands/trash_subtree.rs` 注册 `list_trash_subtrees`、`get_trash_subtree_restore_preview`、`restore_trash_subtree`、`purge_trash_subtree`；`delete_knowledge_point` 与 `delete_course` 改为捕获快照后物理删除并更新既有行为测试。恢复选项支持 `parentId` 省略（沿用原父节点）/ `null`（原课程根）/ 指定同课程父节点，以及 `onDuplicateTitle: keep|rename`（改名 `原标题（已恢复）`，重名继续追加编号）；恢复保留原 ID、笔记历史、卡片与评分且不重新同步卡片；跳过失效外部关联与已删除标签并返回跳过计数；原课程缺失统一阻断为 `TRASH_RESTORE_CONFLICT: 原课程已不存在，无法恢复该知识点`。前端 `TrashSubtreeRestoreDialog.vue` 展示恢复预览、原父节点状态、父节点选择、同级重名选择、失效关联 / 标签提示并在课程缺失时禁用提交；`TrashView.vue` 提供「知识点与课程」页签、恢复弹窗与彻底删除确认。RAG 多笔记钩子覆盖捕获删除与恢复。测试：`review::subtree_trash_tests` 4 项（完整状态捕获 / 物理删除 / 恢复、预览与冲突选项、课程快照与孤儿点快照及过期交互、`parentId` JSON 缺省 / null / 字符串区分）与 `TrashSubtreeRestoreDialog.test.ts` 4 项通过。

- [x] **C6 备份 / 云端快照兼容与回归（0.5）**：`FINGERPRINT_TABLES` 扩展与表清单测试；旧 v6 备份 / 云快照恢复升级测试；新快照保留历史 / 回收站 / 子树快照；恢复单篇 A 不丢 B；文档备注升级后首次指纹变化。验收：本地与云快照新旧兼容测试、`cargo test` 相关模块通过。

  **C6 结果：**（2026-12-22）`cloud_backup/snapshot.rs` 的 `FINGERPRINT_TABLES` 已追加 `note_versions`、`note_trash`、`trash_subtrees`、`ai_card_proposals`，未加入 `CORE_REQUIRED_TABLES` / `SOURCE_REQUIRED_TABLES`，旧快照仍可恢复后重放迁移建表；新表变化可被内容指纹检测，升级到 v8 后首次备份因表清单变化会额外生成一次新快照（已在 `snapshot.rs` 注释与 `docs/云端备份使用说明.md` 备注）。测试：`cloud_backup::snapshot::tests::{snapshot_retains_history_trash_subtree_and_ai_proposal_data, fingerprint_tracks_new_p1_tables_and_changes_once_after_upgrade}`、`cloud_backup::restore_tests::restore_v6_snapshot_upgrades_to_latest_and_keeps_history_trash_usable`、`backup::tests::{shared_restore_pipeline_upgrades_v6_backup_with_history_and_trash_tables, shared_restore_pipeline_preserves_history_trash_and_subtree_snapshot}` 通过，覆盖旧 v6 本地备份 / 云快照恢复升级、新快照保留历史 / 回收站 / 子树快照 / AI 提案、恢复单篇 A 不丢 B 及指纹升级后变化。完整验证：`cargo test` 621 passed / 0 failed / 3 ignored（含嵌入模型本地冒烟 ignored），`npm run test:unit` 373 passed，`npm run build` 通过。未新增依赖，未连接个人数据库或系统凭据，未写入真实 API Key。


### P2 AI 选文制卡（3.5 人日）

- [x] **D1 迁移 008、候选构建与插入算法（0.75）**：`008_ai_cards.sql`、`models/ai_cards.rs`；`review/ai_cards.rs` 解析模型 JSON、候选清洗校验、证据核对、重复检测、规范段落构建、选区块后插入（Rust 与 2.3 TS 规则对照测试：中文段落、混合换行、代码块、已有制卡标记、特殊 `::` / `#card` / `{{`）；提案状态读写。验收：全部边界单测通过，非法格式被拒绝。

  **D1 结果：**（2026-12-22）已完成 `src-tauri/migrations/008_ai_cards.sql`（`ai_card_proposals` 表、状态 / 过期索引）、`src-tauri/src/models/ai_cards.rs`（提案视图 / 候选记录 / 选择入参 / 应用与撤销 DTO）与 `src-tauri/src/review/ai_cards.rs`（模型 JSON / Markdown 围栏解析与超量截断、候选清洗校验、空白归一化证据核对、现有活跃卡与同批重复检测、问答 / 挖空规范段落构建、按 UTF-16 选区在选区末段落之后插入并避开已有制卡标记、提案状态读写与 24h 惰性过期）。测试：`review::ai_cards::tests` 8 项（`model_json_parsing_candidates_truncation_and_format_errors`、`candidate_sanitization_and_canonical_paragraph_build`、`evidence_verification_normalizes_whitespace`、`duplicate_detection_marks_existing_and_same_batch_candidates`、`insertion_rules_match_selection_card_parity_cases`、`insertion_at_document_start_end_and_lists`、`insertion_helpers_handle_utf16_offsets`、`proposal_state_read_write_and_candidate_document_roundtrip`）通过，覆盖中文段落 / 混合换行 / 代码块 / 列表 / 特殊 `::`、`#card`、`{{` 等边界，非法格式被拒绝。
- [x] **D2 生成服务与事件（0.75）**：`assistant/card_generation.rs` 复用提供方解析 / 闸门 / Chat 传输 / 取消 / 超时；后台任务注册、同笔记互斥、事件 `ai-cards://generation-finished`、提案落库；Mock 传输覆盖成功 / 取消 / 超时 / 格式错误 / 无云端授权 / 凭据缺失 / 无提供方；回收站 / 哈希校验。验收：取消 / 超时 / 格式错误不改笔记、闸门失败零请求、事件只发一次、并发互斥。

  **D2 结果：**（2026-12-22）`src-tauri/src/assistant/card_generation.rs` 实现 `CardGenerationService`：解析提供方并执行本地 / 云端开关 / 授权 / 凭据闸门，复用 Chat 传输、取消与超时，后台任务注册与同笔记互斥，结束事件仅发一次 `ai-cards://generation-finished`，成功时先落库 pending 提案再发 ready；生成前校验笔记存在且未回收、选区 / 文本 / 基线哈希与卡片类型 / 数量，闸门与参数失败均零请求零事件。测试：`assistant::card_generation::tests` 10 项，覆盖成功事件与提案落库、取消、超时映射 `AI_CARD_TIMEOUT`、非法模型响应不泄露原文、五类闸门零请求、笔记状态 / 选区 / 哈希校验、同笔记互斥与跨笔记并发、现有与同批重复及未核对依据标注、仅使用占位假密钥的云端授权链路，以及新端到端 `mock_end_to_end_generation_event_proposal_apply_and_undo`。
- [x] **D3 应用 / 拒绝 / 撤销与冲突检测（0.75）**：`apply_ai_card_proposal`（重新校验选中候选、哈希冲突、插入、快照、同步、实际新增数、undo_json）；`reject` / `undo`（冲突检测、恢复前快照、同步、钩子）；`get_ai_card_proposal` 视图；命令注册与错误码；集成测试：生成 5 选 2 新增 2、取消 / 非法不改原文、编辑候选、冲突、撤销后再冲突、回收站笔记拒绝。验收：所有 §4.4 规则与错误码测试通过。

  **D3 结果：**（2026-12-22）`src-tauri/src/commands/ai_cards.rs` 实现并注册 `start_ai_card_generation`（接入服务与 Tauri 事件 sink）、`cancel_ai_card_generation`、`get_ai_card_proposal`、`apply_ai_card_proposal`、`reject_ai_card_proposal`、`undo_ai_card_proposal`；应用 / 撤销在事务内复核 pending 状态、基线 / 撤销哈希、回收站状态与选中候选重新校验（编辑空白 / 挖空格式 / 依据 / 同批重复），应用写入 `applied_candidates_json`、`result_json`、`undo_json` 与 `ai_cards` 前快照，同步复习卡并报告实际新增 / 恢复数，撤销写 `pre_restore` 快照、恢复正文与卡片状态并触发 RAG 钩子。测试：`commands::ai_cards::tests` 6 项（`apply_five_select_two_then_undo_roundtrip_with_snapshots_and_sync`、`apply_revalidates_edited_candidates_and_rejects_invalid_batches`、`apply_conflict_trashed_note_and_missing_proposal_errors`、`apply_rejects_trashed_note_and_reject_lifecycle_is_idempotent`、`stale_pending_proposal_expires_lazily_on_read_apply_and_reject`、`undo_conflict_and_trashed_note_do_not_modify_content`）通过。
- [x] **D4 前端 AI 制卡弹窗与入口（0.75）**：`types/aiCards.ts` / `services/aiCards.ts` / `stores/aiCards.ts`（全局事件监听、任务状态、提案、撤销横幅）；`AiSelectionCardDialog.vue`；`NoteWorkspace.vue` 入口与选区 / `flushSave` / 滚动恢复；编辑、勾选、拒绝、错误、冲突、无授权手动兜底、成功撤销、实际新增数文案；组件 / store 单测（事件竞态、重复点击、编辑非法、冲突）。验收：覆盖 §4.4 与路线图 3.2 验收项，前端测试通过。

  **D4 结果：**（2026-12-22）已完成前端数据层与入口：`src/types/aiCards.ts`、`src/utils/hash.ts`（同步 UTF-8 SHA-256）、`src/utils/aiCards.ts`（提示文案、提供方资格 / 校正 / 云端闸门、候选草稿、重复标签、本地校验与 Markdown 预览、批量选区评估、实际新增 / 恢复横幅文案）、`src/services/aiCards.ts`（六个 Tauri 命令参数映射、错误码解析、结束事件监听）、`src/stores/aiCards.ts`（配置加载与提供方校正、事件去重 / 先到事件缓冲 / 会话令牌 / 关闭后拒绝迟到提案、取消、应用与冲突、撤销前保存与固定提示、撤销横幅）；`AiSelectionCardDialog.vue` 实现选区摘要、卡片类型 / 数量 / 提供方选择、生成 / 取消 / 重试 / 冲突重生成 / 失败与取消态手动制卡与去设置、候选编辑 / 勾选 / 拒绝 / 未核对禁用 / 重复标注 / 实时预览与诊断、插入按钮计数与防重复点击；`NoteWorkspace.vue` 增加「AI 制卡」入口（无选区提示、打开 / 应用 / 重新生成前 `flushSave` 并校验选区与哈希）、AI 撤销横幅（撤销中禁用、成功 / 冲突 / 保存失败文案）以及关闭 / 切换笔记 / 卸载清理与焦点 / 选区 / 滚动恢复。测试：新增 `hash.test.ts` 2 项、`utils/__tests__/aiCards.test.ts` 10 项、`services/__tests__/aiCards.test.ts` 6 项、`stores/__tests__/aiCards.test.ts` 10 项、`AiSelectionCardDialog.test.ts` 7 项（事件竞态、重复点击、编辑非法、冲突、无授权手动兜底、关闭取消等）；完整 `npm run test:unit` 39 文件 / 408 passed，`npm run build`（vue-tsc + vite build）通过。说明：未在真实桌面浏览器中手工走查界面，交互由 fake renderer 组件测试、store / service 单测与生产构建验证。
- [x] **D5 AI 制卡测试与联调（0.5）**：Rust Mock 端到端（含事件 / 超时 / 取消）、前端工具 / 服务 / store / 弹窗逻辑测试；更新 `task_2` 相关测试若受影响（不改变既有行为）；手动验证模型真实返回格式稳定性与提示词。验收：Mock 全链路与手工验收记录完成。

  **D5 结果：**（2026-12-22）Rust Mock 端到端补充 `assistant::card_generation::tests::mock_end_to_end_generation_event_proposal_apply_and_undo`（Scripted 传输生成 → 唯一 ready 事件 → 读取 pending 提案 → 应用写入笔记与卡片 → 撤销恢复原文并置 undone），并与 D2 的成功 / 取消 / 超时 / 格式错误 / 闸门 / 并发互斥与 D3 的应用 5 选 2 / 冲突 / 拒绝 / 撤销测试共同覆盖 Mock 全链路；`task_2` 助手与选区制卡相关测试未改变既有行为并随全量回归通过。前端新增 `hash` / 工具 / 服务 / store / 弹窗测试 35 项。完整验证：`cargo test` 645 passed / 0 failed / 2 ignored（含嵌入模型本地冒烟 ignored），`npm run test:unit` 39 文件 / 408 passed，`npm run build` 通过。手工验收限制：按安全约束未使用真实 API Key 或联网调用真实模型，未在桌面端完成真实模型返回格式稳定性 / 提示词效果与界面手工走查；这些项保留在 9.2 待手工验收清单，本次仅完成 Mock 与自动化验证。

### P3 知识掌握度图谱（3.0 人日）

- [x] **E1 掌握度计算与详情查询（0.75）**：`review/mastery.rs` 聚合查询（direct/subtree 去重、回收站 / 孤儿排除、7 日 day_key 窗口）、状态优先级与阈值、`CourseMasteryView` / `PointMasteryDetailView`（daily / weak_cards / due_cards）；边界单测（无卡、样本不足、到期、忘记 2/2、忘记 2/8、忘记 3 次、稳定、阈值边界、回收站卡片排除、评分日志关联活跃卡）。验收：规则表全部用例通过。

  **E1 结果：**（2026-12-22）已完成 `src-tauri/src/models/mastery.rs`（`MasteryScope` / `MasteryStatus` / `MasteryThresholds` / `MasteryEvidence` / `MasterySummary` / `CourseMasteryView` / `MasteryDailyPoint` / `MasteryCardItem` / `PointMasteryDetailView` 与 camelCase 入参）和 `src-tauri/src/review/mastery.rs` 聚合实现：按 `card_id` 合并直属 / 子树知识点并以树 DFS 去重，统一排除孤儿卡片及 `note_trash` 中笔记关联卡片，仅统计活跃卡片及其评分日志；7 日窗口按 `review_day_key` 的 `day_key` 对齐并补零，状态优先级冻结为 `no_cards` > `needs_consolidation`（近 7 天忘记 ≥2 且（忘记 ≥3 或占比 ≥25%））> `due` > `insufficient`（累计复习 <6）> `stable`；`weak_cards` 按忘记次数 / 最近复习倒序截断 20 条，`due_cards` 按到期时间升序截断 20 条。测试：`review::mastery_tests` 8 项全部通过（直属 / 子树唯一计数、状态优先级与阈值边界、详情证据 / 趋势 / 卡片列表、零填补与跨日切时区、回收站恢复生效、缺失知识点错误、卡片列表排序截断、根节点自有卡片不重复）；`commands::mastery_tests` 3 项覆盖命令查询、入参校验与性能夹具。未新增依赖。
- [x] **E2 掌握度命令、队列作用域与前端数据层（0.5）**：注册 `get_course_mastery` / `get_point_mastery_detail`；扩展 `get_review_queue` 作用域与测试（限额 / 计数 / 作用域组合、全局行为不变）；`types/mastery.ts` / `services/mastery.ts` / `stores/mastery.ts`；review / notes store 调用 `invalidate`；路由 query 解析工具与单测。验收：后端作用域与全局队列测试通过、前端 store 失效测试通过。

  **E2 结果：**（2026-12-22）后端在 `commands/review.rs` 与 `lib.rs` 注册 `get_course_mastery`、`get_point_mastery_detail`，`get_review_queue` 新增可选 `knowledgePointId` / `includeDescendants`（camelCase 入参、拒绝未知字段）与响应 `scope` 字段；`review/queue.rs` 新增作用域校验（缺失知识点 `MASTERY_POINT_NOT_FOUND`、非法范围 `REVIEW_SCOPE_INVALID`）、按作用域过滤候选与 `next_due_at`，计数使用作用域候选池叠加全局剩余每日额度，全局无作用域时行为保持原样。`review::queue_tests` 4 项作用域测试与既有队列测试全部通过，`commands::review_tests` 同步更新。前端新增 `types/mastery.ts`、`utils/mastery.ts`、`utils/reviewRoute.ts`、`services/mastery.ts`、`stores/mastery.ts`（图层开关持久化、范围、请求令牌防迟到、错误解析、`revision` + `invalidate`），扩展 `services/review.ts`（队列作用域参数与错误码）、`stores/review.ts`（`queueScope` / 活跃作用域保持 / 评分与撤销后递增掌握度修订号）、`stores/notes.ts`（保存 / 删除 / 恢复版本）、`stores/trash.ts`（恢复 / 彻底删除 / 清空 / 子树操作）、`stores/aiCards.ts`（应用 / 撤销）与 `ReviewCardBrowser.vue`（重建 / 清理孤儿卡）调用 `invalidate`。测试新增 `reviewRoute.test.ts` 6 项、`services/__tests__/mastery.test.ts` 5 项、`stores/__tests__/mastery.test.ts` 8 项，并扩展 `services/review` 21 项、`stores/review` 28 项、`stores/notes` 9 项、`stores/trash` 9 项、`stores/aiCards` 10 项均通过；`vue-tsc --noEmit` 无错误。
- [x] **E3 图谱学习情况图层（0.5）**：`GraphView.vue` 开关 / 范围切换 / 图例 / 加载错误；`GraphCanvas` / `GraphNode` 徽标与无障碍标签；开关持久化；关闭恢复原视觉；不覆盖关系颜色；组件单测（开关、范围、错误、空数据、徽标）。验收：图层与原有图谱布局 / 关系类型显示无回归。

  **E3 结果：**（2026-12-22）`GraphView.vue` 工具栏新增「学习情况」开关（默认关闭，`localStorage` 键 `kgn:graph:mastery-layer` 持久化）、开启时显示「仅当前知识点 / 含子知识点」范围切换与可折叠 5 状态图例（图标 + 文字 + 色调）、课程 / 范围 / 修订号变化重拉；加载中非阻塞文案 `学习情况加载中…`，失败仅在图层区域显示 `学习情况加载失败` + 重试且不阻塞图谱；关闭时清空掌握度数据并恢复原画布视觉。`GraphCanvas.vue` 接收 `masteryByPoint`，掌握度更新时仅更新节点 `data.mastery` 不触发重新布局，语义关联边 `stroke` / `markerEnd` 保持类型颜色不变；`GraphNode.vue` 在标题栏展示状态徽标（短标签 + 色调类 + 图标）并提供完整 `aria-label` / `title` 摘要，无掌握度时回退原路径标签且不渲染徽标。测试：`GraphMasteryLayers.test.ts` 4 项（节点徽标 / 五种状态短标签与色调 / 图层关闭回退 / 画布更新不重排且关系边样式不变）与 `GraphView.mastery.test.ts` 4 项（默认关闭不请求、开关持久化 / 范围切换 / 图例折叠 / 关闭清理、加载中与错误重试及空数据、修订号重拉）通过；`npm run test:unit` 与 `npm run build` 回归通过。
- [x] **E4 详情面板证据、追溯与跳转（0.5）**：`GraphDetailPanel.vue` 学习情况区块、状态按钮、证据 / 规则 / 7 日趋势、错卡 / 到期卡列表、回看原文精确跳转、跳转复习页作用域；`ReviewView.vue` query 解析 / 作用域提示条 / 清除入口；与 2.1 笔记跳转兼容；组件 / 路由测试。验收：五种状态操作路径可用，错卡原文定位正确，列表不重复计数。

  **E4 结果：**（2026-12-22）`GraphDetailPanel.vue` 在图层开启时显示「学习情况」区块：状态徽标与统计范围、7 日窗口起止、证据行（活跃 / 到期 / 近 7 天复习与忘记含占比 / 累计复习）、规则文案（近 7 天忘记 ≥2 次且占比 ≥25%，或忘记 ≥3 次）、7 日趋势柱与 `title`、五种状态操作路径（`no_cards` 从笔记制卡、`insufficient` 开始学习、`due` 进入复习队列、`needs_consolidation` 查看错卡 + 进入复习队列、`stable` 查看趋势 + 继续学习）及 `查看全部卡片`；错卡按需展开、展示正面摘要 / 忘记次数 / 笔记名，`回看原文` 通过既有 `noteNav.open(card.knowledge_point_id, card.note_id)` 精确匹配原笔记并兼容 2.1 的有效 / 失效 / 冲突处理，失效笔记不误跳；到期卡列表独立展示并附「复习此卡」直达直属范围队列；详情加载中 / 错误重试 / 无数据回退互不干扰原关联与快捷操作。`ReviewView.vue` 解析 `tab` / `course` / `point` / `scope`（非法值忽略、空白值忽略）、今日页展示 direct / subtree 作用域提示条（含「每日额度仍按全局计算」）与「查看全部队列」清除入口（`router.replace` 全局路由并清除队列范围）、卡片页向 `ReviewCardBrowser` 透传裁剪后的 `initialCourseId`；`ReviewOverviewPanel.vue` 新增 `scoped_empty` 空态与清空 / 重新检查入口，全局空态保持原语义。测试：`GraphDetailPanel.mastery.test.ts` 3 项（证据 / 趋势 / 错卡与到期列表不重复 / 精确跳转与失效不跳转 / 五状态路径 / 错误重试与无数据及图层关闭保护）、`ReviewView.scope.test.ts` 4 项（subtree / direct / 非法值 / 空白 point、非法 tab 与 cards course、横幅清除与面板事件清除）、`ReviewOverviewPanel.scope.test.ts` 2 项、`ReviewCardBrowser.scope.test.ts` 2 项通过。
- [x] **E5 掌握度测试与联调（0.75）**：Rust 命令 + 队列集成测试；前端 store / 图谱 / 详情 / 复习页单测；评分 / 撤销 / 笔记保存 / 删除 / 恢复后图谱刷新验证；性能抽样（100 / 500 节点级别查询耗时记录，不做大规模优化）；手工验收。验收：§9 自动化项通过，记录查询耗时。

  **E5 结果：**（2026-12-22）自动化：Rust 新增 `commands::mastery_tests`（掌握度命令集成、camelCase 入参 / 未知字段拒绝、性能夹具）与 4 项队列作用域测试，全量 `cargo test` 为 660 passed / 0 failed / 3 ignored（含嵌入模型本地冒烟 ignored）；前端新增 / 扩展 store、图谱、详情、复习页测试，全量 `npm run test:unit` 为 48 文件 / 453 passed / 0 failed，`npm run build`（`vue-tsc --noEmit && vite build`）通过。刷新验证：评分 / 撤销后 `useMasteryStore().revision` 递增（`stores/review.test.ts`）、笔记保存 / 删除 / 恢复版本（`stores/notes.test.ts`）、回收站恢复 / 清理 / 清空 / 子树（`stores/trash.test.ts`）、AI 应用 / 撤销（`stores/aiCards.test.ts`）与 `GraphView.mastery.test.ts` 的修订号监听重拉课程 / 详情测试均通过；`ReviewCardBrowser` 重建 / 清理孤儿卡后失效也经组件测试验证。性能抽样（debug 构建、内存 SQLite、100 / 500 节点各 1 笔记 3 卡 8 条评分日志夹具，不做大规模优化）实测输出：
  `[mastery-perf] nodes=100 course_subtree=3.03ms course_direct=2.99ms point_subtree_detail=6.11ms point_direct_detail=2.84ms scoped_queue=2.01ms`
  `[mastery-perf] nodes=500 course_subtree=14.94ms course_direct=14.89ms point_subtree_detail=28.94ms point_direct_detail=13.68ms scoped_queue=6.14ms`
  手工验收限制：按安全约束未连接个人数据库、未使用真实 API Key、未在真实 Tauri 桌面窗口完成点击走查 / 视觉验收与重启读回；9.2 手工验收清单中的掌握度图谱条目仍待桌面端人工复核，本次结论基于 Rust 内存库集成测试、fake renderer 组件测试、store / service 单测与生产构建。

### P4 集成与交付验收（1.0 人日）

- [x] **F1 跨模块回归与桌面全流程验收（0.5）**：运行 `cargo test`、`npm run test:unit`、`npm run build`；回归 2.1 引用跳转 / 2.2 首页队列一致性 / 2.3 选区制卡；隔离测试库验证旧备份升级、单篇恢复（A 不影响 B）、整库恢复、单篇恢复与时序；桌面执行「写笔记 → 制卡 → 复习 → 返回原文 → 重启读回」与路线图 §1 场景（选文 AI 制卡 → 复习忘记 → 图谱提示 → 回原文 / 问助手）；记录未测真实模型项。验收：自动化全绿、桌面验收记录完整、无回归。
- [x] **F2 文档与路线图清单更新（0.5）**：新增 / 更新使用说明（笔记历史与回收站、AI 选文制卡、知识掌握度图谱；更新 `docs/间隔重复使用说明.md` 的队列作用域 / 掌握度说明）；更新 `docs/软件改进建议与版本路线图.md` 第一轮开发清单中已完成项与 3.x 状态（仅在实际验收通过后勾选）；记录迁移版本 8 与备份升级说明、已知限制。验收：文档与实现一致，链接有效。

  **F1 结果：**（2026-12-22）自动化回归全部通过：`cd src-tauri && cargo test` 为 660 passed / 0 failed / 2 ignored（另有嵌入模型冒烟 1 ignored，doc tests 通过）；`npm run test:unit` 为 48 文件 / 453 passed；`npm run build`（`vue-tsc --noEmit && vite build`）通过；2.1 / 2.2 / 2.3 既有测试及备份 / 云快照 / 迁移 / AI 规则回归均在通过列表中。隔离测试库（Tauri identifier `com.gaotiankai.knowledge-graph-notes.acceptance-p4-20261222`）桌面手工验收：单篇恢复 A 后 A 标记消失、正文与 6 张卡恢复，B 的标记 / SHA-256 前缀 / updated_at 不变且 1 张卡保留（恢复 A 不影响 B）；本地新备份（442368 字节）只读校验保留历史 9 版 / 回收站子树快照 1 / 卡片 9 / 日志 4 / 新表，整库恢复还原笔记 C 标记并生成 `knowledge_graph-before-restore-20261222-123203.db` 安全副本；笔记 / 知识点回收站恢复保留卡片进度并验证同级重名冲突自动改名「回收站演练（已恢复）」；Mock 模型下 AI 取消（延迟 5s 返回后提示已取消）、格式错误均不改原文且无提案 / 卡片 / 版本；重启隔离应用读回笔记 A/B/C、历史版本、回收站 40 天期限与空态、掌握度图层开启持久化与 4 个徽标（巩固 / 数据不足 ×2 / 尚无卡片）、五种状态图例、助手对话与复习页数据。验收期间发现并修复：Vue Flow 节点徽标刷新未生效（`GraphCanvas.vue` 同时更新节点数据并调用 `updateNodeData`，补充 `GraphMasteryLayers.test.ts`）、删除确认文案改为回收站语义（`utils/review.ts` 与课程 / 知识点 / 课程详情视图及相关测试）。日志与错误串抽查无明文密钥、选中文字、笔记正文或模型原文。未测项（如实记录）：按安全约束未使用真实 API Key 或调用真实模型；未连接真实 WebDAV；旧 v6 库启动升级与旧备份恢复仅由 Rust 测试覆盖、未在桌面手工执行；AI 成功应用 / 撤销 / 冲突 / 未授权兜底、掌握度全部详情跳转与作用域队列横幅、历史导入 / AI 改写快照与差异对比、回收站全隐藏面等未逐项桌面点击；完整连贯 §1 剧本仅完成分项验证。完整记录见 `docs/P4-三项重点建设手工验收记录-20261222.md`。个人库验收前后大小 / mtime / MD5 一致（`6606848` / `2026-12-21 22:43:32.711966900 +0800` / `4ae8d512119629e42f638c6c3ea1a702`）。
  **F2 结果：**（2026-12-22）新建 `docs/笔记历史与回收站使用说明.md`（历史来源与合并 / 50 条上限 / 比较恢复、笔记回收站 1–365 天期限与隐藏面、子树快照删除与恢复冲突 / 跳过计数 / 课程缺失阻断、迁移 007/008 与备份 / 云快照兼容、已知限制）；新建 `docs/AI选文制卡使用说明.md`（选区 1–4000 字、1–5 张、提供方闸门与云授权、严格 JSON / 依据 / 重复 / 插入规则、应用实际新增数与撤销、取消 / 超时 / 格式错误 / 冲突、错误码与限制）；新建 `docs/知识掌握度图谱使用说明.md`（7 日窗口、阈值与优先级、直属 / 子树去重、徽标 / 图例 / 详情操作、`point` + `scope` 作用域队列与全局额度提示、刷新时机、错误与限制）。更新 `docs/间隔重复使用说明.md`（版本与 v8、作用域队列、删除改为回收站语义、6.6 掌握度 / 6.7 AI 制卡 / 6.8 历史、7.1/7.2 备份表与旧备份升级至 v8、云指纹新表、隐私与已知限制、FAQ）；更新 `docs/用户手册.md`（6.1–6.3 删除 / 历史 / AI 制卡 / 回收站、6.7 图谱学习情况、6.10 schema v8 备份兼容）与 `docs/云端备份使用说明.md` 相关文档链接；更新 `docs/软件改进建议与版本路线图.md`（3.1 / 3.2 / 3.3 状态、第一轮清单勾选测试夹具与迁移 / 备份项、全流程项保留未勾选并注明未测项、§7 更新为 48 文件 / 453 测试与 Rust 660 passed / 0 failed / 2 ignored 及新文档链接）；新增 `docs/P4-三项重点建设手工验收记录-20261222.md`（含未测项说明）。

---

## 九、测试与验收

### 9.1 自动化测试

**Rust（`cd src-tauri && cargo test`）**

- 迁移：007/008 重放两次幂等；v6 测试库升级到 v8 表 / 默认设置存在；`current_schema_version()==8`；设置值非法（0 / 366 / 非整数）拒绝。
- 历史：首次保存无快照；自动保存 10 分钟内合并、超过窗口新增；导入 / AI 改写 / AI 制卡 / 恢复前强制快照；同内容不重复；50 条裁剪优先删 auto；版本列表 / 详情权限；恢复版本生成 `pre_restore`、更新标题正文、同步卡片（新增 / 孤儿化正确）、钩子触发；恢复 A 不改变 B 的正文 / updated_at / 卡片状态。
- 笔记回收站：删除后 `get_note` / `list_notes` / `search_notes` / `list_summaries` / 全局搜索 / 首页 / `list_review_cards` / `today_review_counts` / `get_review_queue` / `get_review_stats` / `next_due_at` / 掌握度均排除；精确 `resolve_point_note` 对已回收 A 返回失效且不落到 B；恢复后全部重新可见且卡片 id / state / log 未变；彻底删除级联；空 / 过期清理；保留期限边界与“只影响后续删除”；RAG 钩子在删除 / 恢复时以测试服务记录调用（Mock）。
- 子树回收站：删除知识点快照包含所有后代 / 笔记 / 版本 / 标签关系 / 卡片状态日志 / 关联 / 内部回收站标记；物理删除后课程 / 知识点 / 笔记 / 卡片消失；恢复还原原 ID 与进度、同名选项 rename 去重、父节点失效改挂根、关联端点缺失跳过计数、标签缺失跳过、原课程缺失拒绝、过期 / 重复恢复错误；删除 / 恢复课程；多笔记钩子去重；恢复 A 子树不丢其他笔记。
- AI 制卡：JSON 解析 / 截断 / 无效候选 / 空卡 / 非 JSON / Markdown 围栏错误；问答 / 挖空规范构建与解析结果；依据空白归一化核对；重复检测（现有活跃卡 + 同批）；插入位置与 2.3 规则对照（普通段落 / 代码块 / 列表 / CRLF / 中文 / 已存在制卡标记 / 选区在文首文末）；应用 5 选 2 只插入 2、实际新增计数（重复卡不新增）、同步摘要、快照、提案 applied / undo_json；应用前改笔记冲突不改原文；取消 / 超时 / 闸门失败零请求零写入；Mock 传输事件；拒绝 / 撤销 / 撤销冲突 / 回收站笔记拒绝；重复候选拒绝。
- 掌握度：状态优先级全表；阈值边界；7 日窗口按日切与时区；回收站 / 孤儿排除；直属 vs 子树唯一计数；daily 补零；weak_cards 排序截断；due_cards 排序；详情错误；队列作用域与全局限额组合（全局已复习额度影响作用域可入队数、全局行为不变、非法知识点拒绝）。
- 备份 / 云端：本地旧备份恢复自动建表；新备份保留四张新表数据；云快照 `FINGERPRINT_TABLES` 内容变更敏感、旧 v6 快照恢复成功、裁剪后新表仍在；恢复失败回滚不破坏安全副本。

**前端（`npm run test:unit`）**

- `noteDiff.test.ts`：相同 / 增删 / 中文 / CRLF / 空行 / 大段落截断 / 空内容。
- 服务测试：`noteHistory` / `noteTrash` / `aiCards` / `mastery` 的 Tauri 参数映射（camelCase）、错误解析。
- store 测试：笔记保存 / 删除 / 恢复 / AI 应用后的状态与失效调用；AI 制卡任务事件过滤（过期 job / 重复 finished / 取消 / 冲突 / 撤销 / 无提供方）；复习评分 / 撤销触发 mastery revision；队列作用域加载与清除。
- 组件逻辑测试：`NoteHistoryDialog`（比较选择、恢复确认、手动版本）；`TrashView`（页签、期限、恢复、清空确认、子树冲突选项）；`AiSelectionCardDialog`（勾选 / 编辑 / 依据未核对禁用 / 重复默认不选 / 取消不改正文 / 冲突提示 / 实际新增文案 / 重复点击防抖）；图谱开关 / 图例 / 徽标 / 详情 / 操作跳转 / 错误重试；复习页 query 解析与作用域提示。
- 兼容回归：2.1 引用跳转测试（含已删除 / 已回收来源）、2.2 首页可用性测试、2.3 选区制卡测试保持通过；更新因删除改为软删除而受影响的旧测试预期（只修改与新行为冲突的断言，并在说明中列出）。

### 9.2 桌面手工验收清单

> 检查口径：仅当该条目的全部子项都在真实桌面端手工验证通过后勾选；部分完成或由自动化覆盖的子项保留未勾选，并在 `docs/P4-三项重点建设手工验收记录-20261222.md` 第 4 节逐项注明。

- [ ] 历史：长文连续自动保存后仅 1 个合并基线；导入覆盖前出现 `导入覆盖前` 版本；AI 改写前出现版本；手动保存重要版本；两版本差异对比；恢复版本前自动保存当前稿，恢复后正文 / 标题 / 卡片更新；重启应用历史仍在；恢复 A 不影响 B。（桌面已验证手动重要版本、AI 制卡前 / 恢复前快照、恢复版本后正文与卡片更新、重启历史仍在、恢复 A 不影响 B；其余子项见验收记录第 4 节）
- [ ] 回收站：删除笔记后笔记库 / 全局搜索 / 首页 / 复习 / AI 检索均不可见；旧引用提示来源失效且不跳到同知识点另一篇；恢复后搜索 / 复习 / 学习进度（卡片状态与日志）回来；调整保留期限仅影响新删除；到期 / 清空 / 彻底删除符合文案；重启后过期清理生效。（桌面已验证回收站恢复保留卡片进度、保留期限设置重启保持；隐藏面与到期清理等见验收记录第 4 节）
- [ ] 子树回收站：删除含多篇笔记和复习进度的知识点 / 课程；回收站恢复预览展示冲突；原父节点删除后改挂根节点、重名自动改名 / 保留、失效关联跳过计数；恢复后知识树 / 笔记 / 卡片进度 / 版本完整；原课程不存在阻断提示。（桌面已验证子树恢复保留笔记 / 卡片进度与同级重名冲突自动改名；其余冲突选项见验收记录第 4 节）
- [ ] 旧库 / 备份：用隔离测试库验证 v6 旧库启动升级；旧备份恢复后新表可用；新备份恢复保留历史 / 回收站 / 子树快照；单篇恢复 A 不丢 B 的新修改。（桌面已验证新备份恢复保留历史 / 回收站 / 子树快照与单篇恢复 A 不丢 B；v6 旧库 / 旧备份升级由 Rust 测试覆盖，未桌面手工执行）
- [ ] AI 制卡：选文生成 5 张、编辑并勾选 2 张，确认只新增 2 张（若勾选重复卡，实际新增数如实显示）；取消生成原文与选区不变；Mock / 超时 / 格式错误不改原文；生成期间修改笔记再确认出现冲突且不写入；未授权云端显示原因且手动制卡可用；应用后撤销恢复原文与卡片状态；销毁性重复点击不会重复插入；重启后笔记一致。（真实模型补充验收已验证选文生成 5 张、编辑勾选 2 张新增 2 张、重复卡恢复计数、生成后修改笔记冲突、应用后撤销、重启读回；Mock 取消与格式错误不改原文已在桌面验证；未授权云端 / 重复点击 / 超时等由自动化覆盖，见验收记录第 4、6 节）
- [ ] 掌握度图谱：开关默认关闭且重建图谱视觉不变；开启后五种状态节点徽标 / 图例正确；`需要巩固` 显示 7 天忘记次数 / 总评分次数 / 区间并列出错卡；`回看原文` 打开精确笔记；`待复习` 进入限定队列且提示“每日额度仍全局”；直属 / 含子知识点切换范围文案与计数正确；评分 / 撤销 / 保存笔记后回到图谱状态刷新；关闭图层恢复关联类型配色；加载失败不阻塞图谱。（桌面已验证默认关闭、开启后重启保持、4 个状态徽标与五种状态图例；其余细节见验收记录第 4 节）
- [ ] 全流程：按路线图 §1 场景在桌面端完整走通，并完成「写笔记 → 制卡 → 复习 → 返回原文 → 重启读回」；检查备份恢复后上述数据仍可读回。（真实模型补充验收已在桌面走通 AI 选文制卡应用 → 评分忘记 → 图谱提示需要巩固 → 错卡回原文 / 助手问答 → 重启读回；备份恢复读回此前已单独验收，未在真实模型数据上重复执行，见验收记录第 4、6 节）
- [x] 记录真实模型测试（如可用）与未测项；确认错误串 / 日志 / 事件不包含明文密钥与选中文字 / 笔记正文 / 模型原文。（原始 Mock 验收记录未测项；2026-12-22 获授权后已完成真实模型补充验收并记录于第 6 节；日志抽查 0 命中密钥 / 选中文字 / 笔记正文 / 提示词 / 模型原文）

### 9.3 测试数据建议

- 隔离 SQLite 测试库：2 门课程；同一知识点 2 篇笔记（A 含 2 张活跃卡 + 1 张孤儿卡且各有历史评分日志，B 较新）；不同每日限额设置；7 天窗口内混合评分（含 `rating=1` 日志）；回收站中 1 篇笔记（含卡片与日志）；已删除知识点子树快照；旧 v6 数据库文件 / 旧云快照夹具。禁止连接个人数据库做破坏性验证。

---

## 十、交付物清单

| 类别 | 交付物 |
| --- | --- |
| 迁移 | `src-tauri/migrations/007_note_history_trash.sql`、`008_ai_cards.sql`，`db/mod.rs` 注册与启动清理 |
| 后端代码 | `commands/{note,note_history,note_trash,trash_subtree,ai_cards,course,knowledge_point,search}.rs` 相关改动；`review/{history,trash,subtree_trash,ai_cards,mastery,queue,stats,sync,markdown}.rs`；`assistant/{gate,transport,card_generation,actions}.rs`；`rag/{hooks,indexer}.rs` 过滤；`backup` / `cloud_backup/snapshot.rs` 表清单；`models/{notes,ai_cards,mastery,review}.rs`；路由注册 |
| 前端代码 | `src/views/TrashView.vue`、`src/views/GraphView.vue`、`src/views/ReviewView.vue`、`src/views/NotesView.vue` 等；`components/notes/{NoteWorkspace,NoteHistoryDialog,AiSelectionCardDialog,SelectionCardPreviewDialog,MarkdownImportDialog}.vue`；`components/graph/{GraphCanvas,GraphNode,GraphDetailPanel}.vue`；`stores/{notes,review,mastery,aiCards,graph}.ts`；`services/{notes,review,noteHistory,noteTrash,aiCards,mastery}.ts`；`types/{...,aiCards,mastery}.ts`；`utils/{noteDiff,review}.ts`；router / layout / 图标 |
| 测试 | 新增 / 更新的 Rust 单测、集成测试与前端 vitest 测试；隔离测试夹具；手工验收记录（含未测项说明） |
| 文档 | `docs/笔记历史与回收站使用说明.md`（新建）或等价章节；`docs/间隔重复使用说明.md` 更新（AI 制卡 / 掌握度 / 队列作用域）；`docs/软件改进建议与版本路线图.md` 第一轮清单与 3.x 状态更新；迁移 v8 与备份兼容说明 |

---

## 十一、排期参考

| 顺序 | 任务 | 人日 | 前置 | 里程碑 |
| --- | --- | --- | --- | --- |
| 1 | C0 约定与夹具 | 0.5 | 无 | 约定 / 夹具评审通过 |
| 2 | C1–C2 历史迁移 + 保存策略 | 1.5 | C0 | 历史快照 / 恢复后端可用 |
| 3 | C3 回收站后端与过滤 | 1.0 | C1 | 回收站隐藏 / 恢复后端可用 |
| 4 | C4 历史与回收站前端 | 1.25 | C2、C3 | 单篇历史 + 回收站界面闭环 |
| 5 | C6 备份 / 云兼容 + C5 子树回收站 | 1.25 | C3 | 3.1 完整交付（子树为第二阶段） |
| 6 | D1–D3 AI 制卡后端 | 2.25 | C1（保存核心 / 回收站过滤） | AI 制卡后端 + Mock 全链路 |
| 7 | D4–D5 AI 制卡前端与测试 | 1.25 | D1–D3 | 3.2 完整交付 |
| 8 | E1–E2 掌握度计算 + 队列作用域 | 1.25 | C3（回收站过滤） | 掌握度后端 + 队列作用域 |
| 9 | E3–E5 图谱图层与测试 | 1.75 | E1、E2 | 3.3 完整交付 |
| 10 | F1–F2 回归 / 桌面验收 / 文档 | 1.0 | 全部 | 发布候选 |

总计约 13 人日；C5、D、E 可按人员情况部分并行（D 与 E 只共享 `C1/C3` 基线和测试库夹具，互不改同一核心文件；合并前跑交叉回归）。

---

## 十二、风险与待确认事项

| 风险 / 待确认 | 影响 | 缓解 / 默认处理 |
| --- | --- | --- |
| 回收站过滤遗漏某条 SQL（搜索 / 复习 / RAG 扫描 / 统计） | 已删除笔记仍泄露或产生幽灵到期卡 | 建立公共过滤片段 / 查询帮助函数并逐条列测试；第九章测试清单逐项覆盖；代码评审搜索 `FROM notes` / `JOIN notes` 审计 |
| 子树快照数据不完整或恢复 FK 顺序错误 | 恢复丢数据 / 进度 / 关联或恢复失败 | 快照格式版本化；完整字段清单测试；单事务 + 回滚测试；恢复后校验计数与卡片状态 / 日志一致；大子树记录耗时 |
| 旧快照 / 旧备份因表清单变化被误拒 | 设备迁移 / 灾难恢复失败 | 不把新表加入 `CORE_REQUIRED_TABLES` / `SOURCE_REQUIRED_TABLES`；恢复后重放迁移；旧 v6 备份 / 快照恢复测试作为 C6 关口；跨 schema 恢复拒绝逻辑不改 |
| 云快照升级后指纹变化触发额外一次上传 | 首次升级多一次快照 | 属预期，文档与测试注明；不改变快照裁剪规则；若团队更在意可仅对最新表结构计算，但优先保证新表变更可检测 |
| 回收站恢复后的复习状态与 `review_stats` 预测 / 孤儿保留冲突 | 统计 / 队列口径不一致 | 卡片状态 / 日志原样保留；回收站过滤集中在查询层；恢复后跑 review 模块回归；孤儿清理不标记回收站卡片 |
| AI 模型 JSON / 挖空格式不稳定 | 用户反复看到格式错误 | 提示词严格约束 + 候选级校验 + 错误可重试；首期不自动重试（结果可预期）；保留手动制卡兜底；记录真实模型表现到 D5 |
| Rust 与 TS 选区插入 / 清洗规则不完全一致 | AI 制卡与手动制卡体验不同、边界 bug | 把 2.3 的边界用例（中文、混合换行、代码块、已有制卡标记、特殊 `::` / `{{`）复制为 Rust 对照测试；以解析器输出为准 |
| AI 应用 / 撤销与笔记编辑自动保存竞态 | 覆盖用户输入或错误冲突 | 应用前再次 `flushSave()` + 后端哈希校验；应用 / 撤销返回笔记后重置 store 已保存状态；进行中 busy 禁用编辑提交；冲突不覆盖；补竞态单测 |
| 掌握度阈值不合用户直觉或样本口径争议 | 误报 / 漏报 | 首期展示完整证据与区间、规则文案，不做综合评分；阈值集中常量并返回给前端；C0 可最终微调但需同步文档与测试；后续再基于数据验证规则 |
| 子树统计父子重复计数 | 用户误解掌握度 | 返回 `scope` 并在界面明确「仅当前知识点 / 含子知识点」；按唯一卡片 ID 聚合；图例 / 详情标注；禁止前端相加 |
| 掌握度刷新遗漏（评分后不更新） | 状态陈旧 | `stores/mastery.ts` revision + review / notes store 显式失效；图谱可见时重拉；组件测试覆盖评分 / 撤销 / 保存 / 回收站恢复 |
| 大量笔记 / 版本导致历史与回收站列表变慢 | 页面卡顿 | 版本列表分页 / 上限 50 裁剪；回收站列表轻量字段 / excerpt；子树快照按事务处理；E5 / F1 记录查询耗时，必要时再优化 |
| 版本恢复 / AI 制卡涉及待保存草稿 | 用户丢稿 | 所有入口先 `flushSave()`；恢复前写 `pre_restore` 快照；失败保留草稿与错误提示；测试覆盖保存竞态 |
| 第三方模型返回 HTML / 恶意 Markdown | XSS | 候选预览继续使用既有 `renderMarkdown` 安全配置；差异比较用文本节点；不把模型原文拼接到错误 HTML |
| 手动测试依赖真实模型 / 云服务不稳定 | 验收阻塞 | 所有核心验收用 Mock 传输自动化覆盖；真实模型项单独记录，允许失败时标注未测，不阻断代码级 DoD |
| 待确认：子树恢复的跨课程关联失效是否允许重新映射端点 | 恢复 UI 复杂度 | 首期默认跳过失效关联并在预览列出数量，不做重新映射；如需映射另立后续任务 |
| 待确认：知识点作用域复习是否应影响每日额度 | 额度语义争议 | 默认锁定不改全局额度（D16），界面明确提示；若产品希望独立额度，后续另立任务 |

---

## 十三、完成定义（DoD 勾选）

- [ ] 迁移 `007` / `008` 幂等、旧库升级与恢复路径验证通过；启动清理过期回收站与过期提案。
- [ ] 3.1：单篇历史快照策略、比较、恢复、50 条裁剪、导入 / AI / 手动触发；笔记回收站隐藏 / 恢复 / 清理 / 期限设置 / 全链路过滤 / RAG 钩子；子树快照删除与带冲突选项恢复；备份 / 云快照新旧兼容；A 恢复不丢 B。
- [ ] 3.2：选区 1–4000 字校验、类型 / 数量、后台生成与取消 / 超时 / 错误、依据核对、重复标记、逐张编辑勾选、只应用选中候选、哈希冲突、实际新增数、撤销、拒绝 / 过期、无授权手动兜底；原文在取消 / 超时 / 格式错误 / 冲突时保持不变。
- [ ] 3.3：掌握度口径 / 优先级 / 证据 / 阈值 / 7 日趋势 / 错卡与到期卡、直属与子树去重、回收站 / 孤儿排除；队列作用域与全局额度提示；图谱开关 / 图例 / 徽标 / 详情 / 操作跳转 / 刷新；关闭图层不影响原图谱。
- [ ] 前端类型、服务、store、页面 / 弹窗、图标与路由完成；`npm run test:unit`、`npm run build` 通过。
- [ ] Rust 模块、命令、事件、测试与 Mock 端到端完成；`cd src-tauri && cargo test` 通过。
- [ ] 第九章桌面手工验收完成并记录未测项；无明文密钥 / 正文 / 提示词 / 模型响应进入日志或错误。
- [ ] 使用说明、路线图清单与迁移 / 备份说明更新完成。
