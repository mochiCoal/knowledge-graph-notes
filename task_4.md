# 学习助手笔记 @ 提及任务书（方案 B：输入框内联 @ 笔记 + 整理目标显式化）

> 依据文档：`task_2.md`（学习助手既有约定）、`task_3.md`（迁移 / 回收站过滤 / 助手动作与上下文约定）、`docs/学习助手使用说明.md`、`docs/软件改进建议与版本路线图.md`  
> 对应问题：从笔记页点击「AI 整理」后，无法在对话中确认正在整理哪一篇笔记；同知识点只有 `knowledgePointId` 时后端默认取最近更新笔记，目标不可见也不可靠  
> 版本：v1.0（2026-12-22）  
> 预计工期：约 6.5 人日（P0 0.5 + P1 1.0 + P2 1.0 + P3 3.0 + P4 1.0）  
> 状态：P0–P4 已完成（M0–M11）
> 说明：本任务书仅冻结方案与验收口径，不修改任何业务代码。方案 B 指在输入框内编辑**结构化内联 `@笔记` 提及**（不是发送后解析普通文本 `@标题`），从笔记页进入时自动带入当前笔记，输入 `@` 时可搜索选择笔记，并在发送、保存、读回、提示词与动作目标全链路保留该结构化信息。

---

## 阶段总览

| 阶段 | 实施任务 | 主要内容 | 人日 |
| --- | --- | --- | --- |
| P0 方案确认与夹具 | M0 | 锁定默认约定、消息 / 编辑器 / 路由 / 错误码口径，准备隔离测试夹具 | 0.5 |
| P1 数据与发送后端 | M1–M2 | 迁移 `009`、提及模型与校验、消息写入 / 读回、默认标题与历史状态 | 1.0 |
| P2 助手上下文与检索 | M3–M4 | 整理模式目标 / 参考笔记提示与动作保护、问答模式检索范围限定 | 1.0 |
| P3 前端编辑器与展示 | M5–M9 | 提及工具 / 类型 / 服务 / store、内联编辑器与 `@` 选择器、笔记页入口、历史 / 顶栏 / 重试 | 3.0 |
| P4 回归与交付验收 | M10–M11 | 全量自动化回归、桌面手工验收、文档与使用说明更新 | 1.0 |
| **合计** | **M0–M11** | 学习助手笔记 @ 提及首期 | **约 6.5** |

建议交付顺序：**P0 → P1 → P2 → P3 → P4**。P1 的迁移与存储先行，P2 只依赖 P1 的已校验提及模型；P3 的编辑器与展示可先基于 P1 的 DTO 做静态开发，最终联调以真实 Tauri 命令为准。

---

## 一、任务目标

### 1.1 完成后应达到的效果

1. **整理目标显式可见**：从笔记页点击「AI 整理」后跳转到学习助手，输入框内自动出现当前笔记的内联 `@标题` 提及，并带有 `整理当前笔记` 草稿；顶部上下文与发送后的用户消息均清楚显示本次整理的笔记，不再只显示知识点名称。
2. **输入 `@` 直接选择笔记**：在输入框任意位置输入 `@` 打开笔记选择器，支持按标题 / 内容搜索、键盘上下选择、Enter / Tab 确认、Esc 关闭、中文输入法组合态不误触发；选中后插入不可拆分的笔记提及 token，支持多个提及（最多 5 篇）与整块删除。
3. **结构化发送与持久化**：提及不依赖从正文解析 `@标题`，而是作为结构化字段随消息发送、校验、落库并读回；重启应用、切换会话、重试消息时仍能恢复提及及其目标角色。
4. **后端不再猜测明确目标**：整理模式（`agent`）中第一个结构化提及为**整理目标**，后续提及为**参考笔记**；有明确目标时必须围绕该 `note_id` 读取与提议改写，不得回退到同知识点最近更新笔记，也不得改写参考笔记。仅有 `整理当前笔记` 而无目标提及时给出明确提示并阻止发送。
5. **问答模式可限定检索范围**：问答模式（`qa`）中的提及全部作为**限定笔记**，RAG 检索只在所选笔记范围内进行；检索为空时如实提示，不得回退到未选笔记。
6. **历史与状态可解释**：已发送用户消息在气泡内以 chip 展示提及；会话默认标题体现目标笔记（如 `整理：链表笔记`）；目标笔记后来被移入回收站或彻底删除时，历史消息仍可读并标明该提及已失效；不改变既有消息、来源、动作与备份的兼容性。

### 1.2 本期完成定义（DoD）

迁移 `009`、后端模型 / 校验 / 落库 / 读回 / 标题 / 提示词 / 检索过滤 / 动作目标保护、前端内联编辑器 / 选择器 / 路由自动提及 / 消息与顶栏展示 / 重试、工具函数与自动化测试、桌面手工验收、使用说明更新全部完成；`cd src-tauri && cargo test`、`npm run test:unit`、`npm run build` 通过；无明文密钥、笔记正文、提示词、模型原始响应或提及文本进入新增日志 / 错误串；未新增前端或 Rust 运行时依赖。

---

## 二、范围与默认约定

### 2.1 本期包含

| 模块 | 内容 |
| --- | --- |
| 迁移与数据 | 追加 `009_assistant_mentions.sql`（`chat_message_mentions` 表与索引），`MIGRATIONS` 数组扩展至 9 个脚本，`current_schema_version()` 变为 9；不修改既有 `001`–`008` 脚本与既有表结构 |
| 后端校验与存储 | `start_chat_run` 的 `options` 增加可选 `mentions`；发送前校验结构、数量、去重、偏移、标题与笔记活跃状态；在既有 `persist_run_start` 事务内写入用户消息提及；会话默认标题、按消息读回提及与笔记可用状态 |
| 整理模式上下文 | 明确目标笔记的焦点提示、参考笔记提示、提示词长度预算优先级；`propose_update_note` 目标保护；无目标时仅对快捷指令 `整理当前笔记` 强制要求先选笔记 |
| 问答模式检索 | 提及的笔记 ID 作为检索过滤范围；本地 / 云端检索链路均生效；不因范围检索为空回退缩小后的结果 |
| 前端编辑器 | 新内联提及编辑器（`contenteditable` 原子 token，无新增富文本库）；IME、光标、整块删除、复制粘贴、撤销重做、字数统计、无障碍与禁用态 |
| 笔记选择器 | 输入 `@` 触发、搜索活跃笔记、键盘导航、空结果 / 加载 / 错误态、重复笔记与上限提示 |
| 路由与入口 | `NoteWorkspace` 的 AI 整理路由携带当前 `noteId`；`AssistantView` 消费后查询笔记并自动插入提及；无效 / 已回收笔记给出提示 |
| 展示与交互 | 用户消息气泡提及 chip；顶栏「整理目标」上下文；会话默认标题；动作卡片继续显示目标笔记标题；重试携带原提及；失效提及样式 |
| 测试与文档 | Rust / 前端新增与回归测试、隔离夹具、桌面手工验收记录、`docs/学习助手使用说明.md` 更新 |

### 2.2 本期不包含

- `@` 知识点、课程、标签、复习卡片或命令；仅支持 `@` 笔记；
- 输入框富文本格式（加粗 / 列表 / Markdown 渲染 / 图片 / 附件）；输入框仍是纯文本语义，仅额外支持原子提及 token；
- 点击历史消息中的提及 chip 跳转到笔记页（首期仅展示与失效提示，跳转可另立任务）；
- 编辑已发送消息、从历史消息删除提及、单条消息切换目标角色；
- 自动实时监听笔记重命名并刷新编辑器中 token 的展示标题；发送时以后端当前笔记标题用于提示与动作，历史展示保留发送时快照；
- 为每个会话保存独立未发送草稿（沿用现有单页草稿行为）；
- 让模型自动推荐 / 插入 `@` 笔记，或把提及做成 Agent 工具参数之外的新动作类型；
- 修改 `chat_actions` 类型 CHECK 约束、`chat_messages` 既有列或 `chat_conversations` 既有列；
- 新增前端或 Rust 运行时依赖（不得引入 tiptap / prosemirror / lexical 等富文本库）。

### 2.3 默认约定（M0 确认后冻结，实施中不得静默变更）

| 编号 | 约定 |
| --- | --- |
| D1 | **迁移与幂等**：新增 `src-tauri/migrations/009_assistant_mentions.sql`，仅使用 `CREATE TABLE IF NOT EXISTS` / `CREATE INDEX IF NOT EXISTS`，不修改既有表、不使用 `ALTER TABLE`；迁移可重复执行。`db/mod.rs` 的 `MIGRATIONS` 追加 `009_assistant_mentions`，`current_schema_version() == 9`，同步更新版本 / 迁移清单测试。 |
| D2 | **提及存储模型**：新增 `chat_message_mentions` 表，保存 `message_id`、`conversation_id`、`note_id`、发送时显示标题快照 `note_title`、角色 `target/reference`、正文中的 Unicode 字符偏移 `start_offset/end_offset` 与 `created_at`。不建立到 `notes` 的外键，确保笔记移回收站 / 彻底删除后历史消息仍可读；删除消息 / 会话时随外键级联删除。 |
| D3 | **偏移口径**：`start_offset` / `end_offset` 为**最终消息正文（先去除首尾空白）按 Unicode 标量值计数**的 0-based、左闭右开偏移（与前端 `[...text]`、Rust `.chars()` 一致），不是 UTF-16 code unit、不是 UTF-8 字节。span 文本必须严格等于 `@` + 规范化后的 `note_title`。 |
| D4 | **标题快照与活跃校验**：发送时 `note_id` 必须存在且不在 `note_trash`；`note_title` 去首尾空白后 1–200 字符，不含 `\r` / `\n` / 控制字符，用于展示快照；提示词与动作目标以数据库当前标题和 ID 为准。展示标题与数据库当前标题不一致时允许发送，不因重命名失败；笔记已删除 / 已入回收站则拒绝。 |
| D5 | **角色规则**：按 `start_offset` 升序，`agent` 模式第 1 个提及为 `target`、其余为 `reference`；`qa` 模式所有提及均为 `reference`（语义为限定检索笔记）。角色由后端计算并持久化，前端不传 `role`。 |
| D6 | **数量与结构限制**：每条消息最多 5 个提及；`note_id` 不可重复；偏移不可重叠且按起点升序；单条消息仍受既有 4000 字限制（按去空白后的内容字符数）；提及 token 文本计入 4000 字。超过限制或结构非法返回 `CHAT_MENTION_INVALID`，不创建会话 / 消息、不发起模型请求。 |
| D7 | **发送协议兼容**：保持 `start_chat_run(app, conversationId, content, options)` 签名与返回值不变；在 `ChatRunOptions` 增加 `#[serde(default)] mentions: Vec<ChatMentionInput>`，输入字段为 camelCase：`{ noteId, title, startOffset, endOffset }`，并继续 `deny_unknown_fields`。旧调用方不传 `mentions` 等价空数组；`ChatRunContext` 保持只承载 `knowledgePointId`。 |
| D8 | **整理目标强制规则**：`agent` 模式存在 `target` 提及时，后端必须按该 `note_id` 构造目标上下文，禁止再用 `get_note_by_point` / 最近更新笔记猜目标；`propose_update_note` 只允许提交到该目标笔记，指向其他笔记返回工具错误且不创建动作。无提及时保留既有知识点 / 最近笔记行为，但当 `mode = agent` 且消息正文 trim 后恰为快捷指令 `整理当前笔记` 时，返回 `CHAT_MENTION_REQUIRED: 请先输入 @ 选择要整理的笔记`（前后端双重拦截）。 |
| D9 | **问答检索范围**：`qa` 模式存在提及时，检索过滤增加 `note_ids = 提及的 note_id 去重列表`，在本地 / 云端检索候选过滤链路上生效，不仅做检索后截断；范围检索为空返回既有 `retrieval_status = "empty"`，不得丢弃范围再查全库。无提及的问答保持既有行为。 |
| D10 | **提示词预算**：沿用 `AGENT_SYSTEM_PROMPT_MAX_CHARS = 2200`；明确目标 / 参考笔记块放在焦点块优先位置，目标 `note_id` 必须完整保留，参考笔记列表超出预算时按提及顺序截断并保证块结构完整。有明确目标时焦点块不得再附带猜测的「当前笔记：...」。 |
| D11 | **编辑器形态**：输入框改为自定义 `contenteditable` 原子 token 编辑器；token 元素绑定 `data-note-id` / `data-note-title` / `data-mention-id`，`contenteditable="false"`；序列化以 DOM 中 token 为准，输出 `{ content, mentions[] }`，同步维护 token 与结构化提及，不出现「DOM 有 token 但提及数组缺失」或反向不一致。 |
| D12 | **编辑器交互**：Enter 在无选择器且非组合态时发送、Shift+Enter 换行；选择器打开时 Enter/Tab 选中当前项、Esc 关闭且不发送；Backspace / Delete 在 token 边界整块删除；支持自定义撤销 / 重做（至少覆盖输入、插入 token、删除 token、粘贴），不依赖浏览器对 `contenteditable` 的原生 token 撤销。粘贴仅插入纯文本，不把粘贴的 `@标题` 自动识别为提及。 |
| D13 | **提及选择器**：输入 `@` 打开列表，`@` 后到光标前的连续非空白文本作为查询词；空查询展示最近更新活跃笔记（按 `updated_at` 倒序，最多 12 条），非空查询复用 `search_notes`（已排除回收站）取前 12 条；无结果 / 加载 / 失败有明确文案。选择后替换 `@查询词` 为 token 并在其后补一个空格（若后续无空白）。重复笔记不重复插入、最多 5 篇。 |
| D14 | **笔记页入口**：`NoteWorkspace.openAiOrganize()` 在 `flushSave()` 后调用 `buildAssistantOrganizeRoute(selectedPointId, selectedNoteId)`；路由 query 增加 `note=<noteId>`，保持 `mode=agent&kp=<kp>&draft=整理当前笔记`。`AssistantView.consumeRouteQuery()` 查询该笔记且校验活跃后，自动插入 `@{title}` token 并填充 `整理当前笔记`；查询失败 / 已回收仅提示「目标笔记已删除或不可用，请重新选择」，不插入假目标。消费后仍 `router.replace({ path: '/assistant' })` 清除 query。 |
| D15 | **持久化与读回**：`persist_run_start` 在同一事务内写入用户消息与 `chat_message_mentions`（UUID 主键、角色、偏移、快照标题、会话 ID）；`get_chat_conversation` 返回每条 `ChatMessage` 的 `mentions: Vec<ChatMessageMention>`，含实时计算的 `note_status: "available" | "trashed" | "missing"`；旧消息 / 旧会话无记录时返回空数组。`ChatConversationSummary` 结构不变。 |
| D16 | **默认标题**：新建会话且首条消息在 `agent` 模式有 `target` 提及时，标题为 `整理：{target 快照标题}`，总长按既有 30 字符上限截断；`qa` 模式有提及时为 `问答：{首个提及标题}` 截断；无提及继续使用既有 `default_conversation_title(content)`。既有会话不自动改名。 |
| D17 | **界面上下文**：`AssistantTopBar` 在 `agent` 模式显示明确的「整理目标」笔记 chip（优先当前草稿的目标提及；草稿为空时回退当前会话最近一条用户消息的 `target` 提及；新会话 / 清空后清空）；无明确目标时不显示猜测笔记。用户消息气泡按偏移切分文本并渲染提及 chip（`整理目标` / `参考` / `限定检索` 的样式或 tooltip 区分）；`note_status != "available"` 时置灰并标注「已失效」。 |
| D18 | **重试与错误**：`retryMessage` 复用原用户消息的提及（输出提及转为输入提及）再次发送；原提及笔记已删除 / 已回收时由后端返回 `CHAT_MENTION_INVALID`，界面展示错误且不写入新消息。发送失败保留草稿与提及，不清空编辑器；发送成功后才清空。 |
| D19 | **错误与隐私**：新增错误码 `CHAT_MENTION_INVALID`、`CHAT_MENTION_REQUIRED`，统一 `代码: 中文提示`；错误串、日志与事件不得写入笔记正文、消息正文、提及标题快照、提示词、模型原始响应、API Key。本地 SQLite 保存提及结构与标题快照属预期（随本地备份 / 云快照保存）；问答模式仅将限定笔记范围内检索到的内容发送给所选提供方。 |
| D20 | **备份与兼容**：新表随整库本地备份 / 云快照自然保存，`CORE_REQUIRED_TABLES` / `SOURCE_REQUIRED_TABLES` 不新增该表，旧快照 / 旧备份恢复后由迁移自动建表；按现有 `chat_*` 表策略不修改 `FINGERPRINT_TABLES`（当前 chat 表不在该清单中），不改变既有快照裁剪规则。迁移 `009` 只建表，不回填旧消息提及。 |

