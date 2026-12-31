# 笔记编辑器基础体验增强任务书

> task_9 · v1.0 · 2026-12-28 · P0 已完成（E00–E08，V01–V21、M01–M05 通过） · [验收记录](./docs/笔记编辑器基础体验验收记录-20261228.md)
>
> [编辑器组件](./src/components/notes/MarkdownEditorPanes.vue) · [笔记工作区](./src/components/notes/NoteWorkspace.vue) · [笔记状态](./src/stores/notes.ts) · [Markdown 渲染](./src/utils/markdown.ts)
>
> 依据[软件改进建议与版本路线图](./docs/软件改进建议与版本路线图.md)第 4 节「笔记编辑」与 2026-12-28 改进方向评审整理。本任务书以当前工作区实现为基线，首版交付范围为 P0；P1 记录后续方向，单独排期。
>
> 推进方式：每次只实施一个 WBS 项；完成后勾选对应项、更新文首状态行，并在该项下追加「**Enn 结果：**（日期）…」记录（含验证命令与通过数、未测项）。
>
> [目标与范围](#一目标与范围) · [现状与可复用资产](#二现状与可复用资产) · [核心行为规约](#三核心行为规约) · [接口与默认约定](#四接口与默认约定) · [工程落点](#五工程落点) · [工作分解](#六工作分解wbs) · [测试与验收](#七测试与验收) · [完成定义](#八完成定义) · [后续规划](#九后续规划)

## 一、目标与范围

**用户写笔记时不用离开键盘就能完成常见 Markdown 格式操作；列表自动续行、Tab 缩进、编辑器内查找替换与文章目录随手可用；应用意外退出后可以找回未保存的草稿；长文分屏输入更流畅、两栏滚动按源块对齐。** 本期只改前端编辑器体验，不改保存协议、数据库与后端命令。

| 用户操作 | 本次结果 | 必须保持不变 |
| --- | --- | --- |
| 选中文字按 `Ctrl/Cmd+B/I/E/L`、`1`–`6` | 选区被对应 Markdown 标记包裹或移除，空选区插入占位 | 正文其它内容、选区语义、自动保存 |
| 列表项按 `Enter`、`Tab`、`Shift+Tab` | 自动续下一列表项、缩进 / 反缩进 | 代码块内容、中文输入法组合输入 |
| 按 `Ctrl/Cmd+F` | 编辑区出现查找替换条，可定位、替换当前或全部 | 全局搜索 `Ctrl+K`、`Esc` 关抽屉的既有行为 |
| 打开「目录」 | 浮层列出正文标题，点击跳转编辑或预览位置 | 预览安全规则（`html: false`、外链属性、卡片标签隐藏） |
| 异常退出后重开应用 | 顶部提示恢复或丢弃上次未保存的草稿 | 已保存内容、历史版本、备份不受影响 |
| 长文分屏输入与滚动 | 预览刷新降频但仍及时；两栏按源块对齐 | 位置记忆、制卡撤销、视图恢复 |

**首版约定**

- 交付范围为 P0（E00–E08），纯前端：不新增 npm / Cargo 依赖；不改 Rust、数据库迁移、Tauri 命令、备份格式、检索与历史语义。
- 新能力以 [MarkdownEditorPanes.vue](./src/components/notes/MarkdownEditorPanes.vue) 为主体实现，笔记工作区与资料分屏笔记共用；不改变两处父组件各自的保存方式（笔记 800ms 自动保存、资料草稿独立保存）。
- 必须保留的现有能力：编辑 / 分屏 / 预览三模式、800ms 自动保存与失败重试、切换前落盘（`flushSave`）、每篇笔记光标 / 选区 / 滚动记忆（`workspace.positions`）、制卡与 AI 制卡的插入 / 撤销 / 视图恢复（`restoreEditorView`）、历史版本与回收站、Markdown 导入导出、中文输入法兼容。
- 首版不包含：KaTeX 公式、代码高亮、图片粘贴与附件、任务列表渲染、双向链接、多标签页、编辑器引擎替换（CodeMirror 6 等）、预览→编辑反向滚动同步、查找全量高亮（见第九节 P1）。

## 二、现状与可复用资产

| 位置 | 现状要点（已核对） | 本期相关 |
| --- | --- | --- |
| [MarkdownEditorPanes.vue](./src/components/notes/MarkdownEditorPanes.vue) | `textarea` + 预览双栏，`v-show` 切换模式；`onInput` 发 `update:modelValue`；`rendered = computed(() => renderMarkdown(props.modelValue))` 每次输入同步重渲染（`edit` 模式预览 `v-if` 不渲染）；`textarea @keydown` 直接 `emit('keydown')` 给父级；`onPreviewClick` 拦截 `material://` 链接；暴露 `textarea` / `preview` getter | E02–E07 |
| [NoteWorkspace.vue](./src/components/notes/NoteWorkspace.vue) | `onEditorKeydown` 只处理 `Ctrl/Cmd+S`，`isComposing` 时直接返回；`rememberPosition` / `restorePosition` 按笔记 ID 记入 `workspace.positions`；`onEditorScroll` 按 `scrollTop` 比例同步预览（rAF 去重）；`restoreEditorView` 恢复选区 / 滚动；制卡插入与 `cardUndo` 直接改 `draft.content`；导入 / 历史 / 导出 / 整理前均 `flushSave` | E02、E04–E08 |
| [notes.ts](./src/stores/notes.ts) | `SAVE_DELAY = 800`；`updateTitle` / `updateContent` → `markDirty` → `scheduleSave` → `saveNow`（串行 `saveTask`）；保存成功更新 `note` / `lastSavedAt` / `saveStatus`；`flushSave` 失败阻止切换（`selectPoint`）；`applyRestoredNote`、`reloadSelectedNote`、`deleteCurrentNote`、`clearSelection` | E05 |
| [workspace.ts](./src/stores/workspace.ts) | `positions` Map 保存当前笔记选区与滚动；布局与 `editorMode` 持久化到 `kgn:notes:ui` | E02、E04 |
| [markdown.ts](./src/utils/markdown.ts) | markdown-it `{ html: false, linkify: true, breaks: true }`；外链注入 `target="_blank" rel="noreferrer noopener"`；`hide-review-card-tags` core rule 隐藏顶层段落末尾 `#card` / `#card/cloze`；`renderMarkdown` 被笔记库、复习卡片、材料写回弹窗、AI 引用等十余处复用；`renderStudyMarkdown` 单独用于资料回答 | E04、E06、E07 |
| [MaterialNoteSplit.vue](./src/components/materials/MaterialNoteSplit.vue) | 资料分屏笔记：独立 800ms 防抖与 `flush()`；`onKeydown` 只处理 `Ctrl/Cmd+S`；复用 `MarkdownEditorPanes` 与 `SaveStatusIndicator` | E02–E04、E08 |
| [AppLayout.vue](./src/components/layout/AppLayout.vue)、[NotesView.vue](./src/views/NotesView.vue) | 全局 `Ctrl/Cmd+K` 打开搜索、`Escape` 关搜索；笔记页根节点 `@keydown.esc="workspace.drawer = null"` | E03 协调 |
| 测试资产 | [markdown.test.ts](./src/utils/__tests__/markdown.test.ts)（渲染、卡片标签、安全）；[notes.test.ts](./src/stores/__tests__/notes.test.ts)（保存竞态等，`vi.stubGlobal('window', …)` 含 no-op `localStorage`）；[MaterialNoteSplit.test.ts](./src/components/materials/__tests__/MaterialNoteSplit.test.ts) 与 [NoteWorkspace.organize.test.ts](./src/components/notes/__tests__/NoteWorkspace.organize.test.ts)（`web-node` 假渲染器、mock `@/utils/markdown`）；[webNodeRenderer.ts](./src/test/webNodeRenderer.ts) | 全部 |

## 三、核心行为规约

### 3.1 快捷键与格式命令

通用规则：

- 仅在 textarea 聚焦且未禁用时生效；`event.isComposing` 为真时一律不拦截（沿用现状）；命中后 `event.preventDefault()`；未列出的组合键不拦截。
- 修饰键统一支持 `Ctrl` 或 `Cmd`。
- 命令是「输入文本 + 选区 → 新文本 + 新选区」的纯函数；应用方式见 D13（优先保留原生撤销的最小差异替换，失败回退 `update:modelValue`）。最终都进入 `notes.updateContent` 草稿流与 800ms 自动保存。
- 光标或选区位于围栏代码块（`` ``` `` 或 `~~~` 成对围栏）内时，不执行行内格式、标题、列表续行命令（返回 `null` 走默认行为）。

| 快捷键 | 名称 | 行为 |
| --- | --- | --- |
| `Ctrl/Cmd+B` | 加粗 | 选区紧邻 `**` 或正好包含 `**…**` → 移除标记；否则用 `**` 包裹选区；空选区插入 `****` 并把光标放在中间 |
| `Ctrl/Cmd+I` | 斜体 | 同上，标记为 `*` |
| `Ctrl/Cmd+E` | 行内代码 | 同上，标记为反引号 `` ` ``；选区含换行时不处理 |
| `Ctrl/Cmd+L` | 链接 | 有选区 → `[选区]()` 并把光标放在 `()` 内；无选区 → 插入 `[]()` 并把光标放在 `[]` 内。不使用 `Ctrl/Cmd+K`（保留给全局搜索） |
| `Ctrl/Cmd+1`…`6` | 标题级别 | 对当前行或选区覆盖的每一行应用（选区中的空行跳过；无选区时当前行为空也加前缀）：行首替换为 `#{级别} `；该行已是同级标题则移除前缀变成正文；保留行尾文本 |
| `Tab` | 缩进 | 无跨行选区：在光标 / 选区处插入 2 个空格（有选区则替换选区文字）；跨行选区：对选区覆盖的每一行（空行除外）行首增加 2 个空格并保持选区覆盖这些行 |
| `Shift+Tab` | 反缩进 | 对当前行或选区覆盖的每一行：行首移除最多 2 个空格，或移除 1 个 `\t`；无缩进不处理 |
| `Esc` | — | 查找条打开时关闭查找条并还原焦点（见 3.3）；否则设置「Tab 放行」标志（见 D3），不阻止冒泡 |

### 3.2 列表续行

- 仅在空选区（光标）且当前行是列表项时触发；有选区时 `Enter` 走默认行为。
- 识别行首（允许前导空格缩进）：
  - 无序：`- `、`* `、`+ `；任务列表 `- [ ] `、`- [x] `（按无序处理，续行为未勾选 `- [ ] `）；
  - 有序：任意正整数加 `. ` 或 `) `。
- 当前项内容为空（前缀后只有空白）→ `Enter` 删除该行前缀（退出列表），光标停在行首。
- 内容非空 → `Enter` 在光标处新起一行并插入下一项前缀：无序 / 任务列表沿用原前缀（任务列表固定输出 `- [ ] `）；有序数字 +1 并保持分隔符与缩进；光标置于新前缀之后。
- 示例：`  1. 步骤` 回车 → `  2. `；`- [x] 完成` 回车 → `- [ ] `；`- ` 回车 → 空行。
- 围栏代码块内不触发；中文输入法组合期间的 `Enter` 不拦截。

### 3.3 查找替换

- 入口：编辑区聚焦时按 `Ctrl/Cmd+F` 打开查找条并聚焦查找输入框；再次按 `Ctrl/Cmd+F` 仅重新聚焦。打开时记录编辑器当前选区，关闭时还原。
- 形态：`EditorFindBar.vue` 显示在编辑栏顶部（不遮挡正文首行），含查找输入、上一个、下一个、区分大小写复选框、计数（「第 n 项，共 m 项」或无结果提示）、替换输入、替换、全部替换、关闭按钮。
- 查找规则：纯文本、不支持正则；默认不区分大小写，可勾选区分；匹配按出现顺序、不重叠；空查询不匹配且禁用替换。
- 导航：查询变化或打开时从当前光标之后定位第一处，之后无匹配则从文档开头回绕；`Enter` = 下一个，`Shift+Enter` = 上一个，按钮同效并循环；当前匹配通过 textarea 选区高亮并滚动可见。不提供全量高亮（首版已知限制）。
- 替换：替换当前 → 替换当前匹配并把选区前进到下一处；全部替换 → 一次替换全部并提示「已替换 N 处」。替换只改草稿（`markDirty` → 自动保存），不改保存状态机。
- 计算防抖：查询输入与正文变化时的匹配计算可防抖（建议 100ms），不阻塞输入。
- 关闭：关闭按钮，或查找条 / 编辑区聚焦时按 `Esc` → 焦点与选区还原到打开前状态；查找条内 `Esc` 必须 `stopPropagation()`，不得触发 `NotesView` 的抽屉关闭。
- 生命周期：切换笔记或编辑器被禁用时关闭查找条并清空查询；正文被外部操作修改（替换、制卡、历史恢复、导入）后重新计算匹配，不抛出越界错误。

### 3.4 大纲（文章目录）

- 提取：`extractMarkdownOutline(source)` 用 Markdown-it 解析（与预览同一规则），按出现顺序返回 `{ level, text, line }`；包含 ATX 与 Setext 标题；忽略围栏代码块与行内代码中的 `#`；`text` 为去掉行内标记后的纯文本。
- 入口：`MarkdownEditorPanes` 内「目录」按钮（编辑 / 分屏 / 预览均可用），点击展开浮动面板；面板列出标题、按级别缩进、过长截断；空文档显示「暂无标题」。
- 点击项：
  - 编辑 / 分屏：光标移到目标标题行首并聚焦 textarea、滚动使该行可见；分屏时预览由滚动同步跟随（3.7）。
  - 预览：滚动预览容器使对应标题元素位于顶部。
- 打开 / 关闭：面板可保持打开以便连续跳转；`Esc` 或点击面板外关闭并把焦点还给编辑器或触发按钮；切换笔记时关闭并重置。
- 刷新：正文变化后随预览防抖（3.6）重算。
- 无障碍：触发按钮带 `aria-expanded`，面板项为 `button`，具备可读 `aria-label`。

### 3.5 崩溃草稿恢复

- 目的：应用崩溃、断电或强制结束后，重开可找回最后一次自动保存窗口内的输入；不改变正常保存链路。
- 镜像数据（`localStorage` 单槽，键 `kgn:notes:draft-mirror`）：

```json
{ "version": 1, "pointId": "kp-1", "noteId": "note-1", "title": "…", "content": "…", "ts": 1766900000000 }
```

  `noteId` 可为 `null`（新笔记尚未保存时）。
- 写入：`updateTitle` / `updateContent` 后节流写入（建议 400ms 常量）；`pagehide` / `visibilitychange`（hidden）尽力同步写入。所有 `localStorage` 访问 try/catch，失败（配额、禁用）静默，不影响编辑保存。
- 清理：`saveNow` 成功且草稿与已保存内容一致、`deleteCurrentNote` 成功、`applyRestoredNote`、`clearSelection`、`reloadSelectedNote` 加载成功、用户丢弃、用户继续编辑（见下）时清除镜像。
- 检测提示：`loadNote` 成功（`saveStatus = 'saved'`）后读取镜像；仅当 `mirror.pointId === selectedPointId` 且 `mirror.noteId === (note.value?.id ?? null)` 时参与判断；若标题与正文都和当前一致 → 直接清除不提示；否则 store 暴露 `recoveryDraft`，`NoteWorkspace` 顶部用 `workspace-banner` 显示「检测到未保存的草稿 · {时间}」与「恢复草稿」「丢弃」。
- 用户动作：
  - 恢复：把镜像的标题 / 正文写入 `draft` → 清除镜像 → `markDirty()` 进入自动保存（保存成功后照常清理）。
  - 丢弃：只清除镜像，编辑器内容不变。
  - 未选择前直接继续编辑（`saveStatus` 变 `dirty`）：隐藏横幅并清除旧镜像，以当前编辑为准。
- 约束：镜像只在本机 `localStorage`，不写日志、不上传、不进入备份 / 历史 / RAG；损坏、缺字段或版本不符的镜像视为无镜像并尝试删除。

### 3.6 预览渲染降频

- 现状：`split` 模式下每次输入都同步执行 `renderMarkdown(modelValue)` 并 `v-html` 重绘；`edit` 模式预览 `v-if` 不渲染，`preview` 模式正文不变。
- 改动：编辑器预览改为防抖渲染（建议 `PREVIEW_RENDER_DELAY = 150`ms）；初次进入 `split` / `preview`、切换笔记与模式切换时立即渲染；连续输入结束后在延迟内刷新到最新。
- 要求：最终 HTML 与 `renderMarkdown` 对同一文本的输出一致（卡片标签隐藏、外链属性、换行规则）；不影响 `renderStudyMarkdown` 与其它调用点。
- 先测基线再改：E00 记录 50k / 100k 字符文档 `renderMarkdown` 单次耗时与连续输入渲染次数；E06 完成后同条件复测并写入验收记录。

### 3.7 分屏滚动同步（锚点）

- 现状：`onEditorScroll` 以 `scrollTop / (scrollHeight - clientHeight)` 比例映射预览；代码块、表格、图片与源行高度不成比例时错位。
- 改动：
  - 编辑器预览的块级元素输出 `data-source-line="<起始源行>"`（0-based，取自 markdown-it token 的 `map`）；只改编辑器专用预览渲染器，其它 `renderMarkdown` 调用点输出不变。
  - 编辑区顶部可见源行 ≈ `floor(scrollTop / lineHeight)`（`lineHeight` 取 textarea 计算样式，无法获取时回退比例算法）。
  - 收集预览中 `[data-source-line]` 元素的（源行，元素顶部相对预览滚动容器偏移）锚点表，按源行排序；顶部可见源行在相邻锚点之间线性插值得到预览 `scrollTop`，两端钳制；无锚点回退现有比例算法。
  - 仅 `split` 模式生效；沿用 rAF 去重与 `watch(editorMode)` 切到 split 时同步一次；不新增预览→编辑反向同步（P1）。
  - 纯函数 `computeAnchorScrollTop` 放在 `src/utils/scrollSync.ts` 便于单测。
- `rememberPosition` / `restorePosition` 对预览滚动位置的恢复保持有效。

### 3.8 与既有能力的交互边界

| 场景 | 要求 |
| --- | --- |
| 制卡模板、选区制卡、AI 制卡应用后 | 仍经既有 `notes.updateContent` 与 `restoreEditorView` 流程；查找条若打开则重算匹配，大纲刷新，滚动同步不错乱 |
| 历史版本恢复（`applyRestoredNote`） | 清镜像；查找条关闭或重算；大纲刷新 |
| 导入 Markdown（`onImported` → `reloadSelectedNote`） | 清镜像；位置记忆与草稿恢复正常 |
| 切换笔记 / 知识点 | 先 `flushSave`（现状不变）；关闭查找条与目录面板；按新目标检测镜像 |
| 保存失败（`saveStatus = 'error'`） | 镜像保留；编辑命令与查找替换不受影响；重试保存成功后再清镜像 |
| 专注模式、窄屏、上下分屏 | 查找条与目录浮层不遮挡、可用；滚动同步仍生效 |
| 资料分屏笔记（`MaterialNoteSplit`） | 共用快捷键、查找替换、大纲；草稿保存方式不变；切换资料时关闭查找条与目录面板 |

## 四、接口与默认约定

### 4.1 默认约定（E00 冻结，实施中不得静默变更）

- **D1 纯前端**：不新增 npm / Cargo 依赖；不改 Rust、数据库、Tauri 命令、备份格式、RAG 与历史语义。
- **D2 快捷键边界**：`Ctrl/Cmd+S` 保存、`Ctrl/Cmd+K` 全局搜索保持原样；编辑器内使用 `B / I / E / L`（链接）、`1`–`6`、`Enter`、`Tab`、`Shift+Tab`、`Ctrl/Cmd+F`、`Esc`。
- **D3 Tab 与无障碍**：编辑器内 `Tab` 缩进；按 `Esc` 后下一次 `Tab` 不拦截（焦点可移出），继续输入、点击或其他按键后恢复拦截。查找条打开时 `Esc` 优先关闭查找条。
- **D4 数据流**：所有编辑命令经现有 `updateContent` 草稿流与 800ms 自动保存；不直接调用 `notesApi`，不改变 `saveStatus` 状态机与串行保存。
- **D5 换行与偏移**：纯函数按 `\n` 行分隔处理，不主动改写原有换行风格；选区偏移使用 JS 字符串 UTF-16 索引（与 textarea `selectionStart/End` 一致）。
- **D6 查找**：纯文本、无正则、无重叠、默认不区分大小写；只高亮当前匹配（selection），不做全量高亮；计算防抖 ≈ 100ms。
- **D7 大纲**：标题来自 Markdown-it 解析结果，与预览顺序一致；不修改 `renderMarkdown` 的既有输出（大纲通过 token 解析 + 预览标题元素按序对应实现）。
- **D8 渲染边界**：`renderMarkdown`、`renderStudyMarkdown` 的既有输出与安全配置不变；新增编辑器专用渲染 `renderPreviewMarkdown` 走独立模块（`src/utils/markdownPreview.ts`），共享的卡片标签隐藏规则抽到独立规则模块，避免破坏 3 处既有 `vi.mock('@/utils/markdown')` 测试桩（`MaterialNoteSplit.test.ts`、`NoteWorkspace.organize.test.ts`、`MaterialWriteDialog.test.ts`）。
- **D9 草稿镜像**：只存本机 `localStorage` 单槽；不写日志、不上传、不进入备份 / 历史 / RAG；读写失败静默；检测提示仅匹配当前知识点与笔记（`noteId` 同为 `null` 也匹配）。
- **D10 降频**：`PREVIEW_RENDER_DELAY = 150`ms；切模式、切笔记首次渲染立即执行；延迟在 150ms 内刷新到最新内容。
- **D11 滚动同步**：仅 `split` 模式、仅编辑→预览方向；锚点缺失回退比例算法。
- **D12 测试**：全部离线 / Mock；不连接真实数据库、系统凭据或写入真实 API Key；不修改既有测试的语义，只做必要桩更新并保持通过。
- **D13 命令写回**：编辑命令结果先算最小差异区间（新旧文本最长公共前后缀）；浏览器支持时在该区间用 `execCommand('insertText')` 触发原生 `input` 以保留原生撤销栈，失败或环境不支持时回退直接 `emit('update:modelValue')`；两种路径最终文本、选区与保存行为一致。不实现自定义撤销栈。
- **D14 兼容测试环境**：组件内的 DOM API（`setSelectionRange`、`querySelectorAll`、`getComputedStyle` 等）需判空防御，兼容 `web-node` 假渲染器（参考现有 `onPreviewClick` 的写法）。

### 4.2 纯函数接口（建议签名，语义一致即可）

```ts
// src/utils/markdownEditing.ts
export interface TextEditResult {
  content: string
  selectionStart: number
  selectionEnd: number
}
export function toggleBold(source: string, start: number, end: number): TextEditResult | null
export function toggleItalic(source: string, start: number, end: number): TextEditResult | null
export function toggleInlineCode(source: string, start: number, end: number): TextEditResult | null
export function insertLink(source: string, start: number, end: number): TextEditResult | null
export function toggleHeading(source: string, start: number, end: number, level: 1 | 2 | 3 | 4 | 5 | 6): TextEditResult | null
export function continueListOnEnter(source: string, start: number, end: number): TextEditResult | null
export function indentSelection(source: string, start: number, end: number, outdent: boolean): TextEditResult | null
export function isInsideFencedCode(source: string, offset: number): boolean
```

返回 `null` 表示不处理、走浏览器默认行为。

```ts
// src/utils/findReplace.ts
export interface FindMatch { start: number; end: number }
export function findMatches(source: string, query: string, caseSensitive: boolean): FindMatch[]
export function replaceAllMatches(
  source: string, query: string, replacement: string, caseSensitive: boolean,
): { content: string; count: number }
```

```ts
// src/utils/markdownOutline.ts
export interface OutlineItem { level: 1 | 2 | 3 | 4 | 5 | 6; text: string; line: number }
export function extractMarkdownOutline(source: string): OutlineItem[]
```

```ts
// src/utils/markdownPreview.ts
export function renderPreviewMarkdown(source: string): string
```

```ts
// src/utils/draftMirror.ts
export interface DraftMirror {
  version: 1
  pointId: string
  noteId: string | null
  title: string
  content: string
  ts: number
}
export const DRAFT_MIRROR_KEY = 'kgn:notes:draft-mirror'
export function readDraftMirror(): DraftMirror | null
export function writeDraftMirror(value: DraftMirror): void
export function clearDraftMirror(): void
```

```ts
// src/utils/scrollSync.ts
export interface PreviewAnchor { line: number; top: number }
export function computeAnchorScrollTop(input: {
  anchors: PreviewAnchor[]
  topLine: number
  editorScrollTop: number
  editorMaxScroll: number
  previewMaxScroll: number
}): number
```

`src/stores/notes.ts` 新增：

```ts
recoveryDraft: Ref<{ title: string; content: string; ts: number } | null>
restoreRecoveryDraft(): void
discardRecoveryDraft(): void
```

组件：

- `MarkdownEditorPanes.vue` 新增暴露方法 `openFind(): void`、`closeFind(): void`（供父级在切换笔记时调用）；现有 props / emits 保持向后兼容。
- 新增 `src/components/notes/EditorFindBar.vue`、`src/components/notes/EditorOutlinePanel.vue`。

## 五、工程落点

| 模块 | 实施内容 |
| --- | --- |
| 新增 `src/utils/markdownEditing.ts` | 格式命令、列表续行、缩进 / 反缩进、围栏检测 |
| 新增 `src/utils/findReplace.ts` | 匹配与全部替换纯函数（可并入 `markdownEditing.ts`） |
| 新增 `src/utils/markdownOutline.ts` | 大纲提取（自建 Markdown-it 实例，不依赖 `@/utils/markdown`） |
| 新增 `src/utils/markdownPreview.ts` | 编辑器预览渲染（`data-source-line`，沿用原配置与卡片标签隐藏规则） |
| 新增 `src/utils/draftMirror.ts` | localStorage 草稿镜像读写与清理 |
| 新增 `src/utils/scrollSync.ts` | 锚点映射纯函数 |
| 新增 `src/components/notes/EditorFindBar.vue`、`EditorOutlinePanel.vue` | 查找替换条、目录浮层 UI |
| [MarkdownEditorPanes.vue](./src/components/notes/MarkdownEditorPanes.vue) | 内建编辑命令 keydown（`Ctrl/Cmd+S` 仍透传父级）、查找条与目录浮层集成、预览防抖 + `renderPreviewMarkdown`、暴露 `openFind` / `closeFind`、兼容假渲染器 |
| [NoteWorkspace.vue](./src/components/notes/NoteWorkspace.vue) | 切换笔记关闭查找 / 目录；草稿恢复横幅与操作；`onEditorScroll` 改锚点映射；保留 `onEditorKeydown` 的 Ctrl+S、`restoreEditorView`、位置记忆、制卡撤销 |
| [MaterialNoteSplit.vue](./src/components/materials/MaterialNoteSplit.vue) | 复用新能力；切换资料时关闭查找 / 目录；回归 Ctrl+S 与草稿保存 |
| [notes.ts](./src/stores/notes.ts) | 镜像节流写入 / 清理、`recoveryDraft`、`restoreRecoveryDraft`、`discardRecoveryDraft` |
| [markdown.ts](./src/utils/markdown.ts) | 尽量不改；若抽共享规则仅做等价重构，现有导出与输出保持不变 |

## 六、工作分解（WBS）

> 人日为估算；每次只推进一个 WBS 项。完成后勾选对应项、更新文首状态行，并在该项下追加「**Enn 结果：**（日期）…」。

### P0 编辑基础体验（6.5 人日）

- [x] **E00 现状确认与基线记录（0.5）**：核对现有快捷键、保存链路、位置记忆、滚动同步、`renderMarkdown` 调用点与测试桩；记录当前 `npm run test:unit` / `npm run build` 结果；记录长文基线（50k / 100k 字符 `renderMarkdown` 单次耗时 3 次中位数；split 连续输入 20 次的渲染总耗时）；冻结 D1–D14 与 3.8 交互边界。验收：基线、通过数与约定记录到本任务书或 `docs/E0-编辑器基础体验约定与基线记录.md`。

  **E00 结果：**（2026-12-28）现状核对与基线记录已写入 [docs/E0-编辑器基础体验约定与基线记录.md](./docs/E0-编辑器基础体验约定与基线记录.md)。核对结论：编辑区（`MarkdownEditorPanes.vue:57-68`）不拦截按键，`NoteWorkspace.vue:185-191` 与 `MaterialNoteSplit.vue:83-89` 仅处理 `Ctrl/Cmd+S`（`isComposing` 先返回），全局仅 `AppLayout.vue:24-38` 的 `Ctrl/Cmd+K` 与搜索打开时的 `Escape`，`NotesView.vue:155` 的 `@keydown.esc` 关抽屉，`Ctrl/Cmd+L` 当前空闲；`notes.ts` 保存链路为 `updateTitle/updateContent`（`:370-380`）→ `markDirty`（`:382-387`）→ `scheduleSave`（`:389-398`，800ms）→ `saveNow`（`:401-460`），`clearSelection`（`:518-532`）为 store 内部函数、未在 `return`（`:616-672`）中导出，E05 改为在 store 内部清镜像；`workspace.positions`（`workspace.ts:73`）仅存内存，`onEditorScroll`（`NoteWorkspace.vue:193-212`）为 split 下 rAF 去重比例映射；`renderMarkdown` 共 8 个生产文件 15 处调用，`renderStudyMarkdown` 3 个文件 4 处；3 处 `vi.mock('@/utils/markdown')`（`MaterialNoteSplit.test.ts:15`、`MaterialWriteDialog.test.ts:42`、`NoteWorkspace.organize.test.ts:50`）只提供 `renderMarkdown`，`markdown.test.ts:8` 断言 `<h1>标题</h1>`。改动前基线：`npm run test:unit` 74 文件 / 637 测试通过（12.80s），`npm run build` 通过（仅既有 >500 kB 分包提示）。长文基线（Node v24.11.1，2 次预热后，不含 DOM 与布局）：50k 字符单次 3 次中位数 11.64 ms、连续 20 次渲染中位数 182.24 ms；100k 字符单次中位数 23.14 ms、连续 20 次中位数 440.28 ms。D1–D14 与 3.8 交互边界全部确认冻结，无变更；E0 文档补充了 D9 的 `clearSelection` 内部清理口径与 D2 的 `Ctrl/Cmd+L` 现状。

- [x] **E01 编辑命令纯函数（1.0）**：实现 `markdownEditing.ts`（加粗 / 斜体 / 行内代码 / 链接 / 标题切换、列表续行、缩进 / 反缩进、围栏检测）；返回 `{ content, selectionStart, selectionEnd }` 或 `null`；不依赖 DOM。验收：V01–V04 的纯函数用例通过。

  **E01 结果：**（2026-12-28）新增 [src/utils/markdownEditing.ts](./src/utils/markdownEditing.ts)：无 import、不依赖 DOM、不修改入参；导出 `TextEditResult`、`toggleInlineMark` / `toggleBold` / `toggleItalic` / `toggleInlineCode`、`insertLink`、`toggleHeading`、`continueListOnEnter`、`indentSelection`、`isInsideFencedCode`，签名与 4.2 一致（`toggleHeading` 运行时校验 `level` 为 1–6 整数，非法返回 `null`）。行为要点：围栏检测含开闭围栏行、支持反引号与波浪线围栏、0–3 前导空格、4+ 围栏长度不可被更短围栏关闭、未闭合延伸至文末、行内代码 info 含反引号不算围栏；斜体按两侧星号连串奇偶区分 `**加粗**` 与 `***…***`；任务列表续行固定输出 `- [ ] ` 并保留缩进，有序列表保留分隔符与缩进且数字 +1，空项回车删除整行前缀退出列表；缩进单位 2 空格，跨行缩进跳过空行，反缩进移除 1 个 `\t` 或最多 2 个空格；非法范围 / 级别返回 `null`。新增 [src/utils/__tests__/markdownEditing.test.ts](./src/utils/__tests__/markdownEditing.test.ts)（6 组、40 个 `it`，默认 node 环境），覆盖 V01–V04 的纯函数部分（含中文与 emoji UTF-16 偏移、多行与空行、围栏内外恢复、`#tag` / `#######`、非法范围）：定向 `npx vitest run src/utils/__tests__/markdownEditing.test.ts` 40/40 通过；全量 `npm run test:unit` 75 文件 / 677 测试通过，`npm run build` 通过（仅既有 >500 kB 分包提示）。备注：V01–V04 中的键盘接入、IME 组合、`Esc` 后 `Tab` 放行、原生命中撤销与 800ms 自动保存联动属 E02，本次未勾选 7.2 的 V01–V04；未新增依赖，未改 Rust。

- [x] **E02 快捷键、列表续行与缩进接入（0.5）**：`MarkdownEditorPanes.vue` 内处理 E01 对应按键（`preventDefault` → D13 写回 → 恢复选区），`Ctrl/Cmd+S` 继续透传父级；`isComposing` 不拦截；`Esc` 后 `Tab` 放行（D3）；笔记工作区与资料分屏同时生效。验收：V01–V05。

  **E02 结果：**（2026-12-28）在 [MarkdownEditorPanes.vue](./src/components/notes/MarkdownEditorPanes.vue) 接入 `onTextareaKeydown`：`Ctrl/Cmd+B/I/E/L`、`Ctrl/Cmd+1`–`6`（均要求无 `Alt` / `Shift`）、无修饰键且空选区的列表 `Enter` 续行、`Tab` / `Shift+Tab`（无 `Ctrl/Cmd/Alt`）缩进 / 反缩进；纯函数返回 `null`（围栏内、含换行行内代码选区、非空选区回车、非列表行等）时不 `preventDefault`、走浏览器默认行为；Tab 在代码块内仍可缩进。D3 通过内部 `tabPassArmed` 实现：Esc 仅置标志、不 `preventDefault`、不 `stopPropagation`（原生 Esc 仍冒泡到 `NotesView` 关抽屉），下一次 Tab 放行一次并重置；其它按键、`input`、点击或失焦均重置标志。D13 `applyEditResult`：先在 `markdownEditing.ts` 新增的 `computeMinimalDiff`（避开 UTF-16 代理项对中间切分）上算出 `[start, end)` 与 `inserted`，设选区到最小差异区间后用 `document.execCommand('insertText', false, diff.inserted)` 写回，期间以 `applyingCommand` 抑制同步原生 `input` 的重复 emit，确认 `el.value` 与目标一致后恢复目标 `selectionStart/End` 并仅 emit 一次 `update:modelValue`；`execCommand` 不存在 / `setSelectionRange` 非函数 / 抛错 / 返回非 true / 写回值不符时回退为直接同步 `el.value` + `setSelectionRange` 再 emit 一次。所有 DOM API 均 `typeof` 判空（D14）。`keydown` 事件始终透传给父级（`emit('keydown', event)`），`NoteWorkspace` 与 `MaterialNoteSplit` 的 `Ctrl/Cmd+S` 保存逻辑未改，`Ctrl/Cmd+K` 不拦截也不阻止冒泡，`isComposing` 与 `disabled` 时不拦截任何快捷键。资料分屏 `MaterialNoteSplit` 复用 `MarkdownEditorPanes`，无需改动即共享快捷键、列表与缩进；`NoteWorkspace.vue`、`MaterialNoteSplit.vue`、`notes.ts` 均未修改。测试辅助 `src/test/webNodeRenderer.ts` 的 `FakeNode` 新增 `style` 字段（含 `cloneNode` 浅拷贝，纯新增兼容），使 `v-show` 在 `web-node` 假渲染器下可挂载。验证：`markdownEditing.test.ts` 增加 2 项 `computeMinimalDiff` 用例（现 42 项全过）；新增 [MarkdownEditorPanes.test.ts](./src/components/notes/__tests__/MarkdownEditorPanes.test.ts) 31 项（`web-node` + 假渲染器）覆盖 V01–V04、V05 中 E02 范围项、D13 两条路径与异常回退、D14 缺方法防御、`notes.updateContent` 脏状态与 800ms 自动保存联动、资料分屏共享及 800ms / Ctrl+S 保存。全量 `npm run test:unit` 76 文件 / 710 测试通过（10.77s），`npm run build` 通过（仅既有 >500 kB 分包提示）。已勾选 7.2 的 V01–V04；V05 因资料分屏「查找 / 大纲」属 E03/E04 暂不勾选。未测项：WebView2 实机的 `execCommand` 原生撤销（`Ctrl+Z`）、真实输入法组合与 `Ctrl/Cmd+L` 是否被 WebView2 占用留待 E08 / M01 手测（若被占用按 D2 改 `Ctrl/Cmd+Shift+L`）；未新增依赖，未改 Rust。

- [x] **E03 查找替换（1.0）**：新增 `findReplace.ts`、`EditorFindBar.vue`；`MarkdownEditorPanes` 集成 `Ctrl/Cmd+F` 打开、导航、计数、区分大小写、替换当前 / 全部、`Esc` 关闭还原焦点且不触发抽屉、切换笔记关闭。验收：V06–V09。

  **E03 结果：**（2026-12-28）新增 [src/utils/findReplace.ts](./src/utils/findReplace.ts)（纯文本、不重叠、默认不区分大小写、UTF-16 索引；空查询返回空数组；全部替换用切片拼接保证 `$&` 等按字面插入并返回 `{ content, count }`）与 [EditorFindBar.vue](./src/components/notes/EditorFindBar.vue)（查找 / 替换输入、上一个 / 下一个、区分大小写、计数「第 n 项，共 m 项」/「无匹配结果」/「共 0 项」、替换当前 / 全部替换、「已替换 N 处」提示、关闭按钮；Enter / Shift+Enter 导航、替换框 Enter 替换当前，IME 组合键不触发；Esc 一律 stopPropagation，非组合态才关闭）。在 [MarkdownEditorPanes.vue](./src/components/notes/MarkdownEditorPanes.vue) 集成：编辑区聚焦时 `Ctrl/Cmd+F` 打开并聚焦查找框、打开时记录选区、再次 Ctrl+F 仅重聚焦；首次打开或查询变化从当前选区末尾定位首个匹配（无则回绕开头），导航循环且只通过 textarea 选区高亮当前匹配并滚动可见（按 lineHeight 计算行位置、尽量保持当前视口，失败回退比例滚动），不抢查找框焦点；100ms 防抖计算；替换复用 E02 `applyEditResult`（D13 最小差异 `execCommand` + 回退、单次 emit），进入既有草稿与 800ms 自动保存链路，不改 `notes.ts` 保存状态机；查找条 / 编辑区 Esc 关闭并还原打开前焦点与选区、阻止冒泡（不触发抽屉关闭）且不设置 Tab 放行标志；正文变化 100ms 后重算并收敛索引、对越界选区钳制而不移动正常光标、不抢焦点；`disabled` 变 true 时静默关闭；组件暴露 `openFind` / `closeFind`。`NoteWorkspace.vue` 在笔记切换时调用 `closeFind(false)`，`MaterialNoteSplit.vue` 复用编辑器并在切换资料时关闭查找条；`webNodeRenderer.ts` 的 `FakeNode` 补充 `focus` / `focusCalls`（纯新增）。测试：新增 `findReplace.test.ts` 5 项、`EditorFindBar.test.ts` 5 项，`MarkdownEditorPanes.test.ts` 增加 8 项（现 39 项）覆盖 V06–V09、IME 与抽屉边界、`notes` 脏状态与 800ms 自动保存及资料分屏查找替换 / 切换关闭。定向测试与全量 `npm run test:unit`（78 文件 / 728 测试通过）及 `npm run build` 均通过（仅既有 >500 kB 分包提示）。已勾选 7.2 的 V06–V09；V05 待 E04 补齐资料分屏大纲后勾选；WebView2 实机中文输入法与长文查找体验留待 M02 手测。未新增依赖，未改 Rust。

- [x] **E04 大纲与标题跳转（1.0）**：新增 `markdownOutline.ts`、`EditorOutlinePanel.vue`；`MarkdownEditorPanes` 集成「目录」按钮与浮层；编辑 / 分屏跳光标、预览滚动到标题；随正文防抖刷新；切换笔记复位；其它 `renderMarkdown` 调用方输出不变。验收：V10–V12。

  **E04 结果：**（2026-12-28）新增 [src/utils/markdownOutline.ts](./src/utils/markdownOutline.ts)：自建独立 `MarkdownIt({ html: false, linkify: true, breaks: true, typographer: false })` 实例（不导入 `@/utils/markdown`），从 token 流提取 `{ level, text, line }`（ATX 1–6 与 Setext，`line` 取 `map[0]` 即标题首行 0-based 行号，Setext 不取到下划线；围栏 / 缩进代码 / 行内代码中的 `#` 天然不进入 `heading_open`；`text` 递归拼接 `text` / `code_inline` / `image` alt 纯文本与换行空格，去掉格式与链接标记并折叠空白，与 `html:false` 下预览可见文本一致）。新增 [EditorOutlinePanel.vue](./src/components/notes/EditorOutlinePanel.vue)：`role="region"` + `aria-label="文章目录"`，头部标题与「关闭目录」按钮，列表项为 `type="button"` 并带 `跳转到标题：…` 的 `aria-label` / `title`，按 `(level-1)*12+12px` 左缩进、CSS 省略截断，空列表显示「暂无标题」；Esc 一律 stopPropagation，非输入法组合态才 preventDefault 并 emit `close`；根节点用 `shallowRef` 避免响应式代理破坏原生节点身份比较。在 [MarkdownEditorPanes.vue](./src/components/notes/MarkdownEditorPanes.vue) 外层增加 `editor-shell`（保留内部 `.note-panes` 与全部 pane 类名）：顶部 28px 工具条放「目录」按钮（`aria-expanded`、`aria-label="目录"`，编辑 / 分屏 / 预览均可用，`disabled` 禁用），浮层绝对定位右上不遮挡正文首行与查找条。打开时立即按 `modelValue` 提取；正文变化 150ms 防抖重算；`closeOutline` 清空定时器、移除 `document` mousedown 监听并重置列表，暴露 `openOutline` / `closeOutline`。点击项：编辑 / 分屏计算目标行首偏移 → 聚焦 textarea、`setSelectionRange` 光标落行首并按 E03 行高滚动到可视区（不改正文）；预览通过 `preview.querySelectorAll('h1, h2, h3, h4, h5, h6')[index]` 按 D7 顺序映射，结合 `getBoundingClientRect` 与 `scrollTop` 滚动预览容器到该标题（回退 `offsetTop`，DOM API 判空防御 D14）；点击项后保持面板打开可连续跳转。关闭：面板或编辑区 Esc（`stopPropagation`、还原焦点到编辑器或触发按钮且不设置 Tab 放行；查找条同时打开时 Esc 优先只关查找条）、点击外部 mousedown（用 `toRaw` 做节点包含判断，内部与触发按钮点击不误关，外部点击让焦点自然落到目标）、关闭按钮、`disabled` 与切换笔记 / 资料。切笔记在 `NoteWorkspace.vue` 笔记 ID 监听中调用 `closeOutline(false)`，切资料在 `MaterialNoteSplit.vue` `materialId` 监听中调用。未改动 `markdown.ts` 与 `renderMarkdown` 输出。测试：新增 `markdownOutline.test.ts` 6 项（含 `renderMarkdown('# 标题')` 精确输出断言）、`EditorOutlinePanel.test.ts` 4 项，`MarkdownEditorPanes.test.ts` 增加 6 项（现 45 项，覆盖三模式开关、编辑/分屏/预览跳转、Esc 优先级与 Tab 放行边界、内外点击、150ms 防抖、禁用关闭、`closeOutline` 复位及资料分屏跳转 / 800ms 保存 / 切资料关闭复位）。全量 `npm run test:unit`（80 文件 / 744 测试通过，含 `markdown.test.ts`、`MaterialNoteSplit.test.ts`、`MaterialWriteDialog.test.ts`、`NoteWorkspace.organize.test.ts` 等全部既有渲染调用方测试）与 `npm run build` 均通过（仅既有 >500 kB 分包提示）。已勾选 7.2 的 V05（资料分屏大纲补齐）、V10–V12；WebView2 实机三种模式跳转与切笔记复位手测留待 M03。未新增依赖，未改 Rust。

- [x] **E05 崩溃草稿恢复（0.5）**：新增 `draftMirror.ts`；`notes.ts` 接入节流写入、清理时机与 `recoveryDraft` / `restoreRecoveryDraft` / `discardRecoveryDraft`；`NoteWorkspace` 顶部恢复横幅。验收：V13–V15。

  **E05 结果：**（2026-12-28）新增 [src/utils/draftMirror.ts](./src/utils/draftMirror.ts)：固定键 `kgn:notes:draft-mirror`（`version: 1`、`pointId`、`noteId`（可 `null`）、`title`、`content`、`ts`），导出 `DraftMirror` / `DRAFT_MIRROR_KEY` / `readDraftMirror` / `writeDraftMirror` / `clearDraftMirror`；读写删与 `window.localStorage` 取值全部 try/catch 静默，损坏 JSON / 非对象 / 缺字段 / 版本或 `ts` 非有限数值不符时视为无镜像并尝试删除，内容不写入日志与错误文案。在 [notes.ts](./src/stores/notes.ts) 接入：新增 `MIRROR_WRITE_DELAY = 400`，`markDirty` 在 800ms 自动保存之外排 400ms 节流写镜像（窗口内多次编辑共用定时器、到点写最新草稿；`pagehide` 与 `visibilitychange`（`document.visibilityState === 'hidden'`）在草稿与已保存不一致时立即兜底写入；`onScopeDispose` 仅清定时器与监听不清镜像）；草稿回到与已保存内容一致时不写并清旧槽。清理时机覆盖 `saveNow` 成功且标题与正文均等于 `saved`、删除成功、`applyRestoredNote`、内部 `clearSelection`、`reloadSelectedNote`（`loadNote` 传 `{ clearMirror: true }` 直接清不提示）、用户丢弃及横幅期间用户继续编辑（`watch(saveStatus, { flush: 'sync' })` 检测进入 `dirty` 即隐藏横幅并清镜像，避免把旧镜像正文写回定时器）。`loadNote` 开始即清上一条提示与镜像定时器，成功（含无落盘笔记的 `noteId: null` 分支）后检测镜像：仅 `pointId` 与 `noteId` 均匹配才比较内容，与当前草稿完全一致静默清除不提示，否则设置 `recoveryDraft = { title, content, ts }`，不匹配镜像保留原槽不提示。新增并导出 `restoreRecoveryDraft`（先清横幅与镜像，再覆盖草稿标题正文并 `markDirty` 进入既有 800ms 自动保存）、`discardRecoveryDraft`（仅清镜像与横幅不动草稿），`reloadSelectedNote` 增加可选 `noteId` 参数（兼容原有 0 参调用与外部传 `note_id` 调用），`notes` 既有保存状态机、`flushSave` 与 800ms 自动保存语义未改。在 [NoteWorkspace.vue](./src/components/notes/NoteWorkspace.vue) 顶部错误横幅前新增 `workspace-banner workspace-banner--recovery`（`role="status"`），显示「检测到未保存的草稿 · {formatDateTime(ts)}」与「恢复草稿」「丢弃」按钮。测试：新增 `draftMirror.test.ts` 4 项，`notes.test.ts` 增加 10 项（现 19 项，覆盖 V13–V15 全部自动场景，含 `noteId: null`、节流字段、保存失败保留与重试清除、恢复/丢弃/继续编辑、四种主动清理、`pagehide`/`visibilitychange` 兜底、localStorage 抛错与日志泄露检查），新增 `NoteWorkspace.recovery.test.ts` 1 项横幅渲染与按钮测试。全量 `npm run test:unit`（82 文件 / 759 测试通过）与 `npm run build`（含 `vue-tsc` 严格检查）均通过（仅既有 >500 kB 分包提示）。已勾选 7.2 的 V13–V15；WebView2 实机强杀进程重启找回与正常关闭不提示手测留待 M04。未新增依赖，未改 Rust，镜像未进入备份 / 历史 / RAG。

- [x] **E06 预览渲染降频（0.5）**：`MarkdownEditorPanes` 预览改为防抖渲染（`PREVIEW_RENDER_DELAY = 150`），切模式 / 切笔记立即渲染；按 E00 同条件复测并记录。验收：V16–V17。

  **E06 结果：**（2026-12-28）按 D8 新建 [src/utils/markdownRules.ts](./src/utils/markdownRules.ts) 抽取共享基础配置（`html:false, linkify:true, breaks:true, typographer:false`）、外链 `target="_blank" rel="noreferrer noopener"` 与 `hide-review-card-tags` core rule 及 `createMarkdownInstance()`；[markdown.ts](./src/utils/markdown.ts) 改为 `createMarkdownInstance()`，`renderMarkdown` 与 `renderStudyMarkdown` 配置、安全语义与输出 HTML 均未变（`markdown.test.ts` 与 3 处仅 mock `renderMarkdown` 的测试文件全部原样通过，无需补桩）。在 [MarkdownEditorPanes.vue](./src/components/notes/MarkdownEditorPanes.vue) 将同步 `computed` 改为 `PREVIEW_RENDER_DELAY = 150` 的 `setTimeout` 防抖 `rendered` ref（使用 `renderPreviewMarkdown`）：初始挂载非 `edit` 立即渲染；`edit` 模式输入不渲染也不排定时器；`split` 下由编辑器输入 / 编辑命令写回的变更重排 150ms 防抖，停止输入 150ms 后刷新为最新一次内容；切入 `split` / `preview`、非编辑器来源的外部 `modelValue` 变化（切换笔记、外部替换正文）清定时器并立即渲染；`onBeforeUnmount` 清定时器，模板 `v-if` 与 `defineExpose` 接口不变。V17 同条件复测（Windows_NT 10.0.26300、Node v24.11.1、vitest 5.1.0、固定块拼接精确截断至 50,000 / 100,000 字符、2 次预热、单次 3 次取中位数、连续 20 次 3 轮总耗时取中位数，临时基准文件测后已删）：纯函数单次中位数 `renderMarkdown` 复测 50k **10.51 ms**（基线 11.64 ms）、100k **17.74 ms**（基线 23.14 ms），`renderPreviewMarkdown` 50k **9.52 ms**、100k **27.97 ms**；纯函数「连续 20 次」3 轮总耗时中位数 `renderMarkdown` 复测 50k **202.66 ms**（基线 182.24 ms）、100k **386.52 ms**（基线 440.28 ms），`renderPreviewMarkdown` 50k **192.07 ms**、100k **405.33 ms**（单次解析开销与基线同量级、差异属机器抖动，降频收益在减少渲染次数而非单次解析）。组件级同节奏模拟（`split` 50k 文档，每 50ms 一次输入共 20 次，沿用 E00 50ms 连续输入间隔）：输入期间渲染 **0 次**，停手 150ms 防抖到期后渲染 **1 次** 最新内容（实测全程含空闲等待 1339.35 ms），对比基线 20 次输入同步渲染 20 次，长文连续输入期间渲染次数降为原来的 **1/20**（频率越高减少越多）。测试：新增 `markdownPreview.test.ts` 3 项、`MarkdownEditorPanes.preview.test.ts` 6 项（假定时器覆盖 edit 不渲染、150ms 单次刷新最新、切模式立即渲染并取消旧定时器、外部正文变化立即渲染且不被旧定时器回写、HTML 一致性与卸载清理）；全量 `npm run test:unit`（86 文件 / 776 测试通过）与 `npm run build` 均通过。已勾选 V16、V17；正式对比表将在 E08 汇入验收记录，桌面 50k+ 手测流畅度留待 M05。未新增依赖，未改 Rust。

- [x] **E07 分屏滚动锚点同步（1.0）**：新增 `markdownPreview.ts`（`data-source-line`）与 `scrollSync.ts`；`NoteWorkspace.onEditorScroll` 改用锚点映射，无锚点回退比例；保持 rAF 去重与切模式首次同步。验收：V18–V19。

  **E07 结果：**（2026-12-28）新建 [src/utils/markdownPreview.ts](./src/utils/markdownPreview.ts)（基于 `createMarkdownInstance()` 的编辑器专用实例，仅编辑器预览使用）：`preview-source-line` core rule 为顶层（`token.level === 0` 且非 `hidden`、`token.map` 存在）的 `_open` 块与 `hr` 写入 0-based `data-source-line="<起始源行>"`；包装内置 `fence` / `code_block` 渲染规则将属性注入外层 `<pre>`（而非默认的 `<code>`），内层块不产生重复属性；剥掉 `data-source-line` 后输出与 `renderMarkdown` 逐字节一致（卡片标签隐藏、外链属性、换行一致），`renderMarkdown` 输出不含该属性。新建 [src/utils/scrollSync.ts](./src/utils/scrollSync.ts) 导出纯函数 `computeAnchorScrollTop` 与 `PreviewAnchor`：清洗非法锚点（非有限 / 负行号）、按行号排序并对同行去重、`top` 与返回值钳制在 `[0, previewMaxScroll]`；相邻锚点按源行线性插值，首锚点之前从 `(0,0)` 过渡，末锚点之后按末段行距向 `previewMaxScroll` 延伸；空锚点或 `topLine` 非有限时回退 `editorScrollTop / editorMaxScroll` 比例算法，`previewMaxScroll <= 0` 返回 0。在 [NoteWorkspace.vue](./src/components/notes/NoteWorkspace.vue) 将原纯比例 `onEditorScroll` 改为：仅 `split` 模式同步（编辑器→预览单向），保留 rAF 去重并在 rAF 回调内复查 `editorMode`；`window.getComputedStyle(textarea).lineHeight` 取正值有限浮点数计算 `topLine = floor(scrollTop / lineHeight)` 并收集 `[data-source-line]` 的相对预览容器文档偏移 `top`（`getBoundingClientRect` 差值 + `scrollTop`，缺失时回退 `offsetTop`），无 `lineHeight` 或无有效锚点时回退比例算法；`watch(editorMode)` 在由非 `split` 切入 `split` 时立即触发一次 `onEditorScroll`（替代原先仅 `previous === 'edit'` 的分支）；`rememberPosition` / `restorePosition` / `restoreEditorView` 位置记忆未改，无预览→编辑器反向同步。测试：新增 `markdownPreview.test.ts` 中属性断言、`scrollSync.test.ts` 5 项（比例回退与钳制、多锚点线性插值、单锚点与首尾延伸、乱序/重复/越界/NaN/Infinity 防御）、`NoteWorkspace.scrollSync.test.ts` 3 项（非均匀代码块/表格锚点对齐与 3 次连续滚动仅 1 次 rAF、无锚点与无 `lineHeight` 比例回退、非 split 不同步与 preview→split 首次同步）；全量 `npm run test:unit`（86 文件 / 776 测试通过）与 `npm run build`（含 `vue-tsc`）均通过。已勾选 V18、V19；WebView2 实机 50k+ 代码块/表格滚动对齐手感留待 M05。未新增依赖，未改 Rust。

- [x] **E08 回归、文档与验收（0.5）**：全量 `npm run test:unit`、`npm run build`；桌面手工 M01–M05；更新 [README](./README.md) 与 [docs/用户手册.md](./docs/用户手册.md) 的编辑器说明（快捷键、查找替换、文章目录、草稿恢复及资料分屏可用范围）；新增 `docs/笔记编辑器基础体验验收记录-YYYYMMDD.md`；更新本任务书状态行与结果。验收：V20–V21、M01–M05。

  **E08 结果：**（2026-12-28）V20–V21、M01–M05 均通过。更新 [README](./README.md) 和[用户手册](./docs/用户手册.md)第 6.3、7 节及资料分屏说明。[验收记录](./docs/笔记编辑器基础体验验收记录-20261228.md)汇总 E00 / E06 长文基线对比、桌面数据、复现命令和截图。

  Windows 隔离版实测发现替换时原生插入命令会改写替换框，最后一处匹配消失时按钮禁用会导致 `Esc` 失效。[MarkdownEditorPanes.vue](./src/components/notes/MarkdownEditorPanes.vue) 仅在正文聚焦时走 D13 原生插入，其余情况直接写回正文。无剩余匹配时将焦点送回查找框，关闭时重置本次查找和替换条件。[组件测试](./src/components/notes/__tests__/MarkdownEditorPanes.test.ts)新增 3 项，48 项通过。V20 定向 10 文件 / 115 项通过。最终 `npm run test:unit` 86 文件 / 779 项通过（12.25 秒，无失败或跳过），`npm run build` 通过（仅既有 PDF 分块大小提示）。无新增依赖，E08 未改 Rust，未运行可选 `cargo test`。

  WebView2 实测 `Ctrl+L` 可用，正文格式命令可用 `Ctrl+Z` 撤销。笔记和资料草稿各替换 400 处，目录识别 801 个标题。两次强制结束隔离进程后分别验证恢复与丢弃，正常关闭前的未保存输入重启可读。约 5.5 万字符分屏连续输入 20 次时预览更新 0 次，停手后 1 次，抽测三个代码块和表格锚点偏差均小于 1 px。制卡撤销、位置、历史、文件往返与笔记库预览通过。中文组字使用模拟事件，AI 制卡和失败重试使用离线 Mock。未测真实输入法、真实模型或整篇大文本粘贴性能。

## 七、测试验收

### 7.1 固定测试数据

- 短文档：含中文、emoji、多级标题、列表的 Markdown；列表样例覆盖 `-`、`*`、`+`、`1.`、`1)`、`- [ ]`、`- [x]`、两层缩进与围栏代码块内列表。
- 长文档：≥ 50k 字符，含多级标题、代码块（内部含 `#` 与列表形态文本）、表格与中文段落；用于大纲、查找、渲染降频与滚动同步。
- 查找样例：中英文与 emoji 混合、大小写混合、跨行、重复匹配、空查询、无匹配。
- 草稿镜像样例：匹配当前笔记、`noteId` 为 `null`、不匹配笔记 / 知识点、损坏 JSON、缺字段 / 版本不符、与已保存内容一致。
- 定时器：`vi.useFakeTimers()` 推进 800ms 自动保存、400ms 镜像节流与 100 / 150ms 防抖；沿用现有测试的 `window` / `localStorage` 替身做法。

### 7.2 自动化验收

| 完成 | 编号 | 操作与通过条件 |
| --- | --- | --- |
| [x] | V01 | 加粗 / 斜体 / 行内代码 / 链接：选区包裹与再次触发取消包裹；空选区插入占位并定位光标；含换行选区按规约处理；中文与 emoji 选区偏移正确；围栏代码块内不生效；结果经编辑流水触发脏状态与 800ms 自动保存 |
| [x] | V02 | 标题 1–6：当前行与多行选区设置 / 替换 / 取消；空行加前缀；不破坏行尾文本；被围栏代码块跳过 |
| [x] | V03 | 列表续行：无序 / 任务 / 有序（含 `)` 分隔与递增）、缩进保留、空项回车退出、围栏代码内不续行、非空选区不拦截、输入法组合期间不拦截 |
| [x] | V04 | Tab / Shift+Tab 与 Esc：单行插入 2 空格、跨行增删缩进、`\t` 反缩进、空行跳过；Esc 后下一次 Tab 放行且继续输入后恢复；其它按键不受影响 |
| [x] | V05 | 共享与冲突：资料分屏笔记同样具备格式 / 列表 / 缩进 / 查找 / 大纲；`Ctrl/Cmd+S` 保存、全局 `Ctrl/Cmd+K` 搜索、切换笔记保存行为不变；`Ctrl/Cmd+L` 链接不触发浏览器行为 |
| [x] | V06 | 查找导航：`Ctrl/Cmd+F` 打开并聚焦；计数与当前项正确（大小写开关、中文、emoji、无重叠）；Enter / Shift+Enter / 按钮循环；匹配被选中并可见；再次 Ctrl+F 重新聚焦 |
| [x] | V07 | 查找替换：替换当前与全部替换（数量提示）；替换后计数刷新并触发自动保存；空查询不匹配；大小写规则一致 |
| [x] | V08 | 查找关闭与焦点：Esc 与关闭按钮还原焦点 / 选区；查找条内 Esc 不触发抽屉关闭；禁用或切换笔记时关闭；查找 / 替换词中文输入法组合不误触发 |
| [x] | V09 | 查找联动：查找条打开时正文继续输入、制卡、历史恢复后匹配重算，无焦点循环与选区越界错误 |
| [x] | V10 | 大纲提取：ATX / Setext 标题、跳过围栏与行内代码、纯文本剥离、层级与行号正确、空文档与无标题返回空数组 |
| [x] | V11 | 大纲跳转：编辑模式光标落到标题行首并滚动可见；分屏与预览滚动到对应标题；面板开关、空态、Esc / 点击外部关闭、aria 属性齐全 |
| [x] | V12 | 大纲联动与回归：正文变化后刷新、切换笔记关闭复位；笔记库预览、复习卡片、AI 引用、资料写回弹窗等调用方输出不变（`markdown.test.ts` 与相关组件测试通过） |
| [x] | V13 | 镜像写入：编辑后节流写入 `localStorage` 且结构 / 字段正确；保存成功后清除；内容与已保存一致不提示 |
| [x] | V14 | 恢复 / 丢弃：预置镜像后加载笔记显示横幅与时间；恢复覆盖草稿并自动保存；丢弃仅清镜像；用户继续编辑时横幅自动隐藏并清镜像 |
| [x] | V15 | 恢复边界与容错：point / note 不匹配不提示；损坏 JSON / 缺字段 / 版本不符被忽略并删除；localStorage 不可用或 `setItem` 抛错不影响编辑保存；删除、历史恢复、清空选择后清镜像；镜像内容不进入日志与错误文案 |
| [x] | V16 | 预览防抖：split 下 150ms 内多次输入只渲染一次并在结束后刷新为最新；切入 split / preview 与切换笔记立即渲染；最终 HTML 与 `renderMarkdown` 一致（卡片标签、外链属性、换行） |
| [x] | V17 | 性能复测：按 E00 同条件记录防抖后的渲染次数与耗时，对比基线写入验收记录 |
| [x] | V18 | 锚点映射纯函数：空锚点回退比例；单 / 多锚点插值；顶部 / 底部钳制；源行越界与乱序输入防御；输出恒在 `[0, previewMaxScroll]` |
| [x] | V19 | 滚动同步集成：分屏长文含代码块 / 表格时滚动编辑器，预览顶部对齐同一源块；无锚点回退；切模式首次同步；rAF 不叠加 |
| [x] | V20 | 现有能力回归：位置记忆 / 恢复、`restoreEditorView`、选区制卡与 AI 制卡及撤销、历史版本恢复、导入导出、笔记库预览、资料分屏保存、TitleBar 关闭前保存、保存失败重试均保持通过 |
| [x] | V21 | 全量回归：`npm run test:unit` 与 `npm run build` 全绿；无新增依赖；Rust 未改动（可选运行 `cargo test` 确认无影响并记录） |

### 7.3 测试落点与命令

新增：

- `src/utils/__tests__/markdownEditing.test.ts`
- `src/utils/__tests__/findReplace.test.ts`（或并入 `markdownEditing.test.ts`）
- `src/utils/__tests__/markdownOutline.test.ts`
- `src/utils/__tests__/markdownPreview.test.ts`
- `src/utils/__tests__/draftMirror.test.ts`
- `src/utils/__tests__/scrollSync.test.ts`
- `src/components/notes/__tests__/EditorFindBar.test.ts`
- `src/components/notes/__tests__/EditorOutlinePanel.test.ts`
- `src/components/notes/__tests__/MarkdownEditorPanes.test.ts`（键盘命令、查找开关、目录显隐、预览防抖；使用 `// @vitest-environment web-node` 与假渲染器）

扩展：

- `src/stores/__tests__/notes.test.ts`（镜像写入、恢复 / 丢弃、清理时机）
- `src/utils/__tests__/markdown.test.ts`（如共享规则重构涉及）
- `src/components/materials/__tests__/MaterialNoteSplit.test.ts`、`src/components/notes/__tests__/NoteWorkspace.organize.test.ts`（若改动 `@/utils/markdown` 导出需同步测试桩；建议通过独立模块避免）

```powershell
npm run test:unit
npm run build
```

定向运行示例：`npm run test:unit -- src/utils/__tests__/markdownEditing.test.ts`。未改动 Rust，无需 `cargo test`；如作为回归惯例可加跑并记录结果。

### 7.4 桌面手工验收

在 Windows 桌面应用（Tauri WebView2）中执行；中文组字可用组合输入事件模拟或真实输入法。

| 完成 | 编号 | 场景与通过条件 |
| --- | --- | --- |
| [x] | M01 | 中文 / emoji 笔记中使用加粗、斜体、行内代码、链接、标题快捷键与列表续行（无序 / 有序 / 任务）、Tab / Shift+Tab；观察自动保存状态；`Ctrl+Z` 撤销行为按 D13 实测结论记录 |
| [x] | M02 | 长笔记打开查找条：中文与大小写查找、上一个 / 下一个、全部替换、Esc 还原焦点且抽屉未被关闭；资料分屏笔记同样可用 |
| [x] | M03 | 多级标题长文（含代码块）：编辑 / 分屏 / 预览三种模式点击目录跳转到正确位置；切换笔记后目录复位 |
| [x] | M04 | 编辑到未保存状态后强制结束进程并重启：打开原笔记出现恢复横幅，分别验证「恢复草稿」「丢弃」；正常保存与正常关闭后重开不再提示 |
| [x] | M05 | 50k+ 字符长文分屏：连续输入流畅度与滚动对齐（代码块 / 表格）；回归制卡插入与撤销、历史恢复、导入导出、位置记忆、关闭窗口保存 |

## 八、完成定义

- [x] E00–E08 已完成，V01–V21 与 M01–M05 有可追溯结果；未执行或失败项保留未勾选并记录原因。
- [x] 任一既有能力（自动保存与重试、切换前落盘、位置记忆与 `restoreEditorView`、制卡与撤销、历史恢复、笔记库预览、资料分屏保存、关闭窗口保存）出现回归即不能通过。
- [x] 未新增依赖；未改 Rust、数据库、Tauri 命令、备份格式、RAG 与历史语义。
- [x] 更新 [README](./README.md) 与 [docs/用户手册.md](./docs/用户手册.md) 的编辑器章节（快捷键表、查找替换、文章目录、草稿恢复，以及资料分屏可用范围）。
- [x] 新增 [笔记编辑器基础体验验收记录-20261228.md](./docs/笔记编辑器基础体验验收记录-20261228.md)，记录运行环境、基线对比、命令与通过数、失败 / 忽略项、手测结果与遗留问题；保留既有验收记录。
- [x] 在本任务书补充实际实现、方案调整、代码落点与验证证据，并更新文首状态行。

| 日期 | 事项 | 结果与证据 |
| --- | --- | --- |
| 2026-12-28 | v1.0 任务定义 | 已核对编辑器组件、工作区、保存链路、位置记忆、渲染调用点与测试桩（含 `MaterialNoteSplit.test.ts` / `NoteWorkspace.organize.test.ts` / `MaterialWriteDialog.test.ts` 对 `@/utils/markdown` 的 mock）。此行仅记录方案编制，功能与验收均待执行。 |
| 2026-12-28 | E00–E01 实施 | E00 现状核对、基线与 D1–D14 冻结见 [docs/E0-编辑器基础体验约定与基线记录.md](./docs/E0-编辑器基础体验约定与基线记录.md)：改动前 `npm run test:unit` 74 文件 / 637 测试通过、`npm run build` 通过；50k / 100k 单次中位数 11.64 / 23.14 ms，连续 20 次中位数 182.24 / 440.28 ms。新增 `src/utils/markdownEditing.ts` 与 40 项单测；E01 后全量 75 文件 / 677 测试通过、`npm run build` 通过；V01–V04 仅完成纯函数部分，键盘与交互留待 E02。 |
| 2026-12-28 | E02 实施 | `MarkdownEditorPanes.vue` 接入快捷键、列表续行、Tab / Shift+Tab 与 Esc 后 Tab 放行（D3），D13 最小差异 `execCommand` 写回 + 回退（`computeMinimalDiff` 加入 `markdownEditing.ts`），资料分屏自动共享；`webNodeRenderer.ts` 补 `style` 支持 `v-show`。新增组件测试 31 项、最小差异单测 2 项；全量 76 文件 / 710 测试通过、`npm run build` 通过；勾选 V01–V04（V05 待 E03/E04 补齐查找与大纲，WebView2 实机撤销与 IME 待 M01）。 |
| 2026-12-28 | E03 实施 | 新增 `findReplace.ts`、`EditorFindBar.vue` 并接入 `MarkdownEditorPanes.vue`（Ctrl/Cmd+F、循环导航、当前匹配选区高亮与滚动、100ms 防抖、替换走 D13 写回、Esc 关闭还原焦点且不关抽屉、正文重算与禁用关闭）；`NoteWorkspace.vue` 切笔记与 `MaterialNoteSplit.vue` 切资料关闭查找条；`FakeNode` 补 `focus`/`focusCalls`。新增测试 18 项（工具 5、查找条 5、集成 8）；全量 78 文件 / 728 测试通过、`npm run build` 通过；勾选 V06–V09（V05 待 E04 大纲，M02 待桌面手测）。 |
| 2026-12-28 | E04 实施 | 新增 `markdownOutline.ts`（独立 Markdown-it 实例，不碰 `renderMarkdown`）与 `EditorOutlinePanel.vue`；`MarkdownEditorPanes.vue` 增加 28px 工具条「目录」按钮与右上浮层（aria-expanded、级别缩进、空态、Esc / 外部点击 / 按钮关闭，150ms 防抖刷新，编辑/分屏跳行首并滚动、预览按序映射标题滚动，外部节点比较用 `toRaw` 避免响应式代理身份不等）；`NoteWorkspace.vue` 切笔记与 `MaterialNoteSplit.vue` 切资料关闭复位目录。新增测试 16 项（提取 6、面板 4、集成 6）；全量 80 文件 / 744 测试通过、`npm run build` 通过；勾选 V05（资料分屏大纲补齐）、V10–V12（M03 待桌面手测）。 |
| 2026-12-28 | E05 实施 | 新增 `draftMirror.ts`（`kgn:notes:draft-mirror` 单槽、全 try/catch 静默、损坏/版本不符自删、不写日志）；`notes.ts` 增加 400ms 节流镜像、`pagehide`/`visibilitychange(hidden)` 兜底写入、各保存/删除/历史恢复/清空/导入刷新/丢弃/继续编辑清理时机、`recoveryDraft` / `restoreRecoveryDraft` / `discardRecoveryDraft`；`NoteWorkspace.vue` 顶部恢复横幅显示时间与恢复/丢弃按钮。新增测试 15 项（镜像工具 4、store 10、横幅 1）；全量 82 文件 / 759 测试通过、`npm run build` 通过；勾选 V13–V15（M04 强杀进程实机手测待桌面验证）。 |
| 2026-12-28 | E06 实施 | 新增 `markdownRules.ts` 共享基础配置/外链/卡片标签规则，新增 `markdownPreview.ts`；`MarkdownEditorPanes.vue` 预览改为 150ms 防抖（`PREVIEW_RENDER_DELAY = 150`），`edit` 不渲染，切模式与外部正文变化立即渲染并取消旧定时器，卸载清定时器；`renderMarkdown` / `renderStudyMarkdown` 与 3 处 mock 未受影响。V17 同条件复测：单次中位数 50k 10.51 ms（基线 11.64）、100k 17.74 ms（基线 23.14）；20 次总耗时中位数 50k 202.66 ms（基线 182.24）、100k 386.52 ms（基线 440.28）；组件 50k 按 50ms 间隔输入 20 次实测输入期渲染 0 次、停手后渲染 1 次（基线同步渲染 20 次）。新增测试 9 项（`markdownPreview.test.ts` 3 项含 E07 断言、`MarkdownEditorPanes.preview.test.ts` 6 项）；全量 86 文件 / 776 测试通过、`npm run build` 通过；勾选 V16–V17（M05 长文流畅度待桌面手测，E08 汇总正式验收文档）。 |
| 2026-12-28 | E07 实施 | `markdownPreview.ts` 为顶层块（含外层 `<pre>` 代码块）输出 0-based `data-source-line`；新增 `scrollSync.ts` 纯函数 `computeAnchorScrollTop`（相邻锚点源行线性插值、首尾延伸与钳制、空锚点回退比例）；`NoteWorkspace.vue` `onEditorScroll` 改按 `lineHeight` 顶部源行 + 锚点映射同步预览（仅 split 单向），保留 rAF 去重与 `watch(editorMode)` 首次同步（扩展到从 preview 切入 split），位置记忆/恢复未改。新增测试 8 项（`scrollSync.test.ts` 5 项、`NoteWorkspace.scrollSync.test.ts` 3 项）；全量 86 文件 / 776 测试通过、`npm run build` 通过；勾选 V18–V19（M05 实机滚动对齐待桌面手测）。 |
| 2026-12-28 | E08 回归与验收 | 修复替换框被写入和按钮禁用后焦点丢失。全量 86 文件 / 779 项与构建通过，V01–V21 及 Windows M01–M05 全部通过。已更新 README 和用户手册，详见[验收记录](./docs/笔记编辑器基础体验验收记录-20261228.md)。 |

## 九、后续规划

| 阶段 | 计划能力 | 进入实施前需要明确的事项 |
| --- | --- | --- |
| P1 内容表达 | KaTeX 数学公式、代码高亮、任务列表 / 脚注渲染、Mermaid、标题折叠、查找全量高亮 | 插件选型与体积；不加载外部资源；渲染缓存；行内公式与 `#card` / `$` 边界 |
| P1 图片与附件 | 粘贴 / 拖拽图片、本地附件管理与清理 | 需后端迁移：附件表与目录、Markdown 引用格式、导出与备份 / 云快照携带、孤儿附件清理 |
| P1 编辑联动 | 预览→编辑反向滚动同步、大纲当前位置高亮、选区字数统计 | 与锚点 / 滚动同步策略一致；窄屏上下分屏行为 |
| P1 多任务与知识联动 | 多标签页、`[[知识点]]` 双向链接、预览卡片块可视化、@ 引用其他笔记 | 对齐路线图 v1.3；先定同名消歧、重命名与导出规则 |
| P1 引擎评估 | 评估迁移 CodeMirror 6（搜索、语法高亮、折叠、可靠 undo、IME） | 先确认 textarea 能力上限（无全量高亮、程序化编辑的撤销限制）是否已影响主要场景，再决定是否一次性迁移；列清耦合点（`MarkdownEditorPanes` 暴露接口、选区记忆、`restoreEditorView`、制卡字符串选区、滚动同步、`MaterialNoteSplit`、组件测试） |

## 十、风险与待确认事项

- textarea 无法做全量匹配高亮；程序化改写的原生撤销栈限制见 D13，若 WebView2 实测 `execCommand` 不可用则记录为已知限制并在 P1 引擎评估中处理。
- `renderPreviewMarkdown` 与 `renderMarkdown` 的规则若长期分叉会产生不一致；共享规则集中在独立模块维护，改动卡片标签隐藏等规则时两边同步回归。
- 本机 WebView2 已验证 `Ctrl+L` 插入链接及原生撤销，保留 D2 原快捷键。查找条聚焦时直接写回正文，无法保证原生撤销。
- 基线耗时依本机环境，仅用于同机前后对比，不作为跨设备承诺。
- 草稿镜像不覆盖资料分屏笔记（资料草稿已有后端存储）；如需覆盖列入 P1。