---

## 三、现状与可复用资产

### 3.1 现有实现要点（已核对）

| 领域 | 现状 | 复用 / 注意 |
| --- | --- | --- |
| 输入框 | `src/components/assistant/AssistantComposer.vue` 为纯 `<textarea>`，支持 4000 字统计、Enter 发送 / Shift+Enter 换行、IME 组合态、快捷指令 chip、自适应高度、`focus()` / `setDraft()`、`disabled/disabledReason/busy/sending` | 保留外层布局、快捷指令、底部计数与按钮；替换内部输入为提及编辑器；并保留现有 `send/stop` 事件语义 |
| 路由入口 | `NoteWorkspace.vue` 的 `openAiOrganize()` 先 `flushSave()`，随后 `buildAssistantOrganizeRoute(notes.selectedPointId)`；`utils/assistant.ts` 解析 `mode/kp/draft`，`AI_ORGANIZE_DRAFT = '整理当前笔记'` | 扩展 route query `note` 与 route builder 第二参数；`parseAssistantRouteQuery` 增加 `noteId`；保持旧 query 兼容 |
| 视图与草稿 | `AssistantView.vue` 自己持有 `draft` ref，`consumeRouteQuery()` 应用 `mode/kp/draft` 并清 query；`openNewConversation()` 清空 draft；`AssistantTopBar` 只显示知识点 `topic`；`AssistantMessageItem` 用户气泡直接渲染纯文本 `message.content` | `draft` 旁新增 `draftMentions`；顶栏增加目标 chip；消息气泡改为按 mentions 分段渲染；选择会话 / 新建 / 发送成功时正确清理或保留草稿 |
| 发送链路 | `stores/assistant.ts::sendMessage(rawContent)` 构造 `ChatRunOptions { mode, providerId, useRetrieval, context: { knowledgePointId } }`；`assistantApi.startRun()` 通过 `mapRunOptions()` 发送 `start_chat_run`；`retryMessage()` 仅取上一条 user 文本重发 | `sendMessage` 增加 mentions 参数并透传；重试带上原 mentions；错误保持 `parseAssistantError` 逻辑；更新 `AssistantView.test.ts` 的 Composer stub |
| 类型 / 服务 | `types/assistant.ts` 的 `ChatMessage` 无提及字段；`services/assistant.ts::mapRunOptions` 只映射 `knowledgePointId`；`ChatRunOptions` / `ChatRunContext` 为 camelCase `deny_unknown_fields` | 扩展类型与服务映射；`ChatMessage.mentions` 输出 snake_case；输入结构 camelCase；旧测试夹具补空数组或可选读取 |
| 后端运行与持久化 | `assistant/service.rs`：`validate_content()` trim 后校验 4000 字；`start_chat_run()` 先解析提供方、检查会话、占位、调用 `persist_run_start()` 事务写 conversation / user message / assistant streaming；`WorkerContext` 持有 `options`；`default_conversation_title()` 取首行前 30 字 | 新增提及结构 / DB 校验在写库与预留 run 之前完成；`persist_run_start` 同事务写入提及；`WorkerContext` 增加已解析提及；默认标题按 D16 扩展 |
| 后端提示词 | `assistant/prompt.rs` 的 `build_agent_prompt()` 依次拼接固定系统提示、`build_agent_focus_block(conn, focus_point_id)`、场景引导；`build_agent_focus_block` 会查询知识点下 `ORDER BY n.updated_at DESC, n.rowid DESC LIMIT 1` 的笔记并提示先读取；总预算 2200 字 | 有明确目标时改用显式目标 / 参考笔记块，禁止再输出猜测笔记；无目标保持原逻辑；新增参数与提示词单测 |
| 后端工具与动作 | `assistant/tools.rs` 已提供 `get_note`、`get_note_by_point`、`search_notes`、`propose_update_note`、`propose_attach_tag` 等；`ToolContext` 当前只有 `conn/registry/settings`；`service.rs` 在工具执行时构造 `ToolContext` | 为 `ToolContext` 增加可选目标笔记保护上下文；`propose_update_note` 校验目标；保留既有动作类型与 `chat_actions` 表 |
| 助手命令与读回 | `commands/assistant.rs::load_messages()` 直接查询 `chat_messages` 组装 `ChatMessage`；`get_chat_conversation_in_conn` 返回 `messages/actions`；`list_chat_conversations_in_conn` 统计消息数 / 预览 / 待确认动作；`models/assistant.rs` 的 `ChatMessage` 无 mentions 字段且测试断言精确字段集 | 读回时批量加载 `chat_message_mentions` 并附加到消息；更新现有精确字段 / 序列化测试；旧库无表时迁移已建空表 |
| 问答上下文 / RAG | `assistant/prompt.rs::build_qa_context_with_top_k()` 调 `query_retrieval_in_conn(conn, registry, query, top_k, routing, filters)`；`models/rag.rs::RetrievalFilters` 当前支持 `course_ids/knowledge_point_ids/tag_ids/min_similarity`，无 `note_ids`；后端已有 `note_trash` 排除 | 扩展 `RetrievalFilters.note_ids` 并接入本地 / 云端过滤，`qa` 提及时传入；无提及不改变默认检索 |
| 笔记搜索 | `services/notes.ts` 暴露 `listNotes()` / `searchNotes(keyword)`；`search_notes` 已按 `task_3.md` 排除回收站笔记，标题命中优先 | 复用为笔记选择器数据源，不新增命令 |
| 迁移与测试 | `db/mod.rs` 当前 `MIGRATIONS` 为 001–008，`current_schema_version() == 8`，测试断言长度 8 与 004–008 名称；迁移脚本采用幂等 DDL；`cloud_backup/snapshot.rs` 不把 chat 表放入 `FINGERPRINT_TABLES` | 追加 009 并更新断言为 9；新增迁移幂等 / 旧库升级 / 会话删除级联测试；不改云快照表清单 |

### 3.2 已有测试资产

- Rust：`cargo test`；已有 `assistant::service` / `assistant::prompt` / `commands::assistant_tests`（Mock 传输、会话 / 动作 / 事件 / 中断恢复）、`db::tests` 迁移断言、`rag::retrieval` 与 `rag::scope` 过滤测试、`cloud_backup` 恢复测试。
- 前端：`npm run test:unit`；已有 `AssistantView.test.ts`、`utils/__tests__/assistant.test.ts`、`services/__tests__/assistant.test.ts`、`stores/__tests__/assistant.test.ts`、`NoteWorkspace` 相关测试、`src/test/fixtures.ts`。
- 手工验收记录格式：参考 `docs/P4-三项重点建设手工验收记录-20261222.md`；本轮单独产出 `docs/助手笔记@提及手工验收记录-YYYYMMDD.md`（日期以执行日为准）。

---

## 四、核心行为规约

### 4.1 提及数据结构与发送校验

1. **输入结构**（随 `ChatRunOptions.mentions` 发送，camelCase）：
   ```json
   {
     "noteId": "note-a",
     "title": "链表笔记",
     "startOffset": 0,
     "endOffset": 5
   }
   ```
   - `title` 为发送时编辑器显示的标题快照；trim 后 1–200 字符，不含换行 / 控制字符；
   - 数组按 `startOffset` 升序，非空时最多 5 项，`noteId` 唯一，偏移不重叠；
   - 示例中 `content = "@链表笔记 整理当前笔记"`，`@` + `链表笔记` 共 5 个 Unicode 字符（`startOffset=0, endOffset=5`）。
2. **后端校验顺序**（在任何写入、run 预留、提供方网络请求之前）：
   - 校验 `content`（沿用 trim 与 4000 字限制）；
   - 校验 `mode` 等既有 `options`；
   - 校验 `mentions` 结构：数量 ≤ 5、`noteId` 非空且唯一、标题规范、偏移合法且 `endOffset - startOffset == "@" + title` 字符数、span 字符切片严格等于 `@` + title、无重叠；
   - 按 `note_id` 查询 `notes` 且排除 `note_trash`：任一不存在或在回收站返回 `CHAT_MENTION_INVALID`；
   - 若 `mode = agent` 且 trim 后正文等于 `整理当前笔记` 且无 mentions，返回 `CHAT_MENTION_REQUIRED`；
   - 校验通过后按 D5 分配角色并进入既有提供方解析 / 会话 / 持久化流程。
   - 任一校验失败：不创建会话、不写 `chat_messages` / `chat_message_mentions`、不占用运行锁、不发起网络请求。
3. **偏移基于最终内容**：前端导出时将正文去除首尾空白并同步调整提及偏移；后端 `validate_content` 返回 trim 后正文，之后所有偏移校验与持久化均相对该正文。必须测试前后空白、emoji / 中文代理对、重复标题、标题内含空格等场景。
4. **错误提示文案**：
   - 结构非法 / 超限 / 重复 / 偏移不符 / 笔记不可用：`CHAT_MENTION_INVALID: 所选笔记已失效或提及格式不正确，请移除后重新选择`（具体原因可通过单测覆盖，不将正文或标题写入错误串）；
   - 快捷整理无目标：`CHAT_MENTION_REQUIRED: 请先输入 @ 选择要整理的笔记`。

### 4.2 输入框内联提及编辑器

1. **编辑器结构**：
   - `AssistantComposer.vue` 保留现有外框、快捷指令、字数统计、停止 / 发送按钮与高度自适应（最大高度沿用 180）；
   - 内部使用 `AssistantMentionEditor.vue`（`contenteditable="true"`，`role="textbox"` / `aria-multiline="true"` / `aria-label="输入消息"`），占位文案：`agent` 模式「描述你想如何整理笔记…输入 @ 选择笔记」，`qa` 模式「输入问题…输入 @ 限定笔记」。
   - 每个提及渲染为单个原子 token：`<span class="mention-token" contenteditable="false" data-note-id data-note-title data-mention-id>@标题</span>`；在 `agent` 模式下第 1 个 token 增加「整理目标」标记，其余为参考；`qa` 模式统一为限定检索样式。token 在视觉上不可拆分，长标题可省略显示但 `data-note-title` 保留完整标题。
2. **输入与键盘**：
   - 普通字符输入、中文 IME 组合输入保持原生体验；组合态期间（`compositionstart` 到 `compositionend`，及 `keyCode === 229`）不拦截 Enter / Arrow / Tab，不触发选择器；
   - Enter：选择器打开时选中当前项；否则非组合态发送（受 `canSend` 限制）；Shift+Enter 插入换行；
   - Backspace / Delete 光标紧邻 token 时一次删除整个 token 及其结构化记录，不留下半个 `@标题`；
   - 光标移动到 token 前后、跨行编辑、末尾输入后 token 与文本顺序保持正确；删除文本导致 token 相邻时不合并为普通文本；
   - 撤销 / 重做：编辑器维护快照历史（内容 + 提及 + 光标），`Ctrl/Cmd+Z` 撤销、`Ctrl/Cmd+Shift+Z`（或 `Ctrl+Y`）重做；至少覆盖普通输入、插入 token、删除 token、粘贴纯文本；撤销后 token 的 `data-*` 与结构化数组恢复一致。
3. **复制 / 粘贴 / 拖放**：
   - 复制 token 时剪贴板输出其纯文本 `@标题`（及普通文本），不输出 HTML 富文本为提及；
   - 粘贴事件阻止默认富文本粘贴，仅插入纯文本（保留换行、剥去样式标签）；粘贴文本中的 `@标题` 只是普通字符，不产生结构化 token；
   - 外部拖入文本按纯文本处理或阻止；不得生成未注册 token。
4. **序列化与同步**：
   - 输入 / token 变更后即时向父组件 emit `update:modelValue`（最终正文含 `@标题`）与 `update:mentions`（`{ noteId, title, startOffset, endOffset }[]`）；
   - 序列化以当前 DOM 顺序为准：遍历文本节点与 token，计算每个 token 在 trim 后正文中的 Unicode 字符偏移；忽略 / 清理不含合法 `data-note-id/title` 的残留节点；同一 `noteId` 只保留第一次出现的 token，多余 token 作为普通文本或忽略（实现需一致并有测试）；
   - `isEmpty` 以 trim 后正文是否为空判断；`charCount` 使用 `countAssistantCharacters(content)`（按 Unicode 字符）与既有 4000 字限制一致；超限时显示计数并禁用发送；
   - 外部 props 更新（快捷指令 / 路由设置草稿 / 发送成功清空）需重建 DOM 与 mentions；避免输入循环触发（内部更新与外部 watch 比较序列化值）；
   - 快捷键 `applyQuickPrompt(prompt)`：保留当前 mentions，将其 token 置前，后接空格与 prompt 文本（无 mentions 时与原行为一致），更新偏移并聚焦末尾；
   - `disabled` 时编辑器不可编辑且不显示选择器；`busy / sending` 时保持既有行为（发送按钮阻止 / 停止按钮可用），不引入新的阻塞逻辑。
5. **无障碍**：
   - 编辑器具备 `aria-label`、`aria-multiline`、`aria-invalid`（超限）；`aria-describedby` 指向字数 / 提示；
   - 选择器 `role="listbox"`，每项 `role="option"` + `aria-selected`，编辑器或容器声明 `aria-expanded` / `aria-controls` / `aria-activedescendant`；
   - token 提供 `aria-label="笔记：{标题}"` 或等效可读信息；选择器打开 / 关闭与无结果通过 `aria-live` 通知；焦点始终留在编辑器。

### 4.3 `@` 笔记选择器

1. **触发与查询**：
   - 在编辑器中输入 `@`（非组合态）时打开；从 `@` 到光标前最后一个连续非空白字符作为查询词（`@` 后无内容为空查询）；
   - 光标离开查询范围（空格 / 换行 / 移动出范围 / Esc / 点击外部）关闭并保留已输入文本；再次输入 `@` 可重新打开；
   - 数据源：空查询使用 `notesApi.listNotes()` 过滤（后端已排除回收站）按 `updated_at` 降序取 12 条；非空查询调用 `notesApi.searchNotes(query)` 取前 12 条；请求需带令牌 / 取消机制，防止旧响应覆盖新查询；
   - 每项展示：笔记标题（单行省略）、所属知识点 / 课程路径（若摘要可得）、更新时间；不展示正文片段，避免无谓暴露；
   - 状态：加载中显示「正在搜索笔记…」；空结果「未找到匹配的笔记」；请求失败显示「加载笔记失败」+ 重试；查询输入防抖约 150ms（实现可调，需测试竞态）。
2. **选择与插入**：
   - 键盘：ArrowDown / ArrowUp 循环或边界移动、Home/End 可选、Enter / Tab 确认、Esc 关闭；鼠标：mousedown 阻止失焦并选中；
   - 确认后将 `@查询词` 范围替换为 token（显示 `@title`），并在 token 后插入一个空格（若其后紧跟非空白文本或处于末尾则补空格；已有空白不重复补），光标移至空格后；
   - 已存在相同 `noteId` 的 token：不重复插入，提示「该笔记已在当前消息中」，关闭选择器并保留原 token；
   - 已达到 5 个提及：选择器仍可查看但选择时提示「最多添加 5 篇笔记」，不插入；
   - token 标题使用所选笔记的当前 `title`；若选择器显示后笔记被重命名，允许按显示快照插入，发送校验仍只要求笔记活跃。
3. **模式提示**：
   - `agent` 模式选择器顶部提示「第一个 @ 笔记为整理目标，其余作为参考」；
   - `qa` 模式顶部提示「将在所选笔记范围内检索回答」；
   - 编辑器下方或快捷指令旁在 `agent` + 无提及且草稿为 `整理当前笔记` 时显示提示「请先输入 @ 选择要整理的笔记」，点击发送被拦截。

### 4.4 笔记页「AI 整理」入口与路由

1. `NoteWorkspace.vue`：
   - 工具栏按钮标题保持「用 AI 整理当前笔记」；点击时若当前无选中笔记 / 保存失败仍保持既有禁用逻辑；
   - `openAiOrganize()` 执行 `await notes.flushSave()` 后调用 `buildAssistantOrganizeRoute(notes.selectedPointId, notes.selectedNote.id)`；
   - `buildAssistantOrganizeRoute(knowledgePointId, noteId?)` 返回 `{ path: '/assistant', query: { mode: 'agent', kp, draft: AI_ORGANIZE_DRAFT, ...(noteId ? { note: noteId } : {}) } }`；未传 `noteId` 时保持旧 query 形状（兼容既有测试 / 调用方）。
2. `utils/assistant.ts`：
   - `parseAssistantRouteQuery` 解析 `note` 参数（trim 后非空），返回 `noteId: string | null`，`hasAny` 包含该字段；非法 / 空白忽略；
   - `AssistantView` 的 query watch 增加 `route.query.note`，避免重复消费（沿用 `consumingQuery` 锁）。
3. `AssistantView.consumeRouteQuery()`：
   - 应用 `mode` / `knowledgePointId`；若有 `noteId`，调用 `notesApi.getNote(noteId)`（或现有等价服务）确认笔记存在且未入回收站，成功后设置草稿为 `@{note.title} ${parsed.draft ?? AI_ORGANIZE_DRAFT}` 并生成对应 mention（偏移基于最终 trim 正文）；聚焦编辑器末尾；
   - 查询失败 / 笔记已回收：不插入提及；在页面显示非阻断错误提示（可复用 `assistant.actionError` 或局部提示）「目标笔记已删除或不可用，请重新选择」；若有 `draft` 仍可填充文本；
   - 消费完成后 `router.replace({ path: '/assistant' })`，刷新页面不应重复自动插入（query 已清除）；若用户在已有草稿时从笔记页跳转，以本次路由草稿替换当前草稿与 mentions，避免旧 token 残留。

### 4.5 整理模式前后端行为

1. **目标与参考提示词**：
   - 有 `target` 时，系统提示词包含明确块（示意）：
     ```
     【明确目标】用户通过 @ 指定了本次整理的唯一目标笔记：
     note_id={target_id}，标题={数据库当前标题}，知识点={...}。
     必须先调用 get_note 读取该 note_id 全文；propose_update_note 只能提交该 note_id；
     不得调用 get_note_by_point 猜测当前笔记，不得改写其他笔记。
     ```
   - 有参考笔记时追加：
     ```
     【参考笔记】用户还 @ 了以下笔记，仅供读取参考，除非用户明确要求，否则不得改写：
     - {note_id}：{当前标题}
     ```
   - 有明确目标时不再输出既有 `build_agent_focus_block` 中按 `updated_at` 猜测的「其笔记：...，请先调用 get_note_by_point」提示；仍可保留知识点名称用于上下文；
   - 无 `target` 提及且非强制拦截场景：沿用既有焦点上下文行为（向后兼容）；
   - 使用 `append_prompt_block` 控制 2200 字预算，目标块必须优先于参考列表且完整保留目标 `note_id`；参考列表过长时截断末尾并在块内注明省略数量（不输出正文）。
2. **动作目标保护**：
   - `ToolContext` 增加可选 `target_note_id: Option<&str>`（或等价保护上下文），在原生工具调用与 JSON 工具调用两条路径都传入；
   - `run_propose_update_note` 在构造动作前校验：若存在 `target_note_id` 且参数 `note_id != target_note_id`，返回工具错误（中文提示「当前整理目标为 @{target标题}，只能改写目标笔记」），不写入 `chat_actions`；`get_note` / `search_notes` 读取参考或其余笔记不受限制；`propose_attach_tag` 不在本期强制限制（仅 `propose_update_note` 防止改写错笔记）；
   - `propose_update_note` 既定标题「改写笔记：{note_title}」保持，出现动作卡片时用户能看到实际目标标题。
3. **快捷指令与无提及**：
   - 编辑器已有提及 + 点击快捷指令时保留提及（见 §4.2.5）；
   - `agent` 模式无提及且正文 trim 为 `整理当前笔记`：前端禁用发送并提示，后端同样返回 `CHAT_MENTION_REQUIRED`；其他 agent 文本无提及不新增拦截，走既有逻辑。
4. **显式目标与知识点上下文**：从笔记页进入仍传 `kp` 作为知识点上下文；目标笔记可能与 `kp` 一致，但后端不得用 `kp` 反推目标。若用户手工选择且未带 `kp`，只传 `mentions` 也可正常整理目标笔记（知识点显示可为空）。

### 4.6 问答模式范围检索

1. `ChatRunOptions.mode == "qa"` 且提及非空时，取所有提及的 `note_id` 去重列表构造 `RetrievalFilters { note_ids, ..Default::default() }` 传给 `build_qa_context_with_top_k()`；不传 `knowledgePointId` 作为检索过滤（该字段仅 agent 焦点使用，保持既有语义）。
2. `RetrievalFilters` 新增 `#[serde(default)] pub note_ids: Vec<String>`；本地检索与云端检索的候选过滤均必须应用 `c.note_id IN (...)`（或内存侧等价集合判断）；若检索实现先召回再过滤，需保证过滤在返回命中与 `top_k` 裁剪前生效，不能仅过滤最终展示来源。
3. 命中为空时沿用 `retrieval_status = "empty"` 且 `sources = []`；不回退到全库检索。若索引未就绪则仍走既有 `unavailable` 降级。
4. 问答系统提示词可追加简短范围说明（如用户通过 @ 限定参考笔记，检索结果仅来自这些笔记），不得把未提及笔记内容注入提示词；`sources` 仍只包含实际命中笔记。
5. 无提及的问答、`useRetrieval = false`、既有隐私 / 范围过滤（`local_only_*` 等）行为保持不变；新增测试覆盖 mention 过滤与隐私 / 范围过滤叠加。

### 4.7 历史展示、顶栏与会话体验

1. **读回结构**：`get_chat_conversation` 的每条 `ChatMessage` 增加 `mentions` 数组（按 `start_offset, id` 升序）：
   ```
   {
     "id": "...",
     "message_id": "...",
     "note_id": "...",
     "note_title": "链表笔记",
     "role": "target",
     "start_offset": 0,
     "end_offset": 5,
     "note_status": "available"
   }
   ```
   `note_status`：`notes` 无且无回收站记录 → `missing`；存在且有 `note_trash` → `trashed`；存在且未入回收站 → `available`。旧消息无记录返回 `[]`。
2. **用户消息气泡**：
   - 用 `utils/assistantMentions.ts` 纯函数按偏移切分 `content`；正常情况输出文本段与 chip 段，chip 显示 `@标题`，`role = target` 带「目标」小标记，`reference` 区分「参考」或「限定」提示；
   - `note_status != "available"` 的 chip 增加失效样式与 `（已失效）` 文本，不能误导为可用；消息正文与 chip 文本保持一致，不重复显示 `@标题` 两遍；
   - 若历史数据偏移异常 / 越界 / 重叠，兜底显示纯文本 `content`，不崩溃；
   - 提及 chip 首期仅展示，不触发笔记跳转（避免新增路由与失效跳转逻辑）。
3. **会话标题**：按 D16；新建会话首次发送时标题 `整理：{目标快照标题}`（30 字内），列表刷新后可见；已有会话不改名，用户仍可手动重命名。
4. **顶栏上下文**：`AssistantTopBar` 增加可选目标上下文 props；`AssistantView` 计算：
   - 当前草稿存在 `target` 角色提及（即 `agent` 模式按 offset 第一项）时显示「整理目标：@标题」；
   - 草稿为空且当前会话最近一条用户消息存在 `target` 提及（`note_status` 可显示失效状态）时显示「最近整理目标：@标题」；
   - 新会话 / 清空草稿且无当前会话目标时不显示；
   - 既有知识点 chip 保留；两者同时存在时可并列展示，不互相覆盖；窄屏可截断标题并提供 `title` 提示。
5. **重试**：`retryMessage` 从原用户消息读取 `mentions`，转换为输入 `{ noteId, title, startOffset, endOffset }` 后调用 `sendMessage`；后端重新校验并落库；若原笔记已删除 / 回收，界面显示 `CHAT_MENTION_INVALID` 中文提示，不新增用户 / 助手消息。
6. **删除笔记后的行为**：历史消息读回仍展示快照标题与失效状态；再次发送引用该笔记的新消息被后端拒绝；已有 `chat_actions` 针对已删除笔记的行为沿用既有错误处理，不因本期改变。
7. **草稿与模式切换**：切换 `qa` / `agent` 模式保留已有 token，仅角色显示与提示文案随模式变化；发送成功清空草稿与 mentions；`openNewConversation` 清空草稿与 mentions 与新会话状态；切换历史会话保留当前未发送草稿（沿用现状），顶栏在草稿非空且无目标时不误显示历史目标。

---

## 五、数据模型与迁移

### 5.1 `009_assistant_mentions.sql`

```sql
CREATE TABLE IF NOT EXISTS chat_message_mentions (
    id TEXT PRIMARY KEY,
    message_id TEXT NOT NULL REFERENCES chat_messages(id) ON DELETE CASCADE,
    conversation_id TEXT NOT NULL REFERENCES chat_conversations(id) ON DELETE CASCADE,
    note_id TEXT NOT NULL,
    note_title TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('target', 'reference')),
    start_offset INTEGER NOT NULL CHECK (start_offset >= 0),
    end_offset INTEGER NOT NULL CHECK (end_offset > start_offset),
    created_at TEXT NOT NULL,
    UNIQUE (message_id, note_id),
    UNIQUE (message_id, start_offset)
);
CREATE INDEX IF NOT EXISTS idx_chat_message_mentions_message
ON chat_message_mentions(message_id, start_offset ASC, id ASC);
CREATE INDEX IF NOT EXISTS idx_chat_message_mentions_conversation
ON chat_message_mentions(conversation_id, start_offset ASC);
```

说明：
- `note_id` 故意不建到 `notes` 的外键，保留历史消息可读性；`note_status` 在读取时按 `notes` + `note_trash` 实时计算；
- `conversation_id` 作为冗余查询列随会话级联，`message_id` 随消息级联，删除会话时两层外键均可清理；需有删除会话 / 删除消息后提及行清理测试；
- `UNIQUE(message_id, note_id)` 保证同消息不重复提及同一笔记；`UNIQUE(message_id, start_offset)` 防止偏移重叠起点；
- 迁移不写默认设置、不回填旧消息；重复执行不报错；
- 现有测试 `db::tests::current_schema_version_tracks_migrations` 更新为 9 并断言 `MIGRATIONS[8].0 == "009_assistant_mentions"`；若其他测试硬编码 v8 / 表数量 / 快照版本，同步按“迁移后自动建表”口径更新，禁止降低既有旧快照兼容断言。

### 5.2 备份与恢复兼容

1. 本地备份：整库 `VACUUM INTO` 天然包含新表；`backup` 必需表清单保持不变，旧备份恢复后 `initialize_database_at` 重放 009 建表；新增“旧备份恢复可创建空提及表、新备份保留会话提及”的回归测试（若现有 P4 夹具已有 v8 备份测试，可复用并扩展）。
2. 云端快照：
   - 不把 `chat_message_mentions` 加入 `CORE_REQUIRED_TABLES` / `SOURCE_REQUIRED_TABLES`；旧快照缺少该表应恢复成功后由迁移创建；
   - `FINGERPRINT_TABLES` 维持现状（现有 `chat_conversations` / `chat_messages` / `chat_actions` 均未纳入，避免只对提及建指纹造成不一致）；不修改 `RAG_DERIVED_TABLES` / `CLOUD_LOCAL_TABLES` 与 `prune_snapshot`；
   - 新快照整库复制保留提及数据，恢复后 `get_chat_conversation` 可读回；
   - 恢复 `schema_version <= 9` 的旧快照沿用 `restore.rs` 现有升级逻辑，恢复后自动跑 009 迁移。

---

## 六、后端接口契约

### 6.1 命令与数据结构

| 命令 / 模型 | 变更 | 行为 / 约束 |
| --- | --- | --- |
| `start_chat_run`（既有） | 签名不变；`ChatRunOptions` 新增可选 `mentions: ChatMentionInput[]` | 见 §4.1；校验失败不创建会话 / 消息 / run；`mentions` 省略等价空数组；`ChatRunOptions` 继续 `deny_unknown_fields` |
| `ChatMentionInput` | 新增（命令入参结构，camelCase） | `{ noteId: string, title: string, startOffset: number, endOffset: number }`；配套 `#[serde(rename_all = "camelCase", deny_unknown_fields)]` |
| `ChatMessage` | 新增输出字段 `mentions: Vec<ChatMessageMention>` | 字段 snake_case；旧消息返回 `[]`；现有精确序列化字段测试同步更新 |
| `ChatMessageMention` | 新增输出结构 | `{ id, message_id, note_id, note_title, role, start_offset, end_offset, note_status }`；`note_status ∈ available/trashed/missing` 为读取时计算，不入库 |
| `get_chat_conversation`（既有） | 消息附带 mentions | 批量查询并按 `message_id` 分组，避免 N+1；消息顺序 / 动作 / 来源行为不变 |
| `list_chat_conversations`（既有） | 默认标题由新会话规则决定；摘要字段不变 | 列表预览仍使用消息正文（含 `@标题`）；不额外加载 mentions |
| `search_notes` / `list_notes`（既有复用） | 无变更 | 笔记选择器复用；已排除回收站（`task_3.md`）；不新增命令 |

### 6.2 现有函数调整点

1. `models/assistant.rs`：新增 `ChatMentionInput` / `ChatMessageMention`；`ChatRunOptions` 增加 `mentions`；`ChatMessage` 增加 `mentions`；更新模型序列化单元测试（包含 exact keys 断言与旧版反序列化兼容测试）。
2. `assistant/service.rs`：
   - `validate_options()` 仍做既有校验，新增提及结构校验 helper（可放 `assistant/mentions.rs` 或 `service.rs`，推荐独立模块便于测试）；
   - `start_chat_run()` 在 `validate_options` 后、provider resolve / 会话检查前完成数据库活跃校验与角色解析，得到 `Vec<ResolvedMention>`；失败直接返回 `String` 错误；
   - `persist_run_start()` 参数增加已解析提及，设置标题按 D16，在写用户消息同一事务写 `chat_message_mentions` 行；
   - `WorkerContext` 增加 `mentions: Vec<ResolvedMention>`；
   - `default_conversation_title` 保留，新增 `conversation_title_with_mentions(content, mode, mentions)`。
3. `assistant/prompt.rs`：
   - 保留既有 `build_agent_system_prompt(conn, focus_point_id)` / `build_agent_system_prompt_for_input(...)` 签名行为（方便现有调用与测试），新增带明确目标 / 参考集合的构建函数（如 `build_agent_system_prompt_with_mentions` / `build_agent_json_system_prompt_with_mentions`）；
   - `build_agent_prompt` 支持显式 mention 块；有 target 时跳过旧焦点块中的猜测笔记部分；
   - 新增参考 / 目标块构造与预算截断 helper；
   - QA 模式可选追加范围说明，沿用 `build_qa_messages` 的历史窗口与注入逻辑。
4. `assistant/tools.rs`：`ToolContext` 增加 `target_note_id: Option<&'a str>`；`run_propose_update_note` 增加目标校验；`service.rs` 的工具调用路径传入解析后的 target；测试覆盖 native / JSON 两条循环路径或共用 `execute_tool_call` 测试。
5. `rag`：`models/rag.rs` 的 `RetrievalFilters` 增加 `note_ids: Vec<String>`（`#[serde(default)]`）；`rag/retrieval.rs` / `rag/scope.rs` 在本地与云端检索过滤应用；`assistant/prompt.rs::build_qa_context_with_top_k` 可由 `service.rs` 传入包含 `note_ids` 的 filters（保持现有函数签名不变或新增带 filters 变体，不影响既有调用）；`retrieval_status` 维持现有枚举。
6. `commands/assistant.rs`：`load_messages()` 增加批量 mentions 查询与 `note_status` 计算；`get_chat_conversation_in_conn` / `load_conversation` 不变；`list_chat_conversations_in_conn` 不改统计列。

### 6.3 错误码

| 错误码 | 触发 | 前端处理 |
| --- | --- | --- |
| `CHAT_MENTION_INVALID` | 提及数量 / 结构 / 偏移 / 标题非法，note_id 重复，笔记不存在或已入回收站 | 保留草稿与 mentions，显示中文错误；用户移除失效 token 后重试；重试失败同样提示 |
| `CHAT_MENTION_REQUIRED` | `agent` 模式正文为 `整理当前笔记` 且无提及 | 前端发送前已禁用并提示；如绕过则展示后端提示并保留草稿 |

沿用既有 `CHAT_RUN_ACTIVE`、`CHAT_UNAVAILABLE`、提供方闸门等错误；不修改其语义。

---

## 七、前端界面要求

### 7.1 文件与职责

| 文件 | 内容 |
| --- | --- |
| `src/types/assistant.ts` | 新增 `ChatMentionInput`、`ChatMessageMention`、`ChatMentionDraft`、`MentionRole`、`MentionNoteStatus`；`ChatMessage.mentions?: ChatMessageMention[]`（或必填并同步更新夹具，推荐输出必填、读取兜底 `?? []`）；`ChatRunOptions.mentions?: ChatMentionInput[]` |
| `src/utils/assistantMentions.ts`（新建） | 纯函数：`normalizeMentionTitle`、`computeMentionOffsets` / 序列化片段到 `{ content, mentions }`、`splitContentByMentions`（按 Unicode 字符偏移切分且异常回退）、`roleForMentions`（或展示辅助）、`toMentionInputs`、`fromMessageMentionsForRetry`、`validateMentionsForSend`、`insertMentionIntoContent`（纯文本模型辅助 / 测试）；全部配单测 |
| `src/utils/assistant.ts` | `ParsedAssistantRouteQuery` 增加 `noteId`，解析 `note`；`AssistantOrganizeRoute` query 增加可选 `note`；`buildAssistantOrganizeRoute(kp, noteId?)`；快捷指令常量保持；新增提示文案常量（如 `AGENT_ORGANIZE_TARGET_HINT`） |
| `src/components/assistant/AssistantMentionEditor.vue`（新建） | 内联 `contenteditable` 编辑器：token DOM、输入同步、IME、键盘、整块删除、复制粘贴、撤销重做、字数 / 高度、无障碍；暴露 `focus()`、`focusAtEnd()`、`setDraft(content, mentions)`、`insertMention(note)`、`clear()`、`getSerialized()`；emit `update:modelValue` / `update:mentions` / `open-picker` / `send`（或由 Composer 统一处理键盘） |
| `src/components/assistant/AssistantNoteMentionPicker.vue`（新建） | 选择器列表 UI：items、activeIndex、loading/error/empty 状态、role=listbox / option、滚动保持 active 可见；不直接调服务，由 Composer 提供数据 |
| `src/components/assistant/AssistantComposer.vue` | 引入提及编辑器与选择器；props 增加 `mentions`，emit `update:mentions`；处理 `@` 触发与查询防抖、`listNotes` / `searchNotes` 调用、选择 / 插入 / 重复提示 / 上限提示；保留快捷指令、计数、发送 / 停止、`setDraft` / `focus` |
| `src/components/assistant/AssistantTopBar.vue` | 新增可选目标 props（标题 / 角色 / 失效状态），在既有知识点 chip 旁展示「整理目标」或「最近整理目标」；不改变原有模式切换 / 提供方选择逻辑 |
| `src/components/assistant/AssistantMessageItem.vue` / `AssistantMessageList.vue` | 用户消息气泡按 mentions 分段渲染 chip；任务需要可传入目标提及；保留 assistant Markdown / 来源 / 动作 / 错误 / 重试逻辑；如有需要添加 `scope` 提示（见 7.4） |
| `src/views/AssistantView.vue` | 持有 `draft` 与 `draftMentions`；绑定 Composer；`consumeRouteQuery` 处理 `note` 并查询笔记；`handleSend` 传 mentions；发送成功清空两者；`openNewConversation` 清空两者；计算顶栏目标上下文；`handleRetry` 沿用 store；更新 `AssistantView.test.ts` stub |
| `src/components/notes/NoteWorkspace.vue` | `openAiOrganize()` 传入当前笔记 ID；保持 `flushSave()`、禁用态与跳转逻辑 |
| `src/services/assistant.ts` | `mapRunOptions` 映射 `mentions`（无则 `undefined` / 不发送空数组，保持旧请求形状）；直接透传 camelCase 字段；新增错误码无需额外映射（统一 parseAssistantError） |
| `src/stores/assistant.ts` | `sendMessage(rawContent, mentions?: ChatMentionInput[])`；构造 `options.mentions`；重试带原提及；发送失败保留状态；`currentConversationTargetMention` 可选 computed（或由 view 计算） |

### 7.2 交互细节

- Composer 顶部快捷指令保留 `整理当前笔记` / `建议知识点关联` / `补充标签`；点击时按 §4.2.5 保留已有 tokens；当 `agent` 模式无 token 且文本为 `整理当前笔记` 时发送按钮禁用，title 提示「请先输入 @ 选择要整理的笔记」，底部或输入框附近显示提示文案。
- 选择器打开时输入框仍有光标；选择器绝对定位在 Composer 上方或下方（避免超出窗口，参考现有弹层 / 菜单样式），不改页面布局高度导致跳动；移动端 / 窄屏同样可用。
- 用户消息 chip 样式沿用主题变量（`--color-accent-soft` / `--color-border` 等）；目标、参考、失效用不同色调 / 图标 + tooltip，不只依赖颜色；暗色主题可读。
- 计数与提示：底部显示 `charCount / 4000`、`Enter 发送 · Shift+Enter 换行`，并增加 `@ 选择笔记` 提示；超限样式沿用 `.is-over`；`agent` 模式在 token 数量 ≥ 1 时可显示「目标：@标题」的小提示（与顶栏一致）。
- 键盘焦点：选择器关闭后焦点回到编辑器原位置；点击 token 不丢焦点；`disabled` 时不响应 `@`；`busy` 时仍可编辑草稿但发送禁用（沿用现有 `canSend`）。
- 失败反馈：`@` 搜索失败仅在选择器内展示重试，不清空输入；发送失败保留打字内容与 token，顶部 `actionError` 展示中文原因；`CHAT_MENTION_INVALID` 可提示用户移除失效笔记后再发送。

---

## 八、工作分解（WBS）

> 人日为估算；每项完成须附对应单测 / 夹具。状态均未开始。

### P0 方案确认与夹具（0.5 人日）

- [x] **M0 默认约定与测试夹具确认（0.5）**：核对现有迁移号 / `ChatRunOptions` / `ChatMessage` 精确字段测试 / `RetrievalFilters` 使用点 / `AssistantComposer` 现有行为；锁定 D1–D20 与错误码文案；准备隔离夹具：同知识点两篇笔记（目标 A 较旧、B 较新，用于证明不会猜 B）、已入回收站笔记、已删除笔记、标题含中文 / emoji / 空格 / 超长标题、历史会话无 mentions、Mock 传输与假密钥；确认不连接个人数据库、不写真实密钥。验收：夹具在 Rust 与前端测试可独立创建；约定无歧义落盘（可记录到 `docs/` 或本任务书备注）。

  **M0 结果：**（2026-12-24）已完成默认约定确认与隔离夹具准备，详细记录见 `docs/M0-助手笔记@提及约定与夹具确认记录.md`（本地 `docs/`）。核对确认当前 `MIGRATIONS` 为 001–008（schema v8），`MIGRATIONS[7].0 == "008_ai_cards"`，M1 追加 `009_assistant_mentions` 后需同步改 `current_schema_version_tracks_migrations` 为 9；`ChatMessage` 精确字段测试 `models/assistant.rs:331` 当前断言 15 键，M1 加 `mentions` 后需同步 `sample_message()` 与键清单；`ChatRunOptions` 为 camelCase `deny_unknown_fields`，当前仅 `mode / providerId / useRetrieval / topK / context`，`ChatRunContext` 仅 `knowledgePointId`；`RetrievalFilters` 仅 `course_ids / knowledge_point_ids / tag_ids / min_similarity`，且现有 `apply_route_filters` 位于本地 / 云端分支召回与 `top_k` 之后，M4 的 `note_ids` 必须下推到 `score_profile_chunks_filtered` 候选过滤闭包（本地 `None`、云端 `scope_filter`）并在裁剪前生效；`AssistantComposer.vue` 为纯 textarea（4000 字、Enter / Shift+Enter、IME、快捷指令整体替换），M6 保留外框并替换为 `AssistantMentionEditor`；`propose_update_note` 无 executor，实际提案链路为 `execute_prepared_agent_tool_call`（native / JSON 共用）→ `actions::create_pending_action` → `actions::normalize_proposal`（`update_note` 分支），M3 目标保护落在提案创建链路；`getNote(kp, noteId)` 需知识点 + 笔记同时匹配且排除回收站，M8 需带 `kp` 或兜底查询，失败提示「目标笔记已删除或不可用，请重新选择」不插入假目标。D1–D20 与错误码文案（`CHAT_MENTION_INVALID: 所选笔记已失效或提及格式不正确，请移除后重新选择`；`CHAT_MENTION_REQUIRED: 请先输入 @ 选择要整理的笔记`）全部冻结，并锁定提及输入 camelCase 字段、trim 后正文 0-based 左闭右开 Unicode 标量偏移、输入需按 `startOffset` 严格升序且不重叠（不静默重排）、标题 1–200 字符且无换行 / 控制字符、每消息最多 5 个且 `noteId` 唯一、`note_status` 按 `notes` + `note_trash` 计算、默认标题 `整理：{目标}` / `问答：{首个提及}` 截断 30 字、顶栏仅在草稿整体为空时回退最近历史目标、新表不加入 `CORE/SOURCE_REQUIRED_TABLES` 且保持 `FINGERPRINT_TABLES` 现状。夹具：Rust `src-tauri/src/test_support/mod.rs` 在既有同知识点 A（旧，`2026-12-10`）/ B（新，`2026-12-18`，证明不猜 B）、回收站笔记与 Mock 传输 / 占位假密钥基础上，新增 `FIXTURE_NOTE_DELETED`、`fixture_long_title(chars)`、`seed_assistant_mention_fixtures(conn)`（`fx-note-mention-emoji`「🚀 链表 笔记」7 标量 / 8 UTF-16、`fx-note-mention-long` 200 字标题、均早于 B、幂等写入且不改变既有计数；`fx-conv-legacy` 两条无提及历史消息）及测试 `assistant_mention_fixtures_cover_boundary_titles_deleted_note_and_legacy_conversation`；前端 `src/test/fixtures.ts` 新增同 ID 的 `FIXTURE_MENTION_NOTE_TITLES` / `FIXTURE_MENTION_TITLE_MAX_CHARS` / `FIXTURE_MENTION_MAX_COUNT` / `FIXTURE_MENTION_ERRORS` / `FIXTURE_LEGACY_CHAT`、`fixtureLongMentionTitle`、`buildFixtureMentionBoundaryNotes`、`buildFixtureLegacyConversationDetail`，测试 `src/test/__tests__/fixtures.test.ts` 新增「提及夹具覆盖边界标题、已删除笔记与无 mentions 的历史会话」（M5 为 `ChatMessage` 增加必填 `mentions` 后 legacy 夹具需补 `mentions: []`）。说明：为保持 `buildStandardFixture()` 既有 4 篇笔记 / 3 篇摘要计数不变，边界标题笔记与历史会话采用独立构建函数 / opt-in seed，而非塞入标准夹具。验证结果：`cargo test test_support` 5 passed；完整 `cargo test` 662 passed / 0 failed / 3 ignored（2 项 lib ignored + 1 项本地嵌入模型冒烟）；`npm run test:unit -- src/test/__tests__/fixtures.test.ts` 5 passed；完整 `npm run test:unit` 48 文件 / 455 passed；`npm run build` 通过。未修改业务代码与迁移、未新增依赖、未连接个人数据库或系统凭据、未写入任何真实 API Key。

### P1 数据与发送后端（1.0 人日）

- [x] **M1 迁移 009、模型与提及校验（0.5）**：新增 `009_assistant_mentions.sql` 并在 `db/mod.rs` 注册；新增 `ChatMentionInput` / `ChatMessageMention` 与 `ChatRunOptions.mentions` / `ChatMessage.mentions`；实现提及结构校验、Unicode 偏移切片校验、标题规范化、笔记活跃校验、角色分配、快捷指令无目标拦截；更新迁移计数与精确字段测试。验收：迁移可重复执行；旧库从 v8 升级到 v9 成功；所有非法提及 / 已回收 / 缺失笔记在写库前失败且无会话 / 消息 / 网络调用。

  **M1 结果：**（2026-12-24）新增 `src-tauri/migrations/009_assistant_mentions.sql`（`chat_message_mentions` 表、两个索引与 `UNIQUE(message_id, note_id)` / `UNIQUE(message_id, start_offset)`，不建到 `notes` 外键），`src-tauri/src/db/mod.rs` 的 `MIGRATIONS` 扩展为 9 项、`current_schema_version() == 9`；新增测试 `migration_009_creates_mentions_table_idempotently_and_upgrades_v8` 覆盖重放 001–008 的 v8 库升级、重复执行幂等与无种子行。`src-tauri/src/models/assistant.rs` 新增 `ChatMentionInput`（camelCase、`deny_unknown_fields`，仅接受 `noteId/title/startOffset/endOffset`，拒绝前端传 `role`）与 `ChatMessageMention`（snake_case，`id/message_id/note_id/note_title/role/start_offset/end_offset/note_status`）；`ChatRunOptions` 增加 `#[serde(default)] mentions`，`ChatMessage` 增加 `mentions`（旧选项 / 旧消息为空数组）；同步更新 `sample_message`、消息精确字段断言（新增 `mentions` 及单条提及 8 字段断言）与选项 camelCase 断言。新增 `src-tauri/src/assistant/mentions.rs`：`validate_and_resolve_mentions` 在 `validate_content`（4000 字上限改为按 trim 后正文计数）与 `validate_options` 之后、提供方解析 / 会话检查 / 运行锁预留之前执行，校验最多 5 项、`noteId` 非空唯一、标题 trim 后 1–200 字符且无换行 / 控制字符、偏移 0-based 左闭右开按 Unicode 标量计数且严格升序不重叠、span 严格等于 `@规范化标题`、按 `notes` 且排除 `note_trash` 校验活跃；`agent` 首项为 `target` 其余 `reference`，`qa` 全部 `reference`；`agent` 正文 trim 后恰为 `整理当前笔记` 且无提及时返回 `CHAT_MENTION_REQUIRED: 请先输入 @ 选择要整理的笔记`，其余非法返回统一 `CHAT_MENTION_INVALID: 所选笔记已失效或提及格式不正确，请移除后重新选择`（错误串不含正文 / 标题）。测试：`assistant::mentions::tests` 3 项（角色 / Unicode 偏移 / trim 标题；结构、标题、偏移、顺序、重叠、span、缺失与回收站拒绝；快捷整理仅精确短语拦截）；`commands::assistant_tests::invalid_mentions_and_shortcut_fail_before_any_writes_or_provider_requests` 验证非法 / 回收站 / 重复提及与无目标快捷整理均为零会话、零消息、零提及行、零提供方请求、零事件。同步更新 `backup` / `cloud_backup` / `note_p1_tests` / `review::sync_tests` 中硬编码 schema 8 断言为 9，并在旧备份 / 云快照恢复断言中补充 `chat_message_mentions` 自动建表。未新增依赖。
- [x] **M2 提及落库、读回与默认标题（0.5）**：`persist_run_start` 同事务写入提及；`get_chat_conversation` 批量读回并计算 `note_status`；新会话默认标题按 D16；删除会话级联删除提及；`retry` 无需后端改动但需测试多次发送同 note_id 不同消息可分别持久化（唯一约束按 message_id）。验收：Mock `start_chat_run` 写入 / 读回 rounds trip；旧消息返回 `[]`；删除会话无残留提及；标题规则单测通过。

  **M2 结果：**（2026-12-24）`src-tauri/src/assistant/service.rs` 的 `start_chat_run` 解析提及后传入 `persist_run_start`，在同一事务写入用户消息后写入 `chat_message_mentions`（UUID 主键、会话 / 消息 ID、快照标题、角色、偏移、时间），失败整体回滚；新增 `conversation_title_with_mentions`（`agent` 有 `target` → `整理：{目标快照标题}`，`qa` 有提及 → `问答：{首个提及快照标题}`，总长 30 字符截断，无提及沿用 `default_conversation_title`，已有会话不改名）。`src-tauri/src/commands/assistant.rs` 的 `load_messages` 通过 `load_mentions_by_message` 按会话一次性批量查询提及（按 `message_id, start_offset, id` 排序分组，避免 N+1），`LEFT JOIN notes/note_trash` 实时计算 `note_status`（`available` / `trashed` / `missing`），旧消息无记录为空数组且不改 `ChatConversationSummary`。测试：`commands::assistant_tests::mentions_persist_with_roles_offsets_titles_and_note_status_roundtrip` 覆盖带首尾空白正文的落库（按 trim 后正文与偏移）、`agent` 目标 / 参考角色与快照标题、Mock 运行后 `get_chat_conversation_in_conn` 读回、同一 `note_id` 跨多条消息分别持久化且已有会话不改名、笔记移入回收站后 `trashed` / 物理删除后 `missing` 且快照仍可读、删除会话后提及级联清空；`legacy_messages_without_mentions_return_empty_and_message_delete_cascades` 覆盖旧消息空提及与删除消息级联；`conversation_title_uses_target_or_first_mention_and_respects_truncation` 覆盖 `整理：` / `问答：` 标题、200 字快照标题截断到 30 字符、默认标题与已有会话不改名。验证结果：完整 `cargo test` 670 passed / 0 failed / 3 ignored（2 项 lib ignored + 1 项本地嵌入模型冒烟）。未修改前端、未新增迁移以外依赖、未连接个人数据库或系统凭据、未写入真实 API Key。

### P2 助手上下文与检索（1.0 人日）

- [x] **M3 整理模式目标 / 参考提示与动作保护（0.5）**：`assistant/prompt.rs` 支持显式目标 / 参考块与预算优先级；`service.rs` 传 mention 上下文；`ToolContext` 增加目标保护并在 native / JSON 工具调用路径生效；测试同知识点 A（目标）/ B（较新）场景下提示词含 A 的 note_id 且不出现猜测 B，`propose_update_note` 指向 B 被拒绝且无 `chat_actions` 行。验收：提示词长度 ≤ 2200 且目标 ID 完整；既有 prompt / agent 测试保持通过。
- [x] **M4 问答模式检索范围限定（0.5）**：`RetrievalFilters.note_ids` 与本地 / 云端过滤应用；`service.rs` QA 分支按提及构造过滤；测试命中仅来自所选笔记、范围外为空时不回退、与隐私 / 课程 / 知识点范围过滤叠加、无提及行为不变。验收：RAG 检索测试全绿；不改变 `retrieval_status` 既有含义。

  **M3 结果：**（2026-12-24）`src-tauri/src/assistant/prompt.rs` 新增 `QA_MENTION_SCOPE_NOTE` 及支持提及的 `build_agent_system_prompt_with_mentions` / `build_agent_system_prompt_for_input_with_mentions` / `build_agent_json_system_prompt_for_input_with_mentions`（原入口委托到无提及路径保持兼容）。`build_agent_prompt` 在存在 `target` 时写入 `【明确目标】` 块（未截断 `note_id={target_id}`、数据库当前标题、`course / point（knowledge_point_id=...）`，并要求先 `get_note`、`propose_update_note` 只能提交该 `note_id`、不得用 `get_note_by_point` 猜测或改写其他笔记），不再追加旧 `【焦点上下文】` 猜测最新笔记块；`reference` 仅列 `note_id` 与当前标题（不含正文），预算优先级为目标块 → 参考块 → 预设指引，预留预设指引长度后按提及顺序截断参考项并输出省略数量行，目标 ID 始终完整，总长 ≤ 2200。`src-tauri/src/assistant/tools.rs` 的 `ToolContext` 新增 `target_note_id` 与 `ensure_proposal_target_allowed`，仅对 `propose_update_note` 校验提交的 `note_id`（trim 后与目标比较），不匹配时返回 `VALIDATION_FAILED` 及 `当前整理目标为 @{目标当前标题}，只能改写目标笔记`。`src-tauri/src/assistant/service.rs` 的 `WorkerContext` 携带解析后的 mentions，native / JSON 两种 agent 提示词均传入 mentions；native / JSON 共用的 `execute_prepared_agent_tool_call` 在 `validate_call` 之后、`actions::create_pending_action` 之前执行目标保护，拒绝时返回 `{"status":"rejected_by_validation",...}` 并发送 `提案未创建：VALIDATION_FAILED` 失败步骤（摘要不含标题 / 正文），不产生 `chat_actions` 行。测试：`prompt.rs` 新增 `agent_prompt_uses_explicit_target_and_references_without_guessing_newer_note`（同知识点 A=n1 旧、B=n2 新，提示词含 n1 ID / 当前标题 / 参考 n3 且不含猜测 B 与正文，≤ 2200，并覆盖 JSON 构造）与 `agent_prompt_preserves_target_id_and_truncates_references_within_budget`（超长目标 ID 完整保留、参考项省略计数、预算 ≤ 2200）；`service.rs` 新增 `agent_target_guard_rejects_newer_note_proposal_in_native_loop`、`agent_target_guard_rejects_newer_note_proposal_in_json_loop`（同知识点 A / B，提示词含 A 不含 B，指向 B 被拒绝、工具结果含保护文案、步骤失败且无标题泄漏、`chat_actions` 为 0、B 未改动）与 `agent_target_guard_allows_proposal_to_target_note`（指向 A 正常创建 1 条 pending `update_note` 动作）。验证结果：完整 `cargo test` 680 passed / 0 failed / 3 ignored（2 项 lib ignored + 1 项本地嵌入模型冒烟）；既有 prompt / agent native / JSON 测试保持通过。未新增依赖、未连接个人数据库或系统凭据、未写入真实 API Key。

  **M4 结果：**（2026-12-24）`src-tauri/src/models/rag.rs` 的 `RetrievalFilters` 新增 `#[serde(default)] note_ids: Vec<String>`（旧请求不带字段时为空；同步更新 `commands/rag.rs` 测试字面量）。`src-tauri/src/rag/retrieval.rs` 新增 `normalized_note_filter` 与 `note_filter_allows_chunk`（要求 `source_kind == "note"` 且 `note_id` 在去空白集合中；空列表视为不过滤，仅空白项集合为空则全部排除），并把该过滤下推到本地与云端分支的 `score_profile_chunks_filtered` 候选闭包，在评分 / `top_k` 前生效；云端的闭包同时叠加既有 `CloudQueryScopeFilter`（云端范围与 privacy 仅本地课程 / 标签），`apply_route_filters` 也补充 `source_kind == "note"` 的 `note_ids` 后置过滤保持一致；过滤后无候选的分支状态为 `empty` 且不跨范围回退。`src-tauri/src/assistant/service.rs` 的 QA 分支按提及顺序去重构造 `RetrievalFilters { note_ids }`（不把 `knowledgePointId` 当作过滤条件），仅在有提及时传入且 `use_retrieval=false` / 无提及 / 不可用索引沿用原行为；检索 `ok` 且存在提及时在系统提示追加 `QA_MENTION_SCOPE_NOTE`，不改 `retrieval_status` 原有 `ok / empty / skipped / error` 含义。测试：`rag/retrieval.rs` 新增 `note_id_filter_is_applied_before_top_k_in_both_branches`（本地与云端各有更高分 B 笔记块与知识点块，`note_ids=["n1"]` + `top_k=1` 仍只命中 A，证明候选过滤早于截断且排除非 note 块）、`empty_note_filter_scope_returns_empty_without_falling_back`（范围外 `n-missing` 时两分支均 `empty`、无回退命中、云端请求仍按路由执行）、`note_filter_combines_with_course_point_tag_and_cloud_privacy`（与课程 / 知识点 / 标签取交集；`n2` 叠加 `local_only_course_ids=["c2"]` 时云端分支为空仅本地命中 `lb`；笔记与课程冲突时结果为空而非回退）；`service.rs` 新增 `qa_mentions_limit_retrieval_to_selected_notes_before_top_k`（选中 n1 且 B 分更高，`top_k=1` 来源与提示词仅含 A 块、`retrieval_status=ok`、来源仅 n1）与 `qa_mention_scope_empty_does_not_fallback_to_unselected_notes`（提及无索引笔记 n3，`retrieval_status=empty`、来源 `[]`、提示词无未选笔记正文且不回退 A）。验证结果：完整 `cargo test` 680 passed / 0 failed / 3 ignored；RAG 检索单测全绿；`npm run test:unit` 48 文件 / 455 passed；`npm run build` 通过。未修改前端、未新增依赖、未连接个人数据库或系统凭据、未写入真实 API Key。

### P3 前端编辑器与展示（3.0 人日）

- [x] **M5 类型、纯函数工具、服务与 store（0.5）**：扩展 `types/assistant.ts`、`utils/assistantMentions.ts`（偏移 / 切分 / 校验 / 映射 / 异常回退）、`utils/assistant.ts`（route `note` / 目标提示常量）、`services/assistant.ts::mapRunOptions`、`stores/assistant.ts::sendMessage` 与 `retryMessage`；单测覆盖 Unicode 偏移、emoji、首尾空白、重复 / 重叠 / 越界回退、旧消息无 mentions、选项映射、重试携带提及。验收：纯函数与 store / service 单测通过；旧测试补齐不改既有行为。

  **M5 结果：**（2026-12-24）`src/types/assistant.ts` 新增 `MentionRole`、`MentionNoteStatus`、`ChatMentionInput`（camelCase）、`ChatMessageMention`（snake_case，含 `note_status`）、`ChatMentionDraft`，`ChatMessage` 新增必填 `mentions`，`ChatRunOptions` 新增可选 `mentions`。新增 `src/utils/assistantMentions.ts`：`normalizeMentionTitle` 与后端一致（trim 后 1–200 字符、拒绝换行 / 控制字符）；`computeMentionOffsets` / `toMentionInputs` 将片段序列化为 trim 后正文与 Unicode 标量偏移（忽略空白、规范化标题与 `noteId`，非法 token 退化为纯文本）；`validateMentionsForSend` 校验数量上限 5、`noteId` 唯一非空、标题、整数偏移、越界 / 顺序 / 重叠与 `@标题` span，并在 `agent` 正文恰为 `整理当前笔记` 且无提及时返回 `CHAT_MENTION_REQUIRED: 请先输入 @ 选择要整理的笔记`，其余非法返回 `CHAT_MENTION_INVALID: 所选笔记已失效或提及格式不正确，请移除后重新选择`；`splitContentByMentions` 按偏移切分历史消息，遇到越界 / 乱序 / 重叠 / 重复 / 非法标题 / span 不匹配 / 超量时整体回退纯文本；`roleForMentions`、`getMentionBadgeKind` / `getMentionBadgeLabel`（目标 / 参考 / 限定 / 失效）；`fromMessageMentionsForRetry` 将历史提及转为 camelCase 入参并按偏移排序且保留失效项；`insertMentionIntoContent` 为纯文本模型提供替换查询词、补空格与 trim 后偏移计算。`src/utils/assistant.ts` 的 `ParsedAssistantRouteQuery` 增加 `noteId` 并解析 `note`（空白忽略、`hasAny` 计入），`buildAssistantOrganizeRoute(kp, noteId?)` 可按需附加 `note`，新增 `AGENT_ORGANIZE_TARGET_HINT`。`src/services/assistant.ts::mapRunOptions` 原样透传 camelCase `mentions`，未提供或空数组时不发送该字段。`src/stores/assistant.ts` 的 `sendMessage(rawContent, mentions?)` 增加发送前提及校验、仅非空时携带 `options.mentions`，`retryMessage` 从失败消息前的用户消息转换并携带原提及。测试：新增 `src/utils/__tests__/assistantMentions.test.ts`（17 项，覆盖标题规范化、Unicode / emoji / 首尾空白偏移、多提及、序列化、非法结构、切分与异常回退、角色 / 徽标、重试映射、插入替换）；`utils/__tests__/assistant.test.ts` 更新路由 `note` 解析 / 构造与目标提示用例；`services/__tests__/assistant.test.ts` 补 mentions 透传、空数组省略、中文错误码解析；`stores/__tests__/assistant.test.ts` 补发送携带 mentions、agent 快捷指令本地拒绝、后端 `CHAT_MENTION_INVALID` 错误保留、重试携带历史提及与失效提及错误；`src/test/fixtures.ts` 与 `fixtures.test.ts` 将历史会话消息同步为显式 `mentions: []`。验证结果：定向 Vitest 5 文件 / 63 passed；全量 `npm run test:unit` 49 文件 / 479 passed；`npm run build` 通过。未新增依赖、未连接个人数据库或系统凭据、未写入真实 API Key、未执行 git commit。
- [x] **M6 内联提及编辑器（1.0）**：实现 `AssistantMentionEditor.vue` 与 `AssistantComposer.vue` 集成：token DOM / 序列化同步、中文 IME、Enter / Shift+Enter、Backspace / Delete 整块删除、复制 / 粘贴纯文本、撤销重做、字数与高度、快捷指令保留提及、禁用 / busy 态、无障碍属性；单测覆盖核心编辑器逻辑（纯函数优先 + 组件交互测试可控范围内）。验收：token 不可拆、外部 `setDraft` / 清空同步正确、无重复输入循环、4000 字与上限逻辑正确。

  **M6 结果：**（2026-12-24）新增 `src/utils/assistantMentionEditor.ts`：`editorPartsFromSerialized` 按正文与提及重建文本 / token 片段（非法偏移安全回退纯文本）；`serializeEditorSequence` 按 DOM 顺序序列化文本、换行与 token，按 trim 后正文计算 Unicode 偏移，非法或同 `noteId` 重复 token 作为普通文本处理并有单测；`sequenceToPlainText` 输出复制用纯文本 `@标题`；`buildQuickPromptSerialization` 保留 mentions 并置前、后接空格与 prompt；`findMentionQuery` / `findMentionQueryForParts` 识别非空白 `@查询词` 且不误触 token 内 / token 末尾；`removeAdjacentMention` 在光标紧邻 token 时整块删除并重算偏移；`plainTextFromClipboard` / `sanitizePastedPlainText` 仅保留纯文本、规范化换行并可剥离 HTML 样式脚本；新增 token 角色辅助 `editorTokenRole` / `editorTokenBadgeLabel` / `editorTokenRoleLabel`（agent 首个目标、其余参考，qa 限定）。新增 `src/components/assistant/AssistantMentionEditor.vue`：`contenteditable` 编辑器（`role="textbox"`、`aria-multiline`、`aria-label="输入消息"`、模式占位、`aria-invalid` / `aria-describedby` / `aria-expanded` / `aria-controls` / `aria-activedescendant`、禁用态）；原子 token `<span class="mention-token" contenteditable="false" data-note-id data-note-title data-mention-id>`（标题单行省略并保留完整 `data-note-title`，agent 目标 / 参考与 qa 限定样式及徽标，`aria-label` 含角色）；普通输入与中文 IME 组合态不拦截 Enter / Arrow / Tab、不触发 `@` 查询；Enter 发送、Shift+Enter 插入换行；Backspace / Delete 紧邻 token 整块删除；撤销 / 重做维护内容 + mentions + 光标快照（`Ctrl/Cmd+Z`、`Ctrl/Cmd+Shift+Z`、`Ctrl+Y` 覆盖输入、插入 / 删除 token、粘贴等提交）；复制 / 剪切仅写 `text/plain`，粘贴与拖放仅处理纯文本且粘贴的 `@标题` 不产生 token；输入 / token 变更即时 emit `update:modelValue` 与 `update:mentions`，外部 props 更新比较序列化值避免输入循环并重建 DOM，暴露 `focus` / `focusAtEnd` / `setDraft` / `insertMention`（去重 / 5 篇上限 / disabled 校验）/ `applyQuickPrompt` / `clear` / `getSerialized`，并预留 `open-picker` / `close-picker` 事件供 M7 接入，最大高度 180px 溢出滚动。改造 `AssistantComposer.vue`：接入提及编辑器，新增 `mentions` prop 与 `update:mentions` emit，保留快捷指令 / 字数 / 停止发送 / 高度行为；agent 无提及且草稿为 `整理当前笔记` 时禁用发送并显示 `请先输入 @ 选择要整理的笔记`，底部提示加入 `@ 选择笔记`；`applyQuickPrompt` / `setDraft` / `clear` / `insertMention` 透传并保持无编辑器时降级。测试：新增 `src/utils/__tests__/assistantMentionEditor.test.ts`（15 项，覆盖片段重建、序列化与重复 / 非法 token、快捷指令保留提及、`@` 查询与 token 边界、整块删除与偏移、role 标记、剪贴板纯文本）；新增 `src/components/assistant/__tests__/AssistantComposer.test.ts`（6 项，使用轻量 fake renderer 覆盖编辑器属性与占位、目标提示与 IME 不拦截 Enter、Enter / Shift+Enter / 点击发送、快捷指令保留提及偏移、token 插入去重 / 5 篇上限 / `setDraft` / `clear`、撤销重做恢复内容与 mentions、4000 字禁用与 `aria-invalid`、busy 停止按钮与 disabled 态）。验证结果：定向 Vitest 3 文件 / 23 passed；全量 `npm run test:unit` 51 文件 / 500 passed；`npm run build`（vue-tsc + vite build）通过。说明：真实 contenteditable 浏览器选区 / 剪贴板 / IME 行为在本阶段以纯函数与可控组件测试覆盖，桌面端手工验收留待 M11；未新增依赖、未连接个人数据库或系统凭据、未写入真实 API Key、未执行 git commit。
- [x] **M7 `@` 笔记选择器（0.5）**：实现 `AssistantNoteMentionPicker.vue` 与 Composer 查询 / 防抖 / 竞态处理、键盘 / 鼠标选择、重复与 5 篇上限、空 / 加载 / 错误态、模式提示；复用 `listNotes` / `searchNotes`。验收：输入 `@` 触发与关闭条件、搜索竞态、键盘选择、插入后替换 `@查询词` 与补空格、无障碍 role / aria 均通过测试。

  **M7 结果：**（2026-12-24）新增 `src/utils/assistantMentionPicker.ts`：`buildMentionPickerItems` 空查询按 `updated_at` 降序、非空保留后端顺序、最多 12 条、跳过非法标题 / 重复 ID，每项仅含标题 / 课程与知识点路径 / 更新时间（不读取 `excerpt`）；`replaceMentionQueryWithToken` 校验查询范围 span、重复 / 5 篇上限 / 非法输入，替换 `@查询词` 为 token、后接非空白或位于末尾时补一个空格（已有空白不重复补）、重算全部 mentions 偏移并返回空格后光标；导出模式提示与加载 / 空 / 错误 / 重试 / 重复 / 上限文案常量。新增 `src/components/assistant/AssistantNoteMentionPicker.vue`：`role="listbox"` / `role="option"`、`aria-selected`、标题单行省略、路径与相对时间、`mousedown` 阻止失焦并选中、悬停高亮、active 项滚动可见、加载中「正在搜索笔记…」、空结果「未找到匹配的笔记」、失败「加载笔记失败」+ 重试、`agent` / `qa` 模式提示。扩展 `AssistantMentionEditor.vue`：`pickerOpen` prop 与 `picker-move` / `picker-confirm` / `picker-close` 事件，选择器打开时拦截 ArrowUp / ArrowDown / Enter / Tab / Esc（不触发发送），方向键 / Home / End / 点击 / 失焦时重检查询并关闭，Esc 后抑制重复打开直至再次输入；暴露 `replaceMentionQuery` 调用纯函数替换查询并记录撤销历史，保留 M6 `insertMention` 行为。扩展 `AssistantComposer.vue`：接入选择器与 `notesApi.listNotes` / `searchNotes`，150ms 防抖 + 请求令牌防旧响应覆盖、关闭 / 卸载时取消定时器并失效请求，空查询与搜索错误 / 重试，`aria-expanded` / `aria-controls` / `aria-activedescendant` 绑定，选择器定位在输入框上方不改变布局，重复提示「该笔记已在当前消息中」并关闭保留原 token，达到 5 篇提示「最多添加 5 篇笔记」且保持选择器打开，提示区 `role="status" aria-live="polite"`，外部点击 / 失焦 / 禁用关闭，`setDraft` / `applyQuickPrompt` / `clear` 同步关闭。测试：新增 `src/utils/__tests__/assistantMentionPicker.test.ts`（7 项：列表排序 / 截断 / 剔重 / 无摘要、模式提示、替换与空格 / emoji / 已有 token 偏移、非法 / 重复 / 上限失败）；新增 `src/components/assistant/__tests__/AssistantNoteMentionPicker.test.ts`（4 项：role / aria / 路径 / 时间、鼠标阻止失焦选中与悬停、加载 / 空 / 错误重试、qa 提示）；新增 `src/components/assistant/__tests__/AssistantComposer.picker.test.ts`（10 项，stub 编辑器 + Mock `notesApi` + fake timers：防抖触发与 12 条 / aria、查询变化重置防抖、慢旧响应不覆盖新查询、键盘循环与确认关闭、鼠标选择与悬停、重复提示关闭保留、5 篇上限保持打开、空 / 错误重试、关闭取消待执行搜索与禁用态、qa 提示）；新增 `src/components/assistant/__tests__/AssistantMentionEditor.picker.test.ts`（3 项：选择器键盘拦截不发送、替换查询保留已有提及并关闭、重复 / 非法 / 禁用安全失败）。验证结果：定向 Vitest 5 文件 / 30 passed；全量 `npm run test:unit` 55 文件 / 524 passed；`npm run build`（vue-tsc + vite build）通过。说明：真实浏览器 selection / 滚动 / IME 选区联动仍需 M11 桌面手工验收；未新增依赖、未连接个人数据库或系统凭据、未写入真实 API Key、未执行 git commit。
- [x] **M8 笔记页入口、路由自动提及与发送闭环（0.5）**：`NoteWorkspace` 传 noteId；`AssistantView` 解析 `note`、查询笔记、自动生成 token + 草稿、失败提示、清 query 与防重复消费；`handleSend` 传 mentions；发送成功清空失败保留；`openNewConversation` 清空；顶栏目标上下文；更新 `AssistantView.test.ts` stub 与路由测试。验收：从笔记页点击后输入框展示 `@标题 整理当前笔记`；旧路由无 note 仍兼容；查询失败不生成假目标。
  **M8 结果：**（2026-12-24）`NoteWorkspace.vue` 的 `openAiOrganize()` 改为先 `await notes.flushSave()`，成功后再用 `notes.note?.id ?? null` 调用 `buildAssistantOrganizeRoute` 并跳转，flush 失败不跳转且不生成路由。`AssistantTopBar.vue` 新增可选 props `targetNoteTitle` / `targetNoteStatus` / `targetNoteRecent`，在原有知识点 chip 旁展示「整理目标：@标题」或「最近整理目标：@标题」，失效状态显示错误色、图标与「已失效」徽标及含回收站 / 删除说明的 tooltip。`AssistantView.vue` 新增 `draftMentions` 与 `routeNoteNotice`：`consumeRouteQuery()` 解析 `note`，有 `kp` 时用 `notesApi.getNote(kp, noteId)` 校验活跃笔记，否则用 `notesApi.listNotes()` 兜底匹配；成功用 `normalizeMentionTitle` + `computeMentionOffsets` 生成 `@{标题} {draft ?? 整理当前笔记}` 与对应 mentions，替换旧草稿 / 旧提及并 `focusAtEnd`；查询失败 / 回收 / 非法标题不插入提及、保留 `draft` 文本（无则清空）并显示非阻断提示「目标笔记已删除或不可用，请重新选择」；消费后仍 `router.replace({ path: '/assistant' })` 清 query，watch 增加 `route.query.note` 并沿用 `consumingQuery` 锁；`handleSend` 携带 `draftMentions`，成功清空 draft 与 mentions，失败保留；`openNewConversation` / `fillSamplePrompt` 清空 mentions（后者同时清提示）；顶栏在 agent 模式下按草稿首个 offset 提及计算目标，草稿为空时回退当前会话最近用户消息 `target` 提及并带 `note_status`，qa 模式不展示。测试：更新 `src/views/__tests__/AssistantView.test.ts`（Composer / TopBar / ConversationList stub 捕获 props 与 emit、mock `notesApi`，新增 6 项覆盖 note 成功生成 token + 默认草稿 / 顶栏目标、查询失败不生成假目标并提示、缺 kp 走 listNotes、发送携带 mentions 成功后清空、发送失败保留、新会话清空；既有旧路由兼容 2 项保持通过）；新增 `src/components/notes/__tests__/NoteWorkspace.organize.test.ts`（2 项：flush 成功后携带最新 noteId 跳转、flush 失败不跳转）。验证结果：定向 Vitest 2 文件 / 10 passed；全量 `npm run test:unit` 56 文件 / 532 passed；`npm run build`（vue-tsc + vite build）通过。未新增依赖、未连接个人数据库或系统凭据、未写入真实 API Key、未执行 git commit。
- [x] **M9 历史消息、失效状态与重试展示（0.5）**：用户气泡按 mentions 分段渲染 chip（目标 / 参考 / 限定 / 失效）；异常偏移回退纯文本；顶栏最近目标回退；动作卡片保持标题显示；重试带原提及；如实现「范围检索为空」提示则在前端基于相邻用户消息提及补充文案。验收：历史读回 / 重启后仍展示 chip；笔记删除 / 回收后显示失效但不影响历史阅读；既有 assistant 消息渲染与引用功能无回归。
  **M9 结果：**（2026-12-24）`src/utils/assistant.ts` 新增 `ASSISTANT_RETRIEVAL_EMPTY_TEXT` / `ASSISTANT_SCOPED_RETRIEVAL_EMPTY_TEXT`、`getAssistantScopedMentionCount(messages, index)`（向上查找相邻前一条用户消息的 `mentions.length`），`getAssistantMessageRetrievalHint` 增加可选 `scopedMentionCount`，仅在 `qa` 且存在范围提及时返回「所选笔记范围内未检索到相关内容」。`AssistantMessageItem.vue` 用户气泡改为通过 `splitContentByMentions` 分段渲染：文本段保留 `white-space: pre-wrap`，提及段渲染内联 chip（目标 / 参考 / 限定 / 失效；异常偏移由工具整体回退纯文本、无 mentions 的历史消息照常纯文本展示）；失效 chip 使用危险色虚线、删除线、警示图标与「（已失效）」后缀，tooltip / aria-label 区分回收站与已删除；助手错误重试按钮仍回传消息 id 走 store 原提及重试；动作卡片保持 `改写笔记：...` 标题展示。`AssistantMessageList.vue` 对每条消息计算并透传相邻用户提及数量以支持范围空提示。顶栏最近目标回退与失效状态透传沿用 M8 的 `targetNoteContext`（仅在 agent 且草稿整体为空时回退当前会话最近 `target` 提及）。测试：扩展 `src/utils/__tests__/assistant.test.ts`（新增范围空提示与相邻用户提及计数用例，共 14 项）；新增 `src/components/assistant/__tests__/AssistantMessageItem.mentions.test.ts`（6 项：历史 agent 目标 / 参考 chip、qa 限定 chip、回收站 / 删除失效文案与类名、异常偏移与无提及回退纯文本、错误重试回传消息 id、动作卡片标题、范围空提示）；新增 `src/components/assistant/__tests__/AssistantTopBar.test.ts`（4 项：整理目标 / 最近整理目标、回收站与删除失效 tooltip、无目标不展示）；新增 `src/components/assistant/__tests__/AssistantMessageList.scoped.test.ts`（1 项透传相邻提及数量）；扩展 `src/views/__tests__/AssistantView.test.ts`（11 项，新增历史最近目标回退与失效透传、草稿非空不回退、重试携带原 mention 发起运行）。验证结果：M9 相关定向 Vitest 通过（util 14 / MessageItem 6 / TopBar 4 / MessageList 1 / AssistantView 11）；全量 `npm run test:unit` 59 文件 / 547 passed；`npm run build`（vue-tsc + vite build）通过。未新增依赖、未连接个人数据库或系统凭据、未写入真实 API Key、未执行 git commit。

### P4 回归与交付验收（1.0 人日）

- [x] **M10 全量自动化回归与跨模块检查（0.5）**：运行 `cd src-tauri && cargo test`、`npm run test:unit`、`npm run build`；重点回归学习助手问答 / 整理 / 动作应用撤销 / 流式渲染 / 引用、笔记搜索与回收站过滤、RAG 范围与隐私、迁移与旧备份 / 云快照恢复；检查旧调用不传 `mentions`、旧会话读回、旧备份恢复。验收：自动化全绿；无新增 dead_code / 警告超基线；无新增依赖。
  **M10 结果：**（2026-12-24）全量自动化回归通过：`cd src-tauri && cargo test` 682 passed / 0 failed（2 项 lib ignored + 1 项本地嵌入模型冒烟 ignored）；`npm run test:unit` 59 文件 / 547 passed；`npm run build`（vue-tsc + vite build）通过。跨模块检查：既有测试覆盖旧调用不传 `mentions`（`src/services/__tests__/assistant.test.ts` 默认 / 空数组 options 不含 `mentions`、`src/stores/__tests__/assistant.test.ts` 首次发送与无提及重试省略字段）、旧会话读回（Rust `legacy_messages_without_mentions_return_empty_and_message_delete_cascades` 与前端 legacy 夹具）、迁移与旧 v6 备份 / 云快照恢复、问答 / 整理 / 动作应用撤销 / 流式渲染 / 引用、笔记搜索与回收站过滤、RAG 范围与隐私。补齐备份 / 快照提及保留断言：`src-tauri/src/backup/mod.rs` 新增 2 项隔离 TempDir 测试（`shared_restore_pipeline_preserves_assistant_mentions_for_current_backup` 验证新备份恢复后 `chat_message_mentions` 快照标题 / 角色 / 偏移与 `note_status` 通过 `get_chat_conversation_in_conn` 可读回；`shared_restore_pipeline_upgrades_backup_without_mentions_and_reads_legacy_conversation` 验证无 `chat_message_mentions` 表的旧备份恢复后自动建表、旧消息读回为空提及且恢复后提及表可写可读）；`src-tauri/src/cloud_backup/snapshot.rs` 的 `snapshot_retains_history_trash_subtree_and_ai_proposal_data` 增加会话 / 消息 / 提及夹具并断言云快照包含 `chat_message_mentions` 数据与标题。告警与依赖：无新增代码警告或 dead_code（仅环境增量缓存 hard link 提示，非代码告警）；`package.json` / `package-lock.json` / `src-tauri/Cargo.toml` / `src-tauri/Cargo.lock` 无变更，未新增依赖；测试均使用隔离临时数据库与 Mock / 假密钥，未连接个人数据库、未写入真实 API Key、未执行 git commit。
- [x] **M11 桌面手工验收与文档（0.5）**：按第九章清单在隔离测试库 / 桌面端执行手工验收并记录 `docs/助手笔记@提及手工验收记录-YYYYMMDD.md`（含未测项）；更新 `docs/学习助手使用说明.md`（`@` 用法、目标 / 参考 / 限定语义、无目标整理提示、失效提及说明、错误码）与必要路线图 / 任务书状态；核查日志 / 错误串无正文、提及标题、提示词、模型原文与密钥。验收：清单逐项记录真实结果；文档与实现一致。
  **M11 结果：**（2026-12-24）经用户明确授权「不需要隔离」，使用真实桌面应用与本机真实配置（提供方显示「测试 · deepseek-flash」，未读取 / 回显 / 记录真实 API Key）按 9.2 清单逐项验收；全程仅创建并操作自建测试课程 / 知识点 / 笔记 A、B、回收站笔记 R 与测试会话，验收后已通过 `delete_chat_conversation` / `delete_course` 清理（测试笔记 A 已彻底删除，测试会话、提及、动作与 `note_trash` 计数为 0），用户原有会话保留；临时备份文件已删除。新增 `docs/助手笔记@提及手工验收记录-20261224.md`：记录 9.2 全部十项结果、自动化回归（`npm run test:unit` 59 文件 / 547 passed；`npm run build` 通过；Rust 迁移 / 备份恢复定向 4 项通过）、未测项（个人库未做 v8 降级启动、未在个人库执行实际恢复、真实 WebDAV 未配置、IME 组合输入通过 CDP `Input.imeSetComposition` 模拟、完整桌面进程关闭重开未执行，历史使用 WebView `Page.reload()` 验证；重试失效提及验证仅在自建测试会话临时写入错误状态）以及个人库清理与隐私抽查（日志 65 行与数据库错误列扫描命中 0）。验收中发现并修复：已有历史会话时从笔记页「AI 整理」会复用旧会话而非新建——`src/views/AssistantView.vue` 的 `consumeRouteQuery()` 在存在 `noteId` 时先调用 `assistant.createConversation()` 再 `applyRouteQuery()`，`src/views/__tests__/AssistantView.test.ts` 补断言，定向测试 11 passed；桌面复测新会话标题 `整理：<A>` 正常。实测通过：笔记页自动生成 `@A 整理当前笔记` 与顶栏目标、工具仅读取 / 提案目标 A（真实模型尝试改 B 被后端 `VALIDATION_FAILED` 拒绝且仅生成 A 的待确认动作）、选择器空查询 / 搜索 / 键盘 / 鼠标 / Esc、IME 组合不误触发、重复与 5 篇上限、token 原子删除 / 复制粘贴纯文本 / 撤销恢复结构化提及 / Shift+Enter 换行 / 4000 字禁用 / 快捷指令保留 token、`qa` 限定仅命中 A 与范围为空不回退、无 `@` 问答回归、多提及删 A 后 B 自动成为目标、历史 chip 与回收站 / 删除失效状态、重试失效提及返回 `CHAT_MENTION_INVALID` 且消息数不增、前端禁用与绕过前端 `start_chat_run` 返回 `CHAT_MENTION_REQUIRED`、`backup_database` 临时备份 `integrity_check=ok` 且保留提及行。文档更新：`docs/学习助手使用说明.md` 新增 6.6 节（`@` 用法、目标 / 参考 / 限定语义、无目标提示、失效提及、选择器 / token / 字数行为与错误码表），更新功能概览、快速开始、笔记页入口、隐私存储 / 外发范围、错误码表（`CHAT_MENTION_REQUIRED` / `CHAT_MENTION_INVALID`）与当前版本限制第 14 条、对应文档与验收状态；`task_4.md` 勾选 M11 并更新状态为 P0–P4 已完成（M0–M11）。未新增依赖、未写入真实 API Key 或正文 / 提示词 / 模型原始响应、未执行 git commit。

---

## 九、测试与验收

### 9.1 自动化测试

**Rust（`cd src-tauri && cargo test`）**

- 迁移：`009` 在空库 / v8 旧库执行成功、重复执行幂等；`MIGRATIONS` 长度 9、`current_schema_version()==9`；既有备份 / 云快照恢复测试保持通过且旧快照恢复后可建新表。
- 提及校验：合法单个 / 多个提及（中文、emoji、标题含空格）；偏移基于 trim 后 Unicode 字符；越界、重叠、顺序错乱、`noteId` 重复、标题含换行 / 控制字符 / 超过 200 字、span 不匹配、数量 > 5 均返回 `CHAT_MENTION_INVALID`；已入回收站 / 不存在的 `noteId` 返回 `CHAT_MENTION_INVALID` 且无会话 / 消息 / 提及写入、无提供方请求；`agent` `整理当前笔记` 无提及返回 `CHAT_MENTION_REQUIRED`。
- 角色与持久化：`agent` 首个按偏移为 `target` 其余 `reference`；`qa` 全为 `reference`；Mock `start_chat_run` 后用户消息与提及同事务存在；`get_chat_conversation` 带 `mentions` 与 `note_status`（available / trashed / missing）；旧消息 / 旧库无记录返回空；删除会话级联清理提及；移除笔记物理删除后历史提及仍保留且状态 `missing`。
- 标题：新会话 `agent` 有目标 → `整理：...` 截断 30 字；`qa` 有提及 → `问答：...`；无提及沿用旧 `default_conversation_title`；已有会话发送不改名。
- 提示词与动作：同知识点 A（目标）/ B（较新）场景，系统提示词包含 A 的 ID 与标题、不包含猜测 B 的 `get_note_by_point` 引导；参考笔记块仅列当前标题不含正文；预算 ≤ 2200 且目标 ID 完整；Mock 工具调用 `propose_update_note` 指向 B 被拒绝且无动作；指向 A 正常创建；无目标时既有 prompt / agent 行为测试保持通过；JSON 工具调用模式同样受保护。
- 问答检索：`note_ids` 过滤本地 / 云端候选（或按现有双分支测试覆盖），结果只含所选笔记；范围为空 `retrieval_status="empty"` 不回退；与 `course_ids` / `knowledge_point_ids` / `tag_ids` / privacy 过滤叠加；无提及检索结果与既有测试一致。
- 隐私：错误字符串与日志断言不包含笔记正文（测试中放唯一敏感字符串验证不出现在 error / log / 事件负载）；提及标题快照只写本地 SQLite，不进入错误文案。
- 备份 / 快照：新备份 / 云快照包含 `chat_message_mentions` 数据；旧 v8 备份 / 快照恢复成功且表被迁移创建；恢复后 `get_chat_conversation` 可读回提及。

**前端（`npm run test:unit`）**

- `utils/__tests__/assistantMentions.test.ts`：Unicode / emoji / 中文 / 首尾空白偏移；`splitContentByMentions` 正常分段、多个提及、旧消息无 mentions、越界 / 重叠 / 顺序异常回退；标题规范化与校验；`toMentionInputs` / `fromMessageMentionsForRetry`；插入 / 替换查询词偏移。
- `utils/__tests__/assistant.test.ts`：`parseAssistantRouteQuery` 解析 `note`、空白忽略、`hasAny`；`buildAssistantOrganizeRoute(kp, noteId)` 与不传 note 的兼容形状。
- `services/__tests__/assistant.test.ts`：`mapRunOptions` 透传 mentions（camelCase）与省略时不出现字段；`start_chat_run` 参数；旧 options 兼容；错误解析 `CHAT_MENTION_INVALID` / `CHAT_MENTION_REQUIRED`。
- `stores/__tests__/assistant.test.ts`：`sendMessage(content, mentions)` 传参并成功清理 / 失败保留（由 view 或 store 决定，测试实际职责）；`retryMessage` 从历史消息转换 mentions 并携带；删除笔记错误处理；旧测试回归。
- 组件逻辑测试：
  - `AssistantComposer` / `AssistantMentionEditor`：`@` 打开与查询、防抖 / 竞态、键盘上下 / Enter / Esc、重复笔记与 5 篇上限、token 删除整块、IME 不触发发送 / 选择器、复制粘贴纯文本、撤销重做、快捷指令保留提及、4000 字禁用、无障碍属性；组件测试可使用轻量 DOM / fake renderer 与纯函数辅助，需覆盖关键交互（不要求像素级视觉）。
  - `AssistantView`：路由 `note` 成功自动插入 `@title` + 草稿、查询失败提示、清 query 防重复、新会话清空 mentions、发送成功清空、顶栏目标计算（草稿目标 / 最近历史目标 / 无目标）、重试。
  - `AssistantMessageItem`：用户气泡 chip 分段、目标 / 参考 / 限定 / 失效样式或文案、异常偏移回退纯文本；assistant 原有渲染 / 来源 / 动作测试保持通过。
  - `AssistantTopBar`：目标 chip 展示 / 隐藏 / 失效；知识点 chip 保留。
  - `NoteWorkspace`：AI 整理按钮传递 `noteId`、flush 后跳转；保存失败 / 无笔记禁用保持既有行为。
- 回归：既有学习助手测试（问答 / 整理 / 动作 / 中断恢复 / 来源 / stub 测试）通过；因 `ChatMessage` 新增 `mentions` 而更新的夹具 / exact-key 测试逐项列出。

### 9.2 桌面手工验收清单

> 仅当全部子项在真实桌面端（推荐隔离用户数据目录 / 隔离数据库，不触碰个人库）手工验证通过后勾选；未测项在验收记录中如实注明。

- [ ] 旧库升级：由当前 schema v8 的隔离库启动升级到 v9，旧会话可正常打开、消息无提及显示正常；重复启动无迁移错误。**（2026-12-24 验收说明：个人真实库已为最新 schema，未做破坏性降级桌面启动；由 Rust `migration_009_creates_mentions_table_idempotently_and_upgrades_v8` 覆盖，见 `docs/助手笔记@提及手工验收记录-20261224.md` 3.1 / 第 4 节）**
- [x] 笔记页 → 整理目标：同知识点准备 A（目标，较旧）、B（较新）；在 A 页面点击「AI 整理」跳转后输入框显示 `@A 整理当前笔记`、顶栏显示「整理目标：A」；发送后新会话标题为 `整理：A`；模型工具步骤读取并改写的是 A，未读取 / 改写 B；动作卡片标题显示 A 的标题。
- [x] 输入 `@` 选择：输入 `@` 弹出选择器，空查询展示最近笔记、输入关键词搜索、键盘上下 / Enter / Esc、鼠标点击；中文输入法打 `@` 或组合输入不误触发；选中后 token 不可拆分，继续输入文本位置正确；重复选择同笔记提示且不插第二个；第 6 篇提示上限。
- [x] token 编辑：Backspace / Delete 整块删除；复制 token 粘贴为普通 `@标题` 文本不形成目标；撤销后 token 与结构化提及一致恢复；Shift+Enter 换行、Enter 发送；4000 字超限禁用；快捷指令点击保留已有 token（`整理当前笔记` 无 token 时禁用并提示）。
- [x] 问答限定：`qa` 模式 `@A` 提问，回答来源仅来自 A（准备 B 含相关但不该命中的内容）；无相关内容时提示未检索到且不回退；无 `@` 问答保持原有检索行为。
- [x] 多提及：`agent` 模式 `@A @B 参考 B 整理 A`（A 在前）时提示词 / 动作目标为 A，B 仅参考；尝试让模型改 B 不产生对 B 的动作（或在提示 / 工具保护下不落动作）；删除 A 的 token 后第 1 个变 B 时目标随之切换。
- [x] 历史与失效：发送后切换会话 / 重启应用，用户气泡展示提及 chip 且状态正确；将 A 移入回收站 / 彻底删除后重新打开旧会话，chip 显示已失效但历史可读；重试引用已失效 A 的消息提示错误且不新增消息；删除会话后数据库无残留提及行。**（验收说明：历史持久化通过切换会话与 WebView `Page.reload()` 验证，完整桌面进程关闭重开未执行；重试测试仅在自建测试会话临时注入错误状态，见验收记录 3.7 / 第 4 节）**
- [x] 无目标整理拦截：`agent` 模式不添加 `@` 直接点击 `整理当前笔记` 或输入该短语，前端禁用并提示；若绕过前端后端返回 `CHAT_MENTION_REQUIRED`。
- [ ] 备份 / 快照：隔离库本地备份 / 恢复后提及记录仍可读回；旧备份恢复后迁移建表且助手页面正常（真实 WebDAV 如未配置可在记录中注明未测）。**（2026-12-24 验收说明：已执行临时文件本地备份并校验 `chat_message_mentions` 可读回；为避免覆盖个人库未执行个人库实际恢复，旧备份恢复 / 迁移与云快照保留提及由 Rust 定向测试覆盖；真实 WebDAV 未配置未测，见验收记录 3.9 / 第 4 节）**
- [x] 隐私与日志：桌面操作后抽查日志 / 错误串中无明文 API Key、笔记正文、用户消息正文、提及标题快照、提示词、模型原始响应；不使用真实密钥进行任何文档 / 日志记录；如有真实模型测试，按既有隔离与授权流程单独记录。

### 9.3 测试数据建议

- 隔离测试库：1 门课程 / 1 个知识点下两篇笔记 A（较旧，内容唯一标记 `TARGET_A_UNIQUE`）与 B（较新，内容唯一标记 `OTHER_B_UNIQUE`），标题分别含中文与 emoji / 空格样例；一篇回收站笔记 R；一篇已彻底删除笔记 D（用于历史失效状态）；Mock 传输与假密钥存储；旧版 v8 数据库 / 备份夹具用于升级测试。禁止连接个人数据库做迁移 / 删除验收。

---

## 十、交付物清单

| 类别 | 交付物 |
| --- | --- |
| 迁移 | `src-tauri/migrations/009_assistant_mentions.sql`；`src-tauri/src/db/mod.rs` 注册与版本测试更新 |
| 后端代码 | `models/assistant.rs`、`assistant/{service,prompt,tools}.rs`（可按实现新增 `assistant/mentions.rs`）、`commands/assistant.rs`、`models/rag.rs`、`rag/{retrieval,scope}.rs` 相关修改 |
| 前端代码 | `types/assistant.ts`、`utils/assistantMentions.ts`（新建）、`utils/assistant.ts`、`services/assistant.ts`、`stores/assistant.ts`、`components/assistant/{AssistantComposer,AssistantMentionEditor,AssistantNoteMentionPicker,AssistantTopBar,AssistantMessageItem,AssistantMessageList}.vue`、`views/AssistantView.vue`、`components/notes/NoteWorkspace.vue` |
| 测试 | Rust 迁移 / 校验 / 存储 / 读回 / 标题 / 提示词 / 动作保护 / 检索范围 / 备份兼容测试；前端工具 / 服务 / store / 组件测试；回归修复的夹具 |
| 文档 | `docs/学习助手使用说明.md` 更新（@ 用法、语义、失效、错误码、已知限制）；`docs/助手笔记@提及手工验收记录-YYYYMMDD.md`；如需在路线图 / 任务总览登记状态则同步更新 |

---

## 十一、排期参考

| 顺序 | 任务 | 人日 | 前置 | 里程碑 |
| --- | --- | --- | --- | --- |
| 1 | M0 约定与夹具 | 0.5 | 无 | 口径 / 夹具确认 |
| 2 | M1–M2 迁移 + 校验 + 存储读回 | 1.0 | M0 | 后端可保存 / 读回提及 |
| 3 | M3–M4 提示与检索 | 1.0 | M1、M2 | 整理目标可靠、问答范围受限 |
| 4 | M5 类型工具服务 store | 0.5 | 可并行 M2 | 前端数据层就绪 |
| 5 | M6–M7 编辑器与选择器 | 1.5 | M5 | 输入框可内联 `@` 选择 |
| 6 | M8–M9 入口 / 历史 / 重试 | 1.0 | M3、M6、M7 | 端到端对话体验闭环 |
| 7 | M10–M11 回归 / 验收 / 文档 | 1.0 | 全部 | 交付候选 |

总计约 6.5 人日；M1–M4 与 M5–M7 在接口冻结后可部分并行，合并前运行交叉回归。

---

## 十二、风险与待确认事项

| 风险 / 待确认 | 影响 | 缓解 / 默认处理 |
| --- | --- | --- |
| `contenteditable` 在中文 IME / 选区内输入 / 撤销重做上存在浏览器差异 | 输入丢字、token 被拆、光标错位 | 以 DOM token 为唯一序列化来源；自定义快照历史；IME 组合态显式测试；核心偏移 / 校验放纯函数；不引入富文本库；桌面上使用 WebView 实测清单覆盖 |
| 普通文本 `@标题` 被误认为目标 | 用户以为已指定但后端无结构化提及 | token 与普通文本样式明确区分；发送前仅以结构化 mentions 为准；无 target 时 `整理当前笔记` 被拦截并提示；测试粘贴文本不生成 token |
| 后端仅按文本解析或遗漏偏移 trim 导致目标错误 | 稳定性 / 正确性回退 | 强制结构化字段 + 偏移基于 trim 后 Unicode 字符；边界单测（空格 / emoji / 中文 / 重复标题）；前端导出同步 trim 调整 |
| 提示词 2200 字预算截断目标信息 | 模型仍猜错目标 | 目标块放在焦点块优先位置，目标 ID 优先保留；参考列表可截断；明确目标时删除旧猜测笔记提示；提示词单测断言目标 ID 存在 |
| QA 过滤只在检索后截断或漏掉云端分支 | 结果不足 / 范围外泄露 | 在 `RetrievalFilters` 底层过滤并测试本地 / 云端路径；范围为空不回退；与既有隐私 / 范围过滤叠加测试 |
| 旧前端 / 旧测试不传 `mentions` 或精确字段断言失败 | 兼容性回归 | `mentions` 使用 `#[serde(default)]`；旧请求路径不发送空字段；系统更新 exact-key 测试并明确记录变更；不改变 `ChatConversationSummary` / `start_chat_run` 签名 |
| 云快照 / 旧备份表清单处理不一致 | 旧备份恢复被拒或指纹异常 | 新表不加入 `CORE/SOURCE_REQUIRED_TABLES`；不改变当前 `FINGERPRINT_TABLES`（chat 表既有策略）；补充旧备份恢复测试，禁止降低旧兼容断言 |
| 笔记在发送前被移入回收站 / 删除或重命名 | 发送失败或展示快照过期 | 发送前数据库校验活跃并拒绝失效笔记；标题快照只作展示，提示词 / 动作使用当前数据库标题；历史读回计算 `note_status`；重试同样校验 |
| 编辑器外部更新与内部 emit 循环 | 光标跳动 / 草稿被覆盖 | 外部 props watch 比较序列化值后重建；内部输入仅更新自身状态并 emit；`setDraft` / 清空 / 快捷指令测试覆盖 |
| 真实模型中工具不遵守提示自行改写其他笔记 | 误改参考笔记 | 除提示词约束外增加 `propose_update_note` 目标保护在工具层拦截；动作仍需用户确认，双重保险 |
| 待确认：历史 chip 是否支持点击跳转 | 范围膨胀 | 首期锁定不跳转，只展示与失效提示；如需跳转另立任务并复用 `useNoteNavigation` / 失效提示逻辑 |
| 待确认：`@` 是否应在纯文本粘贴时自动转换 | 误识别风险 | 首期锁定不自动转换；只通过选择器生成结构化 token；避免粘贴文本被当成目标 |
| 待确认：每条消息最多 5 篇笔记是否满足使用 | 多参考场景限制 | 首期锁定 5，提示词与 UI 明确上限；后续若需更多可只调常量并补测试，不影响数据结构 |

---

## 十三、完成定义（DoD 勾选）

- [ ] 迁移 `009` 幂等；`MIGRATIONS` 长度 9 / `current_schema_version()==9`；旧 v8 库升级、旧备份 / 云快照恢复兼容通过；不修改旧迁移与既有表结构。
- [ ] 后端结构化提及校验（数量 / 去重 / Unicode 偏移 / 标题 / 活跃笔记 / 角色）、同事务落库、按消息读回与 `note_status`、默认标题规则全部完成并通过测试。
- [ ] `agent` 明确目标提示与动作保护生效：同知识点目标 A / 较新 B 场景不再误整理 B；参考笔记不可被改写；`整理当前笔记` 无目标被前后端拦截。
- [ ] `qa` 提及限定检索在本地 / 云端过滤链路生效，空结果不回退，既有问答和隐私过滤无回归。
- [ ] 输入框内联 `@` token 编辑器：自动从笔记页带入目标、输入 `@` 搜索选择、IME / 键盘 / 整块删除 / 复制粘贴 / 撤销重做 / 字数限制 / 无障碍 / 快捷指令保留提及均完成。
- [ ] 历史气泡 chip、顶栏整理目标、会话默认标题、动作卡片标题、重试携带提及、失效提及展示与异常偏移回退纯文本全部完成；旧消息无提及兼容。
- [ ] `get_chat_conversation` / `ChatMessage` 契约与前端类型、服务、store、组件、路由更新一致；`npm run test:unit`、`npm run build` 通过。
- [ ] Rust 模块、命令、提示词、工具保护、检索过滤与 Mock 端到端测试完成；`cd src-tauri && cargo test` 通过。
- [ ] 第九章桌面手工验收执行并记录结果 / 未测项；日志 / 错误串无正文、提及标题、提示词、模型原文、API Key；未新增运行时依赖。
- [ ] `docs/学习助手使用说明.md` 与验收记录更新完成，文档描述与实现一致。
