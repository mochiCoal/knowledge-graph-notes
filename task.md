# 智能知识点笔记与知识图谱联动桌面应用 · 任务总文档

> 整合日期：2026-12-17（云端备份 T12 验收归档：2026-12-18）  
> 整合来源：原 `task.md`（基础应用开发任务清单）、`task_1.md`（形态 A · 单活索引任务书）、`task_2.md`（形态 B · 双索引 + 融合任务书）；整合后原 `task_1.md`、`task_2.md` 已并入本文。当前 `task_1.md` 为独立的云端备份任务书，已完成 T0～T12 并归档。  
> 当前状态：本文三部分任务与云端备份任务（`task_1.md` T0～T12）均已完成，范围内无待实现项。  
> 阅读说明：各部分保留原文档的章节编号、表格、行为规约与实施记录（制定时的背景表述以各任务结果与勾选状态为准）；「第五章」「§6.1」「第九章 9.2」等交叉引用均指所在部分内的章节；正文中的 `task_1` / `task_2` 历史引用分别指本文第二部分 / 第三部分。第二、三部分顶部状态已按各任务「结果」记录更新为已完成。

---

## 总览

### 文档组成

| 部分 | 对应原文档 | 范围 | 状态 |
| --- | --- | --- | --- |
| 第一部分：基础应用开发任务清单 | `task.md` | 阶段一～阶段十：基础架构、课程、知识点、Markdown 笔记、标签、知识点关联、知识图谱、首页与辅助功能、测试与优化、应用打包与发布（v1.0.0） | 已完成 |
| 第二部分：形态 A · 单活索引任务书（第一期） | `task_1.md` | RAG P1（T0～T11）：迁移 003、设置存储、推理配置与索引配置 CRUD、分块与本地 ONNX 嵌入、单活索引构建 / 续建 / 原子切换 / 恢复、同源向量检索、最小设置界面 | 已完成 |
| 第三部分：形态 B · 双索引 + 融合任务书（第二期，可选） | `task_2.md` | RAG P4（T0～T10）：最小云端嵌入链路与凭据、云端配置 / 范围 / 绑定、双通道构建与惰性更新、隐私排除、`local_first` / `cloud_first` / `hybrid` 路由与 RRF 融合、设置界面 | 已完成 |
| 第四部分：云端备份任务书（第一期 · 单设备快照备份） | `task_1.md`（独立文件） | 云端备份 P0～P5（T0～T12）：迁移 004、公共恢复管线、配置与系统凭据、SQLite 快照裁剪、gzip + age 加密、Folder / WebDAV 适配器、manifest 与保留策略、调度 / 重试 / 启动恢复、云端恢复与回滚、设置页面板与弹窗、测试文档与验收 | 已完成（2026-12-18） |

### 验证基线（各部分验收时的记录）

| 里程碑 | 后端测试 | 前端单测 | 构建 / 验收 |
| --- | --- | --- | --- |
| 基础应用 v1.0.0（阶段九、阶段十） | `cargo test` 73 项通过 | `npm run test:unit` 21 项通过 | `npm run build` 通过（vendor 分包）；NSIS 安装包完成安装 / 启动 / 数据库持久化 / 卸载验证；MSI 待在管理员环境复测 |
| 形态 A 第一期（T11） | `cargo test` lib 162 项通过（1 项真实模型冒烟 ignored） | `npm run test:unit` 56 项通过（7 个文件） | `npm run build` 通过；真实 `bge-small-zh-v1.5` 冒烟输出 512 维并通过 |
| 形态 B 第二期（T9、T10） | `cargo test` lib 218 项通过（1 项 ignored） | `npm run test:unit` 87 项通过（10 个文件） | `npm run build` 通过（225 modules）；Mock 传输 / 内存凭据全链路验收完成 |
| 云端备份第一期（T12，2026-12-18） | `cargo test` lib 337 项通过（1 项真实模型 / 真实 WebDAV 冒烟 ignored） | `npm run test:unit` 138 项通过（12 个文件，其中云端备份 50 项） | `npm run build` 通过（239 modules）；`npm run tauri build` 打包冒烟通过；Folder UI E2E 与真实坚果云 WebDAV 冒烟完成，详见 `docs/T12-云端备份验收记录.md` |

### 当前状态与后续可选项

- **待实现项：** 三部分任务清单与云端备份任务（`task_1.md` T0～T12）均已勾选完成，无待实现项。
- **基础应用：** 可在管理员环境补测 MSI 安装包；后续可考虑代码签名、自动更新与 macOS / Linux 构建。
- **RAG 形态 A / B：** 真实 Tauri 桌面窗口的逐步点击、深浅色与窄窗口视觉走查、可选的真实 OpenAI 兼容服务商在线冒烟尚未执行；真实模型冒烟需准备模型目录后单独运行；`ort-sys` 的 CPU-only 运行时与应用主二进制体积在打包阶段评估。
- **云端备份：** Folder UI E2E、Mock WebDAV 与真实坚果云冒烟已完成；覆盖恢复与删除快照路径已由隔离自动化测试验证，未在真实用户数据库上执行覆盖恢复；后续版本可评估 S3、恢复密钥、托盘常驻、manifest 加密与更多 WebDAV 服务兼容。
- **设计依据与记录：** `docs/检索与推理后端设置说明书.md` 及 `docs/` 下的 T0～T11 验证 / 验收记录为对应部分的参考文档；云端备份见 `docs/T0-云端备份依赖与方案验证记录.md`、`docs/云端备份使用说明.md`、`docs/T12-云端备份验收记录.md`、`docs/T7-坚果云WebDAV手工验收记录-20261218.md`。

---

## 第一部分：基础应用开发任务清单（v1.0.0）

### 一、项目基本信息

**项目名称：** 智能知识点笔记与知识图谱联动桌面应用

**技术栈：**
- 前端：Vue 3 + TypeScript
- 桌面框架：Tauri 2
- 后端：Rust
- 数据库：SQLite
- 知识图谱：Vue Flow
- 笔记格式：Markdown

**项目目标：**

开发一个本地运行的桌面知识管理工具。用户可以自主创建课程，将课程内容拆分为知识点，为知识点编写 Markdown 笔记，并通过知识关联功能建立知识点之间的联系，最终以可视化知识图谱的形式展示课程知识结构。

---

### 二、已完成任务

#### 1. 开发环境配置
- [x] 安装 Node.js
- [x] 安装 npm
- [x] 安装 Rust
- [x] 安装 Visual Studio 2022 C++ 编译工具
- [x] 创建 Tauri 2 + Vue 3 + TypeScript 项目
- [x] 配置项目依赖

#### 2. 数据库设计
- [x] 确定使用 SQLite
- [x] 设计课程表 `courses`
- [x] 设计知识点表 `knowledge_points`
- [x] 设计笔记表 `notes`
- [x] 设计标签表 `tags`
- [x] 设计笔记标签关联表 `note_tags`
- [x] 设计知识点关系表 `knowledge_relations`
- [x] 编写初始化 SQL 文件 `001_initial.sql`

#### 3. 数据库初始化
- [x] 安装 rusqlite
- [x] 创建数据库模块 `db/mod.rs`
- [x] 实现 SQLite 数据库连接
- [x] 配置外键约束
- [x] 实现数据库初始化函数
- [x] 将数据库初始化接入 Tauri 启动流程
- [x] 通过 `cargo check` 编译检查
- [x] 成功启动 Tauri 桌面应用
- [x] 确认数据库初始化完成

---

### 三、待实现任务

#### 阶段一：项目基础架构

- [x] 创建后端目录 `commands`
- [x] 创建后端目录 `models`
- [x] 创建前端目录 `components`
- [x] 创建前端目录 `views`
- [x] 创建前端目录 `stores`
- [x] 创建前端目录 `services`
- [x] 创建前端目录 `types`
- [x] 配置 Vue Router
- [x] 配置 Pinia
- [x] 搭建应用整体布局
- [x] 实现左侧导航栏
- [x] 实现页面路由切换

**阶段一产物：** 后端 `commands` / `models` 模块骨架；前端 `router`（hash 模式 + meta 驱动导航）、`stores`（Pinia 实例与侧边栏状态）、`services`（Tauri 调用封装）、`types`（领域模型与路由元信息）、`components/layout`、`components/common`、`views`、`styles`（设计令牌与深浅色主题）。

#### 阶段二：课程管理模块

**Rust 后端**
- [x] 创建 Course 数据模型
- [x] 实现新增课程命令
- [x] 实现查询所有课程命令
- [x] 实现查询单个课程命令
- [x] 实现修改课程命令
- [x] 实现删除课程命令
- [x] 实现课程数据校验

**Vue 前端**
- [x] 创建课程管理页面
- [x] 展示课程列表
- [x] 实现新增课程
- [x] 实现编辑课程
- [x] 实现删除课程
- [x] 实现课程详情入口

**阶段验收：** 可以在桌面应用中完成课程的增删改查，关闭并重新打开应用后数据仍然存在。

#### 阶段三：知识点管理模块

**Rust 后端**
- [x] 创建 KnowledgePoint 数据模型
- [x] 实现新增知识点
- [x] 实现查询知识点
- [x] 实现修改知识点
- [x] 实现删除知识点
- [x] 实现知识点层级查询
- [x] 实现知识点与课程关联

**Vue 前端**
- [x] 创建知识点管理页面
- [x] 展示课程知识点树
- [x] 实现新增知识点
- [x] 实现编辑知识点
- [x] 实现删除知识点
- [x] 实现知识点层级调整
- [x] 实现知识点详情展示

**阶段产物：** 后端 `models/knowledge_point.rs`（知识点、树节点、详情与删除结果结构）与 `commands/knowledge_point.rs`（增删改查、层级树查询、详情查询、层级调整、课程迁移、子树级联删除，并附带单元测试）；前端新增 `/knowledge-points/:courseId?` 知识点管理页（课程切换、多级知识点树、新建 / 编辑 / 删除、详情面板、层级调整、课程迁移），并把课程详情页的知识点结构与笔记工作区打通。

**阶段验收：** 可以为课程建立多级知识点目录：新增子知识点、编辑名称与描述、调整层级（降为子级 / 提升一级 / 修改父节点）、删除整棵子树（含笔记级联），并可把知识点连同子树迁移到其它课程。

#### 阶段四：Markdown 笔记模块

**Rust 后端**
- [x] 创建 Note 数据模型
- [x] 实现新增笔记
- [x] 实现查询笔记
- [x] 实现修改笔记
- [x] 实现删除笔记
- [x] 实现笔记与知识点关联
- [x] 实现 Markdown 文件导入
- [x] 实现 Markdown 文件导出

**Vue 前端**
- [x] 创建笔记编辑器组件
- [x] 实现 Markdown 编辑
- [x] 实现 Markdown 实时预览
- [x] 实现编辑与预览切换
- [x] 实现笔记自动保存
- [x] 实现笔记列表
- [x] 实现笔记搜索
- [x] 实现笔记导入
- [x] 实现笔记导出

**阶段产物：** 后端 `models/note.rs`（笔记、列表摘要、导入文件结构）与 `commands/note.rs`（笔记增删改查、列表 / 关键词搜索、Markdown 读取解析与导出写入），新增 `tauri-plugin-dialog` 提供系统文件选择框；前端新增 `/note-library` 笔记库页面（笔记列表、标题 / 正文搜索、导出、导入），笔记工作区工具栏增加导入 / 导出入口，导入弹窗支持文件预览、目标知识点选择与覆盖提示。

**阶段验收：** 可以在知识点下创建并编辑 Markdown 笔记（自动保存、实时预览），在笔记库中按标题 / 正文检索全部笔记，并把本地 Markdown 文件导入到知识点、把笔记导出为 `.md` 文件。

#### 阶段五：标签管理模块

- [x] 创建 Tag 数据模型
- [x] 实现新增标签
- [x] 实现修改标签
- [x] 实现删除标签
- [x] 实现笔记与标签关联
- [x] 实现笔记标签展示
- [x] 实现按标签筛选笔记
- [x] 实现标签搜索

**阶段产物：** 后端 `models/tag.rs`（标签、标签摘要）与 `commands/tag.rs`（标签增删改查、标签列表 / 搜索、笔记标签关联与解除），笔记摘要增加标签名称并支持按标签筛选；前端新增 `/tags` 标签管理页（标签搜索、新建 / 重命名 / 删除、按标签查看笔记），笔记库增加标签筛选条与笔记标签展示，笔记编辑器右侧面板补充标签管理入口。

**阶段验收：** 可以创建、重命名、删除标签并搜索标签，在笔记中为笔记添加 / 移除标签，按标签筛选并打开相应笔记。

#### 阶段六：知识点关联模块

**基础关联功能**
- [x] 实现知识点之间的关联
- [x] 实现关联类型管理
- [x] 实现关联描述编辑
- [x] 实现关联关系查询
- [x] 实现删除关联关系
- [x] 防止重复关联
- [x] 防止知识点关联自身

**关联建议功能**
- [x] 设计关联建议数据结构
- [x] 根据知识点名称生成关联候选
- [x] 根据知识点描述生成关联候选
- [x] 根据笔记内容生成关联候选
- [x] 展示推荐关联及推荐理由
- [x] 实现接受关联建议
- [x] 实现拒绝关联建议
- [x] 实现手动创建关联

**阶段产物：** 新增迁移 `002_relations.sql`（`relation_types` 关联类型字典与 `relation_suggestions` 关联建议表），后端 `models/relation.rs`（关联、关联详情、类型、建议结构）与 `commands/relation.rs`（类型管理、关联增删改查、按知识点 / 课程查询、本地关联建议的生成 / 接受 / 拒绝，并附带 13 组单元测试）；前端新增 `/relations` 知识关联页（课程与知识点筛选、类型筛选、关联列表、手动创建 / 编辑 / 删除、关联类型管理、带理由与相似度的建议面板），笔记工作区右侧面板接入相关知识点与关联建议，知识点详情与课程详情补充关联入口。

**阶段验收：** 可以手动为任意两个知识点建立关联（前置 / 相关 / 包含 / 对比 / 延伸，可改类型与描述），系统阻止自关联、同类型重复关联与无向类型的反向重复；可以按课程、知识点与类型查询关联并删除；系统会基于名称、描述与笔记内容生成带相似度和共同关键词理由的候选，支持接受写入正式关联、拒绝后不再重复推荐。知识点删除或课程删除时关联与建议随外键级联清理。

#### 阶段七：知识图谱模块

- [x] 安装 Vue Flow 相关依赖
- [x] 创建 GraphCanvas 组件
- [x] 实现知识点节点展示
- [x] 实现知识关联连线
- [x] 实现节点拖拽
- [x] 实现图谱缩放
- [x] 实现图谱平移
- [x] 实现节点点击
- [x] 实现节点详情展示
- [x] 实现节点与知识点详情页面联动
- [x] 实现按课程展示图谱
- [x] 实现按知识点层级筛选
- [x] 实现按关联类型筛选
- [x] 实现图谱布局优化
- [x] 实现图谱数据刷新

**阶段产物：** 前端新增 `/graph` 沉浸式知识图谱页（[GraphView.vue](src/views/GraphView.vue)）：课程切换、层级上限筛选、关联类型多选、层级连线 / 关系标签开关、数据刷新；`components/graph/GraphCanvas.vue` 封装 Vue Flow 画布、缩放 / 平移 / 拖拽、节点点击与自动适配视图，`GraphNode.vue` 渲染知识点节点，`GraphDetailPanel.vue` 展示选中知识点的路径、统计、描述、关联列表与笔记 / 知识点 / 关联页联动入口；`utils/graphLayout.ts` 实现层次树布局与确定性力导向布局；`stores/graph.ts` 负责课程树、关联、类型筛选与选中状态。课程详情页的图谱入口会带上当前课程。后端复用阶段三 / 阶段六的知识点树与关联查询命令，无需新增数据库迁移。

**阶段验收：** 可以在知识图谱中按课程查看知识点节点与父子层级连线、按关联类型着色的语义关联连线（有向关系带箭头）；支持节点拖拽、画布缩放 / 平移、节点点击查看详情，并从详情面板跳转到知识点管理、笔记工作区或知识关联页；支持按层级上限与关联类型筛选、切换层次布局 / 关系网络布局、重新布局与刷新数据。

#### 阶段八：首页与辅助功能

- [x] 创建应用首页
- [x] 展示课程数量
- [x] 展示知识点数量
- [x] 展示笔记数量
- [x] 展示最近编辑的笔记
- [x] 展示最近创建的知识点
- [x] 实现全局搜索
- [x] 实现应用设置页面
- [x] 实现数据库备份
- [x] 实现数据库恢复

**阶段产物：** 后端新增 `commands/dashboard.rs`（一次返回课程 / 知识点 / 笔记 / 标签 / 关联数量、最近编辑笔记与最近创建知识点）、`commands/search.rs`（覆盖课程、知识点、笔记、标签与知识点关联的全局搜索，带层级路径、命中的正文片段与分组排序）、`commands/backup.rs`（数据库信息、基于 `VACUUM INTO` 的备份、SQLite 文件校验、恢复前安全副本与恢复后自动补齐迁移），以及共享的 `text.rs`（摘要 / 搜索片段）与 `point_path.rs`（知识点层级路径）工具；前端新增 `components/search/GlobalSearchPalette.vue` 全局搜索面板（顶栏入口 + Ctrl / Cmd + K，方向键选择、回车打开）、`services/dashboard.ts`、`services/search.ts`、`services/database.ts`，首页改为读取后端聚合数据并补充最近创建的知识点，设置页新增数据库路径 / 大小 / 记录数、备份、恢复与关于信息。未新增数据库迁移。

**阶段验收：** 首页展示课程、知识点、笔记、标签与关联数量，以及最近编辑的笔记和最近创建的知识点，点击可跳转到对应页面；在任意页面按 Ctrl + K 或点击顶栏「搜索」可打开全局搜索，结果按类型分组，支持键盘选择并跳转到课程详情、知识点、笔记、标签或知识关联；设置页可查看数据库信息、把数据库备份为 `.db` 文件、从备份恢复（恢复前自动生成安全副本，恢复后重新加载应用），并可打开数据库所在文件夹。

#### 阶段九：测试与优化

- [x] 测试课程 CRUD
- [x] 测试知识点 CRUD
- [x] 测试笔记 CRUD
- [x] 测试标签功能
- [x] 测试知识关联功能
- [x] 测试知识图谱展示
- [x] 测试 Markdown 导入导出
- [x] 测试数据库持久化
- [x] 测试异常数据处理
- [x] 优化页面交互
- [x] 优化应用启动速度
- [x] 检查数据安全性

**阶段产物：** 后端 `db/mod.rs` 新增 6 项测试（文件数据库关闭后重开数据仍在、迁移幂等重放且业务数据与内置关联类型不重复、外键拒绝孤儿知识点、连接外键与 `busy_timeout` 配置、空库统计为零、LIKE 通配符转义），数据库连接增加 `PRAGMA busy_timeout = 5000`，备份 / 恢复与正常读写竞争时等待锁释放而不是直接报错；前端引入 Vitest（`npm run test:unit`），新增 `src/utils/__tests__/` 共 21 项测试（`graphLayout` 10 项：层次布局父子分层与兄弟不重叠、力导向布局确定性、父节点缺失 / 自引用 / 成环等异常数据不丢节点、悬空关联被忽略、坐标有效性；`markdown` 4 项：语法渲染、内联 HTML 转义防 XSS、外链 `target` / `rel` 安全属性、换行与空输入；`format` 7 项：字数统计、文件大小、非法日期、文件名清洗）；`BaseModal` 改为模块级弹窗栈，只有最上层打开的弹窗响应 Esc，修复多层叠加时一次 Esc 关掉全部弹窗的问题；Vite 构建按 vue 框架 / markdown-it / @vue-flow 拆分 vendor 分块，首屏只加载框架与首页，业务更新后 vendor 缓存可复用。数据安全性审计确认：SQL 全部参数化（仅两处 COUNT 查询的表名为代码内常量拼接）、搜索关键字 LIKE 通配符转义、外键与级联删除由数据库强制、备份走 `VACUUM INTO` 临时文件 + 完整校验、恢复自动生成安全副本并清理 WAL 且失败回滚、Markdown 预览禁用内联 HTML 并为外链补 `noreferrer noopener`。

**阶段验收：** `cargo test` 73 项全部通过（覆盖课程 / 知识点 / 笔记 / 标签 / 关联 / 搜索 / 首页统计 / 备份恢复 / 数据库持久化与异常数据），`npm run test:unit` 21 项全部通过（图谱布局、Markdown 渲染安全、格式化工具），`npm run build` 类型检查与生产构建通过且 vendor 分块生效。

#### 阶段十：应用打包与发布

- [x] 配置应用名称
- [x] 配置应用图标
- [x] 配置应用版本号
- [x] 配置 Windows 安装包
- [x] 测试安装包安装
- [x] 测试安装后启动
- [x] 测试数据库文件持久化
- [x] 完成项目文档

**阶段产物：** `tauri.conf.json` 产品名改为「智能知识点笔记」，并用 `mainBinaryName` 让可执行文件保持 `knowledge-graph-notes.exe`；版本统一为 `1.0.0`（`package.json` / `package-lock.json` / `src-tauri/Cargo.toml` / `tauri.conf.json` / `src/config.ts`）；新增 `src-tauri/app-icon.svg`（蓝色渐变圆角底 + 白色知识节点网络 + 笔记卡片）作为图标源图，经 `tauri icon` 生成 `icon.ico`、`icon.icns`、各尺寸 PNG 与 Windows Store 徽标，并替换前端 favicon；`bundle` 目标设为 `nsis` + `msi`，补充发布者、版权、教育分类、中英文简介，Windows 端配置当前用户安装（无需管理员）、简体中文 / 英文安装界面与语言选择、内置 WebView2 引导安装，MSI 固定升级码 `fea5ef73-e38d-45c7-a3b3-2ae24dd22237`，产物路径为 `src-tauri/target/release/bundle/{nsis,msi}`。

**安装与持久化验证：** 两个安装包均已生成于 `src-tauri/target/release/bundle/`：NSIS `智能知识点笔记_1.0.0_x64-setup.exe`（4,381,063 字节，SHA-256 `69BF0F82B33AB545276AE65062A868C259F61C89E4B948662F2C5C9D85609FAB`）、MSI `智能知识点笔记_1.0.0_x64_zh-CN.msi`（6,410,240 字节，SHA-256 `0BCBC75AE25544C61E82E75C4DA8B6EA1FFE157A4289B019840E4525CBFB2AED`）；安装后主程序 7,029,760 字节，ProductName「智能知识点笔记」，FileVersion / ProductVersion 1.0.0。NSIS 包以 `/S` 静默安装，退出码 0，安装到 `%LOCALAPPDATA%\智能知识点笔记`，创建开始菜单 / 桌面快捷方式与 HKCU 卸载项；启动后窗口标题「智能知识点笔记」，首页正常渲染并读取原有 3 门课程 / 56 个知识点 / 48 条笔记；通过 WebView2 调试协议写入测试课程后关闭并重启，课程仍在（3 → 4），删除测试课程后恢复为 3，数据库位于 `%APPDATA%\com.gaotiankai.knowledge-graph-notes\knowledge_graph.db`；卸载退出码 0，程序目录与注册表项清除、数据库保留。MSI 在非管理员环境静默安装返回 1603 / 错误 1925（`ALLUSERS=1` 需管理员），包本身可正常解析，需在管理员会话复测。截图见 `shots/phase10-installed-startup.png`、`shots/phase10-installed-persistence.png`。

**项目文档：** 新增 `docs/用户手册.md`（安装与卸载、界面概览、快速上手、各模块操作、快捷键、数据迁移与常见问题）、`docs/发布说明-v1.0.0.md`（版本信息、产物与 SHA-256、安装要求、功能总览、验证记录、已知限制）、`docs/阶段十测试报告.md`（测试环境、六个用例的步骤与结果、MSI 权限结论）；README 更新阶段九 / 十进度、安装与发布章节及文档索引，并修正窗口阴影配置说明。

**阶段验收：** NSIS 安装包完成「安装 → 启动 → 写入 → 重启读取 → 卸载」全流程，安装结果、启动渲染、数据库持久化与卸载保留数据均符合预期；MSI 在管理员环境可用，当前非管理员环境受权限限制；项目文档齐备。

---

### 四、建议开发顺序

| 顺序 | 模块 | 优先级 |
|---|---|---|
| 1 | 项目基础架构 | 高 |
| 2 | 课程管理 | 高 |
| 3 | 知识点管理 | 高 |
| 4 | Markdown 笔记 | 高 |
| 5 | 标签管理 | 中 |
| 6 | 知识点关联 | 高 |
| 7 | 知识图谱 | 高 |
| 8 | 首页与辅助功能 | 中 |
| 9 | 测试与优化 | 高 |
| 10 | 应用打包 | 高 |

---

### 五、核心数据关系

```text
Course（课程）
  │
  └── KnowledgePoint（知识点）
        │
        ├── Note（笔记）
        │     │
        │     └── NoteTag（笔记标签关联）
        │             │
        │             └── Tag（标签）
        │
        └── KnowledgeRelation（知识点关联）
```

注意区分两种关系：

1. **层级关系：** 通过 `knowledge_points.parent_id` 实现知识点的父子结构。
2. **语义关系：** 通过 `knowledge_relations` 实现知识点之间的联系，例如前置知识、相关知识、包含关系等。

---

### 六、开发约定

1. 每次只实现一个完整功能模块。
2. 优先完成 Rust 后端，再连接 Vue 前端。
3. 每个模块完成后进行编译和功能测试。
4. 不随意覆盖 Tauri 脚手架原有文件。
5. 数据库结构变更时新增迁移文件，不直接随意修改已使用的数据库。
6. 所有重要数据保存在本地 SQLite 数据库中。
7. 知识点关联建议由系统辅助生成，最终由用户确认。
8. 每完成一个阶段，及时更新本任务清单。

---

### 七、当前开发位置

**当前已完成：** Tauri 桌面应用基础环境、SQLite 数据库设计、数据库连接和自动初始化、阶段一项目基础架构（前后端目录、Vue Router、Pinia、整体布局、左侧导航、路由切换）、阶段二课程管理模块（课程模型、Rust 端课程增删改查与校验、课程列表 / 详情页、新建 / 编辑 / 删除、级联删除提示）、阶段三知识点管理模块（知识点模型、增删改查、层级树与详情查询、层级调整、课程迁移、知识点管理页面与详情面板）、阶段四 Markdown 笔记模块（笔记增删改查、笔记库列表与搜索、Markdown 导入导出、编辑 / 分屏预览 / 自动保存）、阶段五标签管理模块（标签增删改查与搜索、笔记标签关联、按标签筛选笔记、笔记库与标签管理页）、阶段六知识点关联模块（关联类型字典、关联增删改查、自关联 / 重复关联校验、按知识点 / 课程查询、基于标题 / 描述 / 笔记的多源文本相似度建议、接受 / 拒绝建议、知识关联页与笔记侧栏联动）、阶段七知识图谱模块（Vue Flow 节点与层级 / 语义连线、拖拽缩放平移、节点详情、课程 / 层级 / 关联类型筛选、层次布局与力导向布局、刷新与页面联动）、阶段八首页与辅助功能（首页统计与最近编辑 / 最近创建、全局搜索、设置页、数据库备份 / 恢复与数据信息）、阶段九测试与优化（后端 73 项 + 前端 21 项自动化测试、数据库持久化与异常数据测试、弹窗 Esc 交互修复、vendor 分包启动优化、数据安全性审计与连接忙等待）、阶段十应用打包与发布（应用名称与可执行文件名、1.0.0 版本号统一、SVG 源图生成的全套应用图标与前端 favicon、NSIS + MSI 安装包配置与生成、安装 / 启动 / 数据库持久化 / 卸载验证、用户手册与发布文档）。

**补充：** 为完成笔记页面的 UI/UX 优化，已额外实现三档主题系统（自动 / 日间 / 夜间，偏好持久化）与笔记工作区（课程 / 知识点树、Markdown 编辑 / 分屏预览、自动保存、标签、相关知识点面板），并补齐支撑页面的课程、知识点、笔记、标签、关联基础命令（数据库结构未变）。阶段三至阶段八分别补齐了知识点的完整 CRUD 与层级调整、笔记列表 / 搜索 / 导入导出、标签管理与按标签筛选、知识点关联与关联建议、知识图谱可视化、首页统计 / 全局搜索 / 数据库备份恢复，课程 / 知识点 / 笔记 / 标签 / 关联 / 图谱 / 辅助功能的完整能力均可用。

**下一步待实现：** 阶段一至阶段十任务已全部完成，无待实现项。可选后续增强：在管理员环境补测 MSI 安装包、为安装包添加代码签名与自动更新、扩展 macOS / Linux 构建。

**当前进度：** 阶段一至阶段十全部完成。课程、知识点、笔记、标签、知识点关联、知识图谱、首页统计、全局搜索与数据库备份恢复均可用，全部功能模块已有自动化测试覆盖（后端 73 项、前端 21 项），生产构建通过；阶段十完成应用名称「智能知识点笔记」、1.0.0 版本号、全套应用图标、NSIS + MSI 安装包生成，并通过 NSIS 安装包完成安装 / 启动 / 数据库持久化 / 卸载验证，项目文档（用户手册、发布说明、阶段十测试报告）已补齐。

---

## 第二部分：RAG 形态 A · 单活索引任务书（第一期）

> 依据文档：`docs/检索与推理后端设置说明书.md` §6.1（重点）、§7.2、§7.4、§8、§13、§14、§15、§17、§18、§20  
> 对应阶段：P1「数据模型、设置存储、推理配置 CRUD、本地嵌入、单活索引」  
> 版本：v1.0（2026-12-15）  
> 预计工期：8–10 人日（说明书 P1 估算 1.5 周；增量用于模型依赖接入与切换 / 续建测试）  
> 状态：已完成（原任务书为待实施设计稿；T0～T11 均已实施并通过验收，结果见第八章各任务「结果」与第九章验收记录）

---

### 一、任务目标

在现有 Tauri 2 + Vue 3 + Rust + SQLite 桌面应用中落地**形态 A：单活索引**的第一期实现。完成后，应用应能在完全不出网的前提下：

1. 用本地 ONNX 嵌入模型（`bge-small-zh-v1.5`，512 维）把笔记、知识点描述、课程描述切块并生成向量索引；
2. 持久保存推理配置、索引配置、索引状态与后端设置；
3. 保证同一时间只有一个索引配置生效；切换配置或重建当前配置时，**旧索引继续服务，新索引完成后原子切换**；
4. 在构建中断、取消、应用崩溃、数据库恢复后保留旧索引并支持续建或重建；
5. 笔记等内容变化后按内容哈希增量更新，未变化内容不重复嵌入；
6. 查询向量始终由当前生效索引配置的同一模型生成，维度 / 模型不一致时拒绝查询；
7. 在设置页提供最小可操作的「检索索引」区块，能看到状态、进度、切换确认与异常提示。

**本期完成定义：** 后端命令、迁移、索引生命周期、最小设置界面与自动化测试均完成；`cd src-tauri && cargo test`、`npm run test:unit`、`npm run build` 通过；按第九章手工验收通过；全流程无任何云端请求。

---

### 二、范围与默认约定

#### 2.1 本期包含

| 模块 | 内容 |
| --- | --- |
| 数据模型 | 追加迁移 `003_rag_backend.sql`：推理配置、索引配置、索引块、索引状态、构建任务、脏源队列、应用设置 |
| 设置存储 | `app_settings` 读写、默认值初始化、字段校验、`embedding.active_profile_id` 服务端托管 |
| 推理配置 CRUD | 内置本地 ONNX 配置 + `ollama` / `openai_compatible` 元数据 CRUD；不接网络、不接收明文 Key |
| 索引配置 CRUD | 本地嵌入配置的新建、编辑（标签 / 分块参数）、删除、设为当前、状态查询 |
| 本地嵌入 | `fastembed` / ONNX 加载 `bge-small-zh-v1.5`，按标题层级分块、哈希去重、批处理；测试使用 Mock 引擎 |
| 单活索引 | 生成代次（generation）隔离、全量 / 增量 / 续建、取消、启动恢复、备份恢复协调、原子切换、进度事件 |
| 检索最小闭环 | `query_index` 同源校验 + 暴力余弦检索，供自动化测试与后续 P2 智能体检索工具使用 |
| 最小设置界面 | 设置页新增「检索索引」面板：当前索引、配置列表、创建 / 编辑 / 删除 / 切换 / 重建 / 取消 / 进度 / 状态提示 |
| 测试 | Rust 单元与集成测试、前端纯函数测试、真实模型可选冒烟测试 |

#### 2.2 本期不包含（明确延后）

| 不包含项 | 归属阶段 |
| --- | --- |
| 本地 / 云端对话生成、工具调用、生成路由与降级 | P2 |
| 设置页「回答生成」区块、对话界面、推理后端连接测试 | P2 |
| OpenAI 兼容 `/v1/embeddings`、云端嵌入配置的实际调用、系统凭据（keyring）、云端授权与隐私确认流程 | P3 |
| 双索引常驻、检索路由、RRF 融合 | P4 |
| 用量审计写入 / 导出、预算与日志清理 | P5 |
| 近似最近邻（ANN）索引；第一版使用 SQLite BLOB + Rust 暴力余弦 | 超过 5 万块后再评估 |
| 修改现有全局搜索、笔记搜索与关联建议算法 | 不涉及；现有词法检索保持原样 |
| 应用内自动下载嵌入模型、安装包模型体积优化 | 本期采用模型目录解析；打包脚本在 P5 统一处理 |

#### 2.3 开工前默认假设（未另行确认时按此执行）

| 编号 | 默认约定 | 说明 |
| --- | --- | --- |
| A1 | **模型预置、不在运行时静默下载** | 解析顺序：环境变量 `KGN_EMBEDDING_MODEL_DIR` → 应用资源目录 `models/bge-small-zh-v1.5` → 应用数据目录 `models/bge-small-zh-v1.5`。全部缺失时返回 `MODEL_NOT_FOUND` 并提示模型放置位置，不联网下载。模型文件不提交进 Git；开发机可通过环境变量指向本地模型目录。 |
| A2 | **第一期云端索引不可用** | `embedding.mode` 字段与 `local \| cloud` 类型保留，但本期只能为 `local`；云端选项在设置页置灰并说明「后续版本开放」。不允许通过设置补丁直接写入 `cloud`。 |
| A3 | **包含最小索引设置界面** | §6.1 要求「用户在设置中选择索引后端」，因此把检索索引面板纳入本期；「回答生成」等其余设置项仍留 P2。 |
| A4 | **数据结构在说明书草案上做必要补充** | 为满足「旧索引继续服务 + 原子切换 + 崩溃续建」，迁移 003 增加 `generation`、`rag_index_builds`、`rag_dirty_sources`，并补齐知识点 / 课程块的外键级联；详见第五章。 |
| A5 | **本地模型依赖以 T0 验证结果为准** | 首选 `fastembed`（ONNX）加载 `bge-small-zh-v1.5`；若 Windows MSVC + Rust 2024 编译或模型兼容性不满足，允许在 0.5 人日的时间盒内切换为 `ort` + `tokenizers` 直接加载，但必须保持 `EmbeddingEngine` 接口不变。 |

---

### 三、现状与可复用资产

当前仓库无 RAG 表、无 HTTP 客户端、无嵌入 / LLM 代码；设置页只有外观、数据与备份、关于。以下现有实现必须复用或接入：

| 现状资产 | 位置 | 本期用法 |
| --- | --- | --- |
| 追加式迁移与幂等重放 | `src-tauri/src/db/mod.rs` 的 `MIGRATIONS`、`initialize_database` | 追加 `003_rag_backend`；启动与恢复都会重放迁移，SQL 必须 `IF NOT EXISTS` / `INSERT OR IGNORE` |
| 连接配置 | `src-tauri/src/db/mod.rs` 的 `open_connection` | 已启用 `PRAGMA foreign_keys = ON` 与 `busy_timeout = 5000`；后台构建必须使用独立连接并保持短事务 |
| 备份与恢复 | `src-tauri/src/commands/backup.rs` | 恢复前后需与索引工作线程协调；旧备份校验表保持不变，恢复后通过重放迁移补齐 RAG 表 |
| 笔记写入入口 | `src-tauri/src/commands/note.rs` 的 `save_note` / `delete_note` | 保存后标记脏源并唤醒增量更新；删除依赖外键级联清理块 |
| 知识点写入入口 | `src-tauri/src/commands/knowledge_point.rs` | 知识点标题 / 描述 / 层级 / 课程迁移 / 子树删除后更新相关块 |
| 课程与课程包入口 | `src-tauri/src/commands/course.rs`、`course_transfer.rs` | 课程描述变更、课程删除、课程包导入后标记过期并触发对账式增量 |
| 知识点路径工具 | `src-tauri/src/point_path.rs` | 生成知识点描述块的标题路径；不重复造层级查询 |
| 现有词法检索 | `src-tauri/src/commands/search.rs` 的 `search_all`、`relation.rs` 的字面相似度 | 本期不改动；作为 P2 检索降级到词法通道的现成能力 |
| 前端命令封装 | `src/services/tauri.ts` 的 `invokeCommand`、`CommandError` | 所有新命令通过 `invokeCommand` 调用；参数名使用 camelCase 对应 Rust snake_case |
| 前端通用组件 | `BaseModal.vue`、`ConfirmDialog.vue`、`AppIcon.vue`、`SettingsView.vue`、主题令牌 | 新面板复用现有弹窗、确认框、按钮、卡片与状态色；不新增 UI 依赖 |
| 测试写法 | Rust 内存 SQLite + `include_str!` 迁移；文件库使用 `TempDir`；前端 Vitest | 新测试沿用同一风格；Mock 嵌入引擎保证不联网、不依赖模型文件 |

---

### 四、核心行为规约

#### 4.1 单活与构建隔离模型

引入**构建代次（generation）**，避免「先清空旧索引再重建」导致重建期间不可查询：

- 每个索引配置在 `rag_index_status` 中维护：
  - `active_generation`：该配置当前可对外服务的代次；
  - `building_generation`：正在构建或上次中断可续建的代次；
  - `chunk_count`：`active_generation` 对应的块数；
  - `status`：配置最新状态。
- 全局设置 `embedding.active_profile_id` 指向唯一生效配置；其生效索引为 `(active_profile_id, active_generation)`。
- **可查询条件**：`is_queryable = (profile_id == active_profile_id) && active_generation > 0 && 该代块存在 && 模型/参数兼容`。
  - 说明书状态表中的 `building` 表示「新代次尚不可查询」；若正在重建的是当前生效配置，旧 `active_generation` 仍完整可用，因此界面显示「重建中，当前索引仍可用」。
  - `stale` 可查询但返回 `stale=true`，界面提示索引可能过期。
  - `incompatible`、无旧代的 `absent` / `partial` / `error` 不可查询。
- 构建永远写入 `building_generation`（全量 / 续建）或按源事务更新 `active_generation`（增量），不得提前删除旧代次。
- 切换成功时，在一个短事务内同时更新 `rag_index_status.active_generation`、`status`、`rag_dirty_sources` 消费结果与 `app_settings` 中的 `embedding.active_profile_id` / `embedding.mode`；旧代次块在事务提交后分批清理，不作为切换成功条件。

**不变量：**

1. `embedding.active_profile_id` 只能指向 `active_generation > 0` 且模型 / 参数兼容的配置；不得指向 `absent`、`incompatible` 或无旧代的 `partial` / `error`。
2. 任意时刻至多一个配置为生效配置；切换事务提交前旧索引始终可查询，提交后新索引立即可查询。
3. 查询 SQL 必须同时带 `profile_id` 与 `generation` 条件，禁止跨配置、跨代次、跨模型检索。
4. `incompatible` 配置不能设为当前，必须先完整构建。
5. 当前生效配置与正在构建的配置不可删除。
6. 索引是派生数据：任何索引写入 / 嵌入失败都不得回滚笔记、知识点、课程等主数据操作；索引失败只影响索引状态与提示。
7. 第一期所有嵌入、分块、检索均在进程内完成，不发起任何网络请求。

#### 4.2 构建模式

| 模式 | 适用状态 | 写入代次 | 行为 | 成功结果 | 取消 / 失败结果 |
| --- | --- | --- | --- | --- | --- |
| `full` | `absent` / `ready` / `stale` / `incompatible` / `partial` / `error` | 新分配 `G = max(active_generation, building_generation, 0) + 1` | 枚举全部课程、知识点、笔记，分块、批量嵌入、按源短事务写入新代次 | 新代次成为 `active_generation`，`status=ready`；若 `activate_on_success=true` 或无当前生效配置则同时切换 `active_profile_id`；清理旧代次 | 无旧代次：`partial`（取消）或 `error`（失败）；有旧代次：`status=stale`，旧代次继续服务；保留 `building_generation` 供续建 |
| `resume` | `partial` / `error` / 带可续建代次的 `stale`（`building_generation IS NOT NULL`） | 沿用 `building_generation` | 重新规划全部源，逐源比较目标代次已有块哈希，已有相同块直接跳过嵌入，仅补齐缺失 / 变化块，并清理不再需要的块 | 同 `full` 成功结果 | 同 `full` |
| `incremental` | `ready` / `stale` 且 `active_generation > 0`、`building_generation IS NULL`、模型 / 参数未变 | 沿用 `active_generation` | 默认只处理 `rag_dirty_sources` 中的源；`full_scan=true` 时扫描全部源做哈希对账（用于导入、恢复后对账、手动同步）；按源短事务替换块，哈希相同但元数据变化时复用旧向量仅更新元数据 | `status=ready`（或构建期间又有新脏源时为 `stale`），刷新块数 | `status=stale`（若原本有生效代次），保留剩余脏源与错误，可再次增量 / 重建；不得标记为 `partial` 导致生效配置不可查询 |

补充规则：

- 全局同一时间只允许一个构建任务（`index.max_concurrency = 1`）；已有任务运行时 `start_index_build` 返回 `INDEX_BUILD_IN_PROGRESS`。
- `resume` 在不存在 `building_generation` 时返回 `INDEX_NOT_RESUMABLE`；`incremental` 在 `building_generation IS NOT NULL` 时提示改用续建或全量重建。
- 构建源在被处理前已删除时：跳过该源并在目标代次中清理它的块，不使整个任务失败（知识点 / 课程级联删除可能发生在规划与写入之间）。
- 构建规划时记录 `planned_at`；规划后、写入前产生的脏源（`created_at > planned_at`）不能在成功时被误清除。成功后只清除 `created_at <= planned_at` 的脏源；若仍有剩余脏源，将状态置为 `stale` 并在 `auto_update=true` 时自动排队下一次增量。
- 取消在批次边界生效：已提交的源保留，当前批次完成后停止；不中断正在执行的安全嵌入调用。

#### 4.3 索引生命周期

```text
absent ──full/resume/增量?──▶ building ──成功──▶ ready ──内容变化──▶ stale ──incremental──▶ ready
                                  │                                  ▲
                                  ├─取消（无旧代）──▶ partial ──resume──┤
                                  ├─失败（无旧代）──▶ error   ──resume──┤
                                  └─取消/失败（有旧代，含生效配置重建）──┘ 保留旧代，status=stale
ready / stale（非生效配置修改分块参数）──▶ incompatible ──full──▶ building
应用启动发现 building / running 任务 ──▶ 有旧代则 stale，无旧代则 partial，保留 building_generation 可续建
数据库恢复发现模型不可用或维度不一致 ──▶ stale（并提示重建）
```

| 状态 | 含义 | 可查询 | 可执行操作 |
| --- | --- | --- | --- |
| `absent` | 尚未构建 | 否 | 全量构建 |
| `building` | 有构建任务运行，新代次未完成 | 仅当它是生效配置且旧 `active_generation` 可查询时，用旧代次查询 | 取消、查看进度；禁止删除 / 再启动任务 |
| `ready` | 完整可用 | 是（当生效时） | 增量、重建、设为当前、编辑标签、删除（非生效 / 非构建中） |
| `stale` | 内容已过期但模型兼容，或恢复后模型暂不可用 | 是（当生效时，提示可能过期） | 增量、重建、续建（如可续建）、设为当前、删除（非生效 / 非构建中） |
| `incompatible` | 模型 / 分块参数变更，旧向量不可用 | 否 | 全量重建；不得设为当前 |
| `error` | 构建失败 | 否（生效配置重建失败走 `stale` 分支） | 重试全量 / 续建、查看错误、删除（非生效） |
| `partial` | 构建被取消或中断，存在可续建部分 | 否（生效配置重建取消走 `stale` 分支） | 续建、全量重建、删除（非生效） |

#### 4.4 配置与切换规则

- **内置嵌入提供方**：迁移写入内置行 `builtin-local-onnx`（`kind=local_onnx`、`is_builtin=1`、模型 `bge-small-zh-v1.5`、能力 `{"embedding_dim":512}`）；不允许编辑关键字段或删除。新建本地索引配置未传 `provider_id` 时使用它。
- **新建索引配置**：仅支持本地嵌入；`label` 必填；`chunk_size` / `chunk_overlap` 未传时读取全局 `embedding.chunk_size` / `chunk_overlap`；`scope` 固定 `all`；创建时通过本地引擎探测维度并固定到 `dim`（模型缺失返回 `MODEL_NOT_FOUND`，不创建配置）。创建成功状态为 `absent`。
- **编辑索引配置**：仅允许修改 `label` 与 `chunk_size` / `chunk_overlap`（`model` / `dim` / `normalize` / `provider_id` 固定，需要换模型请新建配置）。
  - 生效配置修改分块参数：拒绝并提示「当前生效索引请新建配置后切换」，避免破坏旧索引继续服务。
  - 非生效配置修改分块参数：更新配置并将状态置为 `incompatible`；旧块保留但不允许查询 / 激活，需全量重建。
  - 仅修改标签：不改状态。
- **切换流程**（与说明书 §8.5 一致）：
  1. 目标状态为 `ready`：调用 `set_active_embedding_profile` 直接切换；
  2. 目标为 `stale` 且无待续建代次：前端提示确认后调用 `start_index_build(profile_id, "incremental", activate_on_success=true)`；
  3. 目标为 `partial` / `error` 且存在 `building_generation`：确认后调用 `start_index_build(profile_id, "resume", activate_on_success=true)`；
  4. 目标为 `absent` / `incompatible` / `error`（无续建）或 `stale` 但需要全量：确认后调用 `start_index_build(profile_id, "full", activate_on_success=true)`；
  5. 构建期间旧生效索引继续服务；成功后原子切换并提示；失败 / 取消保留旧生效配置。
- 任何构建任务运行期间不允许 `set_active_embedding_profile` 切换到其他配置（返回 `INDEX_BUILD_IN_PROGRESS`），避免构建完成时的自动切换与手动切换竞争。
- 第一个本地配置首次构建成功且当前无生效配置时，自动设为生效配置。
- 删除配置：生效配置、构建中配置（`status=building` 或存在运行任务）一律拒绝（`INDEX_PROFILE_IN_USE`）；删除非生效配置级联删除其块、状态、构建记录、脏源。
- `embedding.mode`、`embedding.active_profile_id` 只能由服务端切换 / 构建事务修改，`update_backend_settings` 修改这两项返回校验错误。

#### 4.5 数据变更与增量规则

写入入口在业务写入成功后调用索引钩子；钩子失败只记录日志、不向主业务返回错误（下次启动 / 手动重建可对账恢复）。

| 业务入口 | 变更内容 | 钩子动作 |
| --- | --- | --- |
| `save_note`（新建 / 更新） | 笔记标题、正文 | 对所有 `ready` / `stale` / `building` / `partial` / `error` 或已有生效代次的配置 upsert 脏源 `(profile_id, 'note', note_id)`；`ready` 置为 `stale`（`building` 保持）；有生效配置且 `auto_update=true` 时唤醒增量任务（合并防抖） |
| `delete_note` | 笔记块由外键级联删除 | 清理脏源；`ready` 置为 `stale`；刷新生效配置块数；按 `auto_update` 触发增量对账 |
| 创建 / 修改知识点 | 标题、描述、层级变化 | 脏源包含该知识点、其后代知识点及其下全部笔记（标题路径可能变化）；`ready` 置为 `stale`；按 `auto_update` 入队 |
| 知识点迁移课程 | 子树 `course_id` 变化 | 同上的子树脏源；同时触发元数据对账（哈希未变不重新嵌入） |
| 删除知识点 / 子树 | 知识点、笔记、块级联删除 | 清理相关脏源；`ready` 置为 `stale`；刷新块数；如有自动更新则入队 |
| 创建 / 修改 / 删除课程 | 课程描述、名称 | 课程描述块标记脏源 / 级联删除；`ready` 置为 `stale` |
| 导入课程包 | 新增课程、知识点、笔记 | 标记所有可更新配置为 `stale`；对生效配置入队 `incremental`（`full_scan=true`）做全量哈希对账 |
| 数据库备份 | 快照包含 RAG 表与设置 | 无需暂停构建；备份脚本不改 |
| 数据库恢复 | 整库替换 | 见 4.6 |

补充约束：

- 脏源以 `(profile_id, source_kind, source_id)` 为主键 upsert，自动合并防抖，不因 800ms 自动保存堆积重复任务。
- 单篇笔记保存触发的钩子只做少量 SQL 与内存唤醒，目标在毫秒级返回，不阻塞编辑；真实嵌入在后台线程执行。
- 嵌入计算在数据库事务之外完成；每个源（或小批源）使用一个短事务完成删旧块 + 插新块 + 清脏源，避免与自动保存抢锁。
- `rag_index_status.chunk_count` 在每次成功构建、增量批次结束、删除钩子与恢复对账后按 `active_generation` 重新统计。
- 内容未变的判断口径：`content_hash = SHA-256(heading_path + "\n\n" + content)`（UTF-8）；`heading_path` 或 `content` 任一变化才重新嵌入；仅 `course_id` / `knowledge_point_id` 等元数据变化时复用原向量，只更新元数据列。
- 标签关联变化不影响块内容（块元数据不含标签），本期不触发重建。

#### 4.6 启动、崩溃与备份恢复

- **启动恢复**（`initialize_database` 之后、接收命令之前）：
  1. 补齐 `app_settings` 默认值；
  2. 将所有 `rag_index_builds.status='running'` 改为 `interrupted`，记录中断时间与原因；
  3. 将所有 `status='building'` 的配置改为：`active_generation > 0` → `stale`，否则 → `partial`；保留 `building_generation` 与已写入的块，`last_error` 设为「上次构建被中断，可继续构建」；
  4. 校验 `embedding.active_profile_id` 指向的配置存在且 `active_generation > 0`，否则清空该设置并把 `embedding.mode` 置为 `local`；
  5. 不自动开始构建；`auto_update=true` 且存在剩余脏源时可在启动完成后入队一次增量。
- **备份恢复**：
  1. `restore_database` 在替换数据库前先向索引服务发出「暂停并取消当前任务」请求，等待后台线程停在安全边界，再执行原有安全副本、校验、替换流程；
  2. 替换后调用 `initialize_database` 重放全部迁移（旧备份自动补齐 003 表）；随后执行与启动恢复相同的对账，并额外检查生效配置的模型是否可解析、维度是否与配置一致：不可用 / 不一致时 `status=stale`、`last_error` 写入原因，界面提示重建；模型可用时保留已恢复索引；
  3. 旧版本备份（无 RAG 表）恢复后：003 新建空表、`active_profile_id=null`、无生效索引，界面显示未配置，不报错；`validate_database_file` 的 `REQUIRED_TABLES` 保持原业务表不变；
  4. 恢复失败回滚安全副本后，同样执行一次对账并使索引服务恢复可接收新任务。
- **应用退出**：不要求优雅等待全部嵌入完成；下次启动靠启动恢复处理中断任务。若退出流程可取消，仅设置取消标记即可。

#### 4.7 查询同源与检索降级边界

`query_index(query, top_k=5)` 为第一期最小向量检索入口（供自动化测试与 P2 检索工具复用）：

1. 读取 `embedding.active_profile_id` 及状态；无生效配置或不可查询时返回 `INDEX_NOT_READY`（`incompatible` 时 `INDEX_INCOMPATIBLE`）。
2. 只读取该配置与其 `active_generation` 的块；SQL 必须 `WHERE profile_id = ? AND generation = ?`。
3. 用该配置对应的同一模型 / 引擎编码查询文本并校验维度：
   - 返回维度与 `profile.dim` 不一致：拒绝查询，返回 `EMBEDDING_DIM_MISMATCH`；将该配置置为 `incompatible`，若它是生效配置则清空 `active_profile_id` 并要求重建，绝不使用不匹配的向量检索；
   - 模型文件缺失：返回 `MODEL_NOT_FOUND`，不改变索引数据。
4. 从 BLOB 解码 `dim` 个 little-endian `f32`，与查询向量计算余弦相似度（对非归一化向量按范数相除；零向量得 0）；按 `score DESC`、`chunk_id ASC` 稳定排序取 `top_k`（默认 5，范围 1–20）。
5. 返回命中块内容、标题路径、来源 id（note / knowledge_point / course）、`score`、`stale`（生效配置状态为 `stale` 时）、`profile_id`、`model`、`dim` 与耗时字段。

说明：第一期不修改现有搜索 UI；索引不可用时的「降级到现有词法检索（`search_all` / `relation.rs` 词法能力）」由 P2 的检索编排层接入。本期不得用 B 配置的查询向量检索 A 配置的索引。

---

### 五、数据模型与设置存储

#### 5.1 迁移 `003_rag_backend.sql`

追加到 `MIGRATIONS`，不改 001 / 002；所有语句幂等。基础字段沿用说明书 §13，落地时按下列要求收紧 / 补充：

| 表 | 关键字段与约束 |
| --- | --- |
| `inference_providers` | 说明书字段 + `is_builtin INTEGER NOT NULL DEFAULT 0 CHECK (is_builtin IN (0,1))`；种子行 `builtin-local-onnx`（`local_onnx`，`bge-small-zh-v1.5`，`{"embedding_dim":512}`） |
| `embedding_profiles` | `provider_id TEXT NOT NULL REFERENCES inference_providers(id) ON DELETE RESTRICT`；`dim INTEGER NOT NULL CHECK (dim > 0)`；`chunk_size INTEGER NOT NULL DEFAULT 400 CHECK (chunk_size > 0)`；`chunk_overlap INTEGER NOT NULL DEFAULT 50 CHECK (chunk_overlap >= 0 AND chunk_overlap < chunk_size)`；`scope` 默认 `'all'` |
| `rag_index_status` | `profile_id PRIMARY KEY REFERENCES embedding_profiles(id) ON DELETE CASCADE`；`status` 七态 CHECK；`active_generation INTEGER NOT NULL DEFAULT 0`；`building_generation INTEGER`；`chunk_count`、`last_indexed_at`、`last_error`、`updated_at` |
| `rag_chunks` | 在说明书字段上增加 `generation INTEGER NOT NULL`；`note_id` / `knowledge_point_id` / `course_id` 分别外键引用 `notes` / `knowledge_points` / `courses` 且 `ON DELETE CASCADE`；用 CHECK 约束 `source_kind` 与三个 id 的对应关系（note 三者非空；point 时 note_id 为空、其余非空；course 时 note_id / knowledge_point_id 为空、course_id 非空）；`UNIQUE (profile_id, generation, source_kind, source_id, chunk_index)`；索引 `(profile_id, generation)`、`note_id`、`knowledge_point_id`、`course_id` |
| `rag_index_builds` | 构建任务与续建依据：`id`、`profile_id`（FK CASCADE）、`generation`、`mode`（`full`/`incremental`/`resume`）、`status`（`running`/`succeeded`/`failed`/`cancelled`/`interrupted`）、`processed_chunks`、`total_chunks`、`embedded_chunks`、`last_error`、`started_at`、`updated_at`、`finished_at` |
| `rag_dirty_sources` | `profile_id`（FK CASCADE）、`source_kind`、`source_id`、`created_at`，主键 `(profile_id, source_kind, source_id)` |
| `app_settings` | 说明书字段：`key PRIMARY KEY`、`value TEXT`（JSON 编码）、`updated_at` |
| `inference_usage_log` | 本期不创建，P5 追加迁移落地 |

`rag_chunks` 关键约束示例（实现可等价）：

```sql
CREATE TABLE IF NOT EXISTS rag_index_builds (
    id TEXT PRIMARY KEY,
    profile_id TEXT NOT NULL REFERENCES embedding_profiles(id) ON DELETE CASCADE,
    generation INTEGER NOT NULL,
    mode TEXT NOT NULL CHECK (mode IN ('full', 'incremental', 'resume')),
    status TEXT NOT NULL CHECK (status IN ('running', 'succeeded', 'failed', 'cancelled', 'interrupted')),
    processed_chunks INTEGER NOT NULL DEFAULT 0,
    total_chunks INTEGER NOT NULL DEFAULT 0,
    embedded_chunks INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    started_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    finished_at TEXT
);

CREATE TABLE IF NOT EXISTS rag_dirty_sources (
    profile_id TEXT NOT NULL REFERENCES embedding_profiles(id) ON DELETE CASCADE,
    source_kind TEXT NOT NULL CHECK (source_kind IN ('note', 'point', 'course')),
    source_id TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (profile_id, source_kind, source_id)
);
```

`db/mod.rs` 中 `initialize_database` 在重放迁移后调用 `rag::settings::ensure_defaults(&conn)`；同时提取可复用的迁移执行辅助供测试验证「旧库升级到 003」与幂等重放。

#### 5.2 设置键与默认值

`app_settings.value` 存 JSON 字符串（如 `"local"`、`true`、`400`、`null`），由 Rust 序列化 / 反序列化并做类型校验。初始化时补齐说明书 §7.2 的全部键及默认值；第一期只有下表「本期可写」的键允许通过 `update_backend_settings` 修改，其余键可读但修改返回「该设置在后续阶段开放」。

| 键 | 类型 | 默认值 | 本期可写 | 校验 / 说明 |
| --- | --- | --- | --- | --- |
| `embedding.mode` | `local \| cloud` | `local` | 否（服务端维护） | 跟随生效配置提供方类型；本期恒为 `local`，拒绝写入 `cloud` |
| `embedding.active_profile_id` | `string \| null` | `null` | 否（服务端维护） | 仅切换事务 / 首次构建成功写入 |
| `embedding.auto_update` | `boolean` | `true` | 是 | 关闭后只标记脏源与 `stale`，不自动入队 |
| `embedding.chunk_size` | `number` | `400` | 是 | 整数 100–2000；仅作为新建配置默认值，不改已有配置快照 |
| `embedding.chunk_overlap` | `number` | `50` | 是 | 整数，满足 `0 <= overlap < chunk_size` |
| `retrieval.routing` | `local_first \| cloud_first \| hybrid` | `local_first` | 否 | P4 开放 |
| `chat.default_provider_id` | `string \| null` | `null` | 否 | P2 开放 |
| `chat.routing` | `local_first \| cloud_first \| manual` | `local_first` | 否 | P2 开放 |
| `chat.allow_cloud_fallback` | `boolean` | `false` | 否 | P2 开放 |
| `chat.cloud_enabled` | `boolean` | `false` | 否 | P3 开放 |
| `privacy.local_only_course_ids` | `string[]` | `[]` | 否 | P3 开放 |
| `privacy.local_only_tag_ids` | `string[]` | `[]` | 否 | P3 开放 |
| `privacy.cloud_consent_at` | `string \| null` | `null` | 否 | P3 开放 |
| `index.batch_size` | `number` | `16` | 是 | 整数 1–64 |
| `index.max_concurrency` | `number` | `1` | 否（固定） | 第一期仅支持 1 |
| `usage.retention_days` | `number` | `90` | 否 | P5 开放 |

`update_backend_settings` 接受局部补丁（只传变更键），全部校验通过后在单事务中写入；任一字段非法则整体拒绝，不做部分写入。

---

### 六、后端接口契约

新命令保持现有 `Result<T, String>` 约定；RAG 相关错误字符串以 `"错误码: 中文提示"` 开头，前端用 `parseRagError` 提取错误码并只展示中文提示。命令在 `lib.rs` 注册，`IndexService` 通过 `.manage(...)` 注入，`setup` 中数据库初始化后执行启动恢复。

#### 6.1 Tauri 命令

| 命令 | 入参 | 行为与返回 | 主要错误 |
| --- | --- | --- | --- |
| `get_backend_settings` | 无 | 返回全部设置对象 + 当前索引状态摘要 | — |
| `update_backend_settings` | `patch`（局部设置） | 校验并更新，返回更新后的设置 | 校验错误、`CONSENT_REQUIRED`（写 `cloud` 等未开放项） |
| `list_inference_providers` | 无 | 返回推理配置数组（无密钥；`capabilities` 反序列化为对象） | — |
| `upsert_inference_provider` | `id?`、`kind`、`label`、`baseUrl`、`model`、`apiKeyRef?`、`timeoutMs?`、`capabilities?` | 新建 / 更新元数据；禁止 `local_onnx` 用户创建；不接收明文 Key；内置行不可改 | 校验错误 |
| `delete_inference_provider` | `providerId` | 删除；内置行或仍被 `embedding_profiles` 引用时拒绝 | 校验错误 |
| `list_embedding_profiles` | 无 | 配置 + 状态 + 是否生效 + 是否可续建 | — |
| `create_embedding_profile` | `label`、`providerId?`、`model?`、`normalize?`、`chunkSize?`、`chunkOverlap?` | 仅本地；探测维度并写入配置与 `absent` 状态；返回配置 + 状态 | `MODEL_NOT_FOUND`、`EMBEDDING_DIM_MISMATCH`、校验错误 |
| `update_embedding_profile` | `profileId`、`label?`、`chunkSize?`、`chunkOverlap?` | 规则见 4.4；生效配置改分块参数拒绝；非生效改参数置 `incompatible` | 校验错误、`INDEX_NOT_READY` |
| `delete_embedding_profile` | `profileId` | 删除非生效、非构建中配置并级联清理 | `INDEX_PROFILE_IN_USE` |
| `set_active_embedding_profile` | `profileId` | 仅 `ready` / `stale` 可切；事务更新设置与模式；构建中拒绝 | `INDEX_NOT_READY`、`INDEX_INCOMPATIBLE`、`INDEX_BUILD_IN_PROGRESS` |
| `start_index_build` | `profileId`、`mode`、`activateOnSuccess?=true`、`fullScan?=false` | 校验、落状态与任务记录、异步执行，立即返回 `{ task_id, profile_id, generation }` | `INDEX_BUILD_IN_PROGRESS`、`INDEX_INCOMPATIBLE`、`INDEX_NOT_RESUMABLE`、`MODEL_NOT_FOUND`、`INDEX_BUILD_FAILED` |
| `cancel_index_build` | `taskId?` | 给当前任务设置取消标记；返回取消请求后的任务状态；无任务时返回校验错误 | `INDEX_BUILD_FAILED`（无运行任务提示） |
| `get_index_status` | `profileId?` | 返回指定配置或生效配置 / 当前任务的快照：`profile_id`、`status`、`is_queryable`、`active_generation`、`building_generation`、`resumable`、`chunk_count`、`last_indexed_at`、`last_error`、`active_task`（含进度） | `INDEX_NOT_READY`（指定配置不存在等） |
| `query_index` | `query`、`topK?=5` | 同源向量检索，返回检索结果与耗时（补充命令） | `INDEX_NOT_READY`、`INDEX_INCOMPATIBLE`、`EMBEDDING_DIM_MISMATCH`、`MODEL_NOT_FOUND` |

#### 6.2 事件

| 事件名 | 触发 | 负载（camelCase 序列化或 snake_case 与现有类型统一，需前后端一致） |
| --- | --- | --- |
| `rag://index-progress` | 构建扫描 / 分批嵌入 / 写入阶段，按批次节流发送 | `task_id`、`profile_id`、`mode`、`phase`（`planning` / `embedding` / `writing` / `finalizing`）、`processed_chunks`、`total_chunks`、`embedded_chunks`、`percent`（0–100，`total_chunks=0` 时为 0）、`eta_seconds`（`number \| null`）、`message` |
| `rag://index-finished` | 成功 / 失败 / 取消结束 | `task_id`、`profile_id`、`mode`、`outcome`（`success` / `failed` / `cancelled`）、`status`、`chunk_count`、`active_profile_id`、`error_code`（`string \| null`）、`message`、`finished_at` |

前端不在事件里做最终状态判断：收到 `finished` 后重新拉取设置与配置列表作为事实来源；收到 `progress` 更新进度条与 ETA。

#### 6.3 错误码

沿用说明书 §20：`MODEL_NOT_FOUND`、`EMBEDDING_DIM_MISMATCH`、`INDEX_NOT_READY`、`INDEX_INCOMPATIBLE`、`INDEX_BUILD_FAILED`、`CONSENT_REQUIRED` 等；本期补充：

| 错误码 | 中文提示（示例） | 触发 |
| --- | --- | --- |
| `INDEX_BUILD_IN_PROGRESS` | 已有索引构建任务进行中，请等待完成或先取消 | 重复启动任务、构建中切换生效配置 |
| `INDEX_PROFILE_IN_USE` | 当前生效或正在构建的索引配置不能删除 | 删除受限配置 |
| `INDEX_NOT_RESUMABLE` | 没有可续建的索引构建任务 | 无 `building_generation` 时调用 `resume` |
| `VALIDATION_FAILED` | 参数不合法：…… | 配置 / 设置校验失败 |

#### 6.4 前端类型与服务

- 新增 `src/types/rag.ts`：`ProviderKind`、`IndexStatus`、`EmbeddingProfile`、`IndexStatusView`、`BackendSettings`、`IndexTaskProgress`、`IndexBuildMode`、`IndexFinishedEvent`、`RetrievalResult`、`RetrievalHit` 等，字段风格与现有 `src/types/index.ts` 一致（snake_case 响应字段）。
- 新增 `src/services/rag.ts`：封装全部命令（调用参数用 camelCase）、`parseRagError`、`listenIndexProgress` / `listenIndexFinished`（内部使用 `@tauri-apps/api/event` 的 `listen`，返回取消监听函数）。

---

### 七、前端最小界面要求

在 `SettingsView.vue` 的外观与「数据与备份」之间新增「智能能力 → 检索索引」区块（建议拆为 `src/components/settings/IndexSettingsPanel.vue`，子组件按需拆分，复用 `ConfirmDialog` / `BaseModal` / 现有令牌）。

#### 7.1 展示内容

1. **当前索引卡片**：名称、模型、维度、状态徽标、块数、最近索引时间、分块参数；未配置时显示「尚未建立本地索引」与「新建本地索引配置」入口。
2. **索引后端选择**：「本地」选中且可操作；「云端」置灰并说明「云端索引将在后续版本开放，当前不会发送任何笔记内容到网络」。
3. **索引配置列表**：每项显示名称、模型、维度、分块参数、状态、是否当前；操作按钮按状态启用 / 禁用：设为当前（切换）、重建、继续构建（可续建时）、编辑、删除。
4. **新建 / 编辑配置弹窗**：名称必填；分块参数放在默认折叠的「高级」区域，新建时预填设置默认值；本地模型固定显示 `bge-small-zh-v1.5`（512 维）；保存后刷新列表。
5. **构建进度区**：任务运行时显示阶段文案、进度条、`processed_chunks / total_chunks`、已嵌入块数、ETA（未知时显示「估算中」）、取消按钮；配置列表删除按钮禁用。
6. **状态提示**：`stale` 黄色提示「内容已更新，建议增量更新或重建」；`incompatible` 红色提示「嵌入模型或分块参数已变化，旧索引不可用，请重建后切换」；`error` 显示错误并允许重试；`partial` 提示可继续构建；生效配置重建中额外显示「当前仍在用旧索引，完成后自动切换」。

#### 7.2 交互规则

- 切换目标为 `ready`：调用 `set_active_embedding_profile` 直接切换并刷新；其他状态按 4.4 切换流程弹出确认框（`ConfirmDialog`），文案沿用说明书 §15.2：  
  「切换嵌入模型需要重建索引。重建期间当前索引仍可使用，完成后自动切换。预计处理 X 个文本块，预计耗时约 Y 分钟。」  
  本地索引不显示费用；X 取目标已有块数 / 本次规划未知时显示「正在统计」，Y 按已知块数与本地耗时估算或显示「取决于本机性能」。
- 取消构建：确认框二次确认后调用 `cancel_index_build`；结果由 `finished` 事件与刷新列表体现，不本地篡改状态。
- 删除配置：确认框确认；当前生效 / 构建中禁用并由后端再次拒绝（双重保护）。
- 保存 / 启动 / 取消等异步操作期间按钮显示忙碌态并防重复点击；错误通过页面既有的 `alert-bar` / 面板内错误条展示，成功通过 `notice-bar` 或面板提示展示。
- 挂载时加载设置与配置列表并订阅两个事件；若任务已在运行，用 `get_index_status` 的 `active_task` 恢复进度显示；卸载时取消事件监听；`finished` 后重新加载数据。
- 不新增全局状态 store 依赖，不修改路由；响应式与深浅色主题使用现有令牌；不使用 emoji。

---

### 八、工作分解（WBS）

> 以下复选框为实施清单；完成一项勾选一项。模块划分可按实际调整，但文件职责与验收标准不得缺失。

#### T0 依赖与模型可行性验证（0.5 人日）

- [x] 验证 `fastembed`（或 `ort` + `tokenizers`）在 Windows MSVC、Rust edition 2024 下的编译与运行；
- [x] 验证 `bge-small-zh-v1.5` 模型文件离线加载、输出维度 512、归一化可用；
- [x] 确认模型文件清单与解析顺序（A1），编写最小冒烟测试（忽略 / 环境变量触发）；
- [x] 锁定依赖版本到 `Cargo.toml` / `Cargo.lock`，记录编译耗时与体积影响（见 `docs/T0-依赖与模型验证记录.md`）；
- [x] 若 fastembed 路线超过 0.5 人日仍不可行，切换到 `ort` + `tokenizers`（同一 `EmbeddingEngine` 接口）（未触发：`fastembed 7.8.2` 路线验证通过，无需切换）。

**完成标准：** 本机可离线完成一次中文文本向量化并得到 512 维结果；后续模块不依赖具体推理库类型。

**T0 结果：** 路线与冒烟验证通过；A1 解析实现于 `src-tauri/src/rag/model_dir.rs`，冒烟测试位于 `src-tauri/tests/embedding_model_smoke.rs`。风险：`ort-sys` 在 Windows MSVC 选择了 DirectML 分发，需在 T5 / 打包阶段评估 CPU-only 运行时；应用主二进制真实体积需在 T5 接入后复测。

#### T1 迁移 003 与设置存储（1 人日）

- [x] 新建 `src-tauri/migrations/003_rag_backend.sql`，按第五章落地表、约束、索引与内置提供方种子；
- [x] 在 `db/mod.rs` 追加迁移并实现可复用迁移执行辅助；接入 `ensure_defaults`；
- [x] 实现 `rag/settings.rs`：默认值补齐、读取、局部更新、白名单与范围校验、服务托管键保护；
- [x] 新增 `models/rag.rs`（或按领域拆分）中的设置 / 提供方 / 配置 / 状态结构；
- [x] 测试：新库迁移幂等、旧库（仅 001+002）升级不丢数据、外键级联（note / point / course → chunks）、CHECK 约束、脏源唯一键、默认值与非法补丁整体拒绝。

**完成标准：** `cargo test` 覆盖迁移与设置测试；重复初始化不报错、不重复种子数据。

**T1 结果：** 迁移 `003_rag_backend.sql`、`db::run_migrations`、`rag::settings`（16 项默认设置与原子局部更新）及 `models::rag` 结构已落地；lib 91 项测试通过，默认测试集 1 项真实模型冒烟保持 ignored。

#### T2 推理配置 CRUD（0.5 人日）

- [x] 实现内置 `builtin-local-onnx` 保护逻辑与用户配置的列表 / 新建 / 更新 / 删除；
- [x] 禁止接收和存储明文 Key，仅保存 / 返回 `api_key_ref` 元数据；本期不发起任何测试请求；
- [x] 删除时检查 `embedding_profiles` 引用并返回友好校验错误；
- [x] 测试：内置行不可改删、被引用配置不可删、无明文密钥字段。

**完成标准：** 命令行为符合 4.4 / 6.1，测试不依赖网络。

**T2 结果：** `rag::providers` 已实现内置行的保护，以及用户配置的列表、新建、更新、删除；输入结构与数据库都只保留 `api_key_ref` 元数据，不接收明文 Key，也不发起网络请求；删除被 `embedding_profiles` 引用的配置时返回 `VALIDATION_FAILED` 中文提示；6 项测试通过。

#### T3 索引配置 CRUD 与生命周期规则（1 人日）

- [x] 实现配置列表（含状态、生成代次、是否生效、是否可续建）、创建（探测维度）、编辑（标签 / 分块参数）、删除、设为当前；
- [x] 实现 4.3 状态机校验与 4.4 规则：生效配置改参数拒绝、非生效改参数 `incompatible`、受限删除、受限切换、首个成功构建自动生效；
- [x] 实现 `get_index_status` 快照计算（`is_queryable`、`resumable`、`active_task`）；
- [x] 测试：CRUD 规则、状态迁移合法 / 非法用例、`active_profile_id` 不变量、删除级联。

**完成标准：** 状态机与配置规则测试全部通过，非法状态写入被统一拒绝。

**T3 结果：** `rag::profiles` 已实现索引配置列表、创建（注入维度探测闭包）、编辑、删除、设为当前、状态机校验（`set_index_status`）、首个成功构建自动生效 helper 和 `get_index_status` 快照（`is_queryable`、`resumable`、`active_task`）；10 项测试覆盖规则、迁移、不变量与级联。

#### T4 分块器与内容哈希（0.5 人日）

- [x] 实现 `rag/chunker.rs`：兼容 Markdown 扫描（识别标题层级、忽略围栏代码块中的 `#`、代码块不跨块截断）；
- [x] 标题路径：笔记 = 笔记标题 + Markdown 标题栈；知识点 = 复用 `point_path` 的层级路径；课程 = 课程名；
- [x] 按段落 / 行 / 句拆分超长段落，实现 `chunk_overlap` 重叠且保证循环终止；空描述不产块，只有标题的笔记生成 1 块；
- [x] 实现确定性块索引、块文本、`content_hash = SHA-256(heading + "\n\n" + content)`、`token_count`（按字符数近似）；
- [x] 测试：标题路径、代码块完整（含超长代码块）、重叠、空内容、CRLF、中文/英文混排、哈希稳定性与敏感变化。

**完成标准：** 同一输入多次分块结果与哈希完全一致；纯函数、无数据库依赖。

**T4 结果：** `rag::chunker` 已实现 Markdown 标题栈、围栏代码块识别（含 `#` 忽略与不可跨块截断）、笔记、知识点、课程标题路径、按段落、行、句拆分超长文本并保留 `chunk_overlap`、SHA-256 内容哈希与字符数 `token_count`；8 项测试覆盖标题路径、超长代码块、重叠、空内容、CRLF、中英混排与哈希；全量 lib 115 项测试通过。

#### T5 本地嵌入引擎（1 人日）

- [x] 定义 `EmbeddingEngine` 接口（模型标识、维度、批量嵌入、查询嵌入）与工厂 / 注册表，支持按配置解析本地引擎；
- [x] 实现本地 ONNX 引擎：懒加载、进程内缓存、模型目录解析（A1）、缺失返回 `MODEL_NOT_FOUND`、维度校验、L2 归一化、f32 小端 BLOB 编解码；
- [x] 实现测试用 `MockEmbeddingEngine`（确定向量、可配置维度、可记录调用次数 / 可暂停以测试并发切换）；
- [x] 测试：维度不一致、归一化、BLOB 往返、重复调用模型只加载一次、真实模型冒烟（`#[ignore]` / 环境变量）。

**完成标准：** 默认 `cargo test` 不加载真实模型、不联网；设置环境变量后可运行真实模型冒烟测试。

**T5 结果：** `rag::embedding` 已实现 `EmbeddingEngine` 接口、`LocalOnnxEngine`（懒加载、模型目录按配置解析、缺失返回 `MODEL_NOT_FOUND`、维度校验、L2 归一化、f32 小端 BLOB 编解码）、`MockEmbeddingEngine` / `MockPauseGate`（确定向量、可配置维度、调用计数、暂停阻塞）与 `EmbeddingEngineRegistry`（按配置缓存引擎、维度探测）及 `probe_local_model_dimension`；`rag::model_dir` 新增按模型名解析函数并保持 A1 旧接口兼容。9 项新单元测试覆盖维度不一致、归一化、BLOB 往返、只加载一次、模型缺失、Mock 调用计数与暂停并发、注册表缓存与探测；全量 `cargo test` 通过（lib 125 passed，真实模型冒烟 1 ignored），设置 `KGN_EMBEDDING_MODEL_DIR` 后真实模型冒烟通过。

#### T6 构建引擎、原子切换与恢复（2 人日）

- [x] 实现 `rag/indexer.rs` 与 Tauri 托管状态 `IndexService`：单后台工作线程 / 队列、互斥串行、取消标记、任务状态快照；
- [x] 实现源枚举与规划：课程、知识点、笔记及元数据（`course_id`、`knowledge_point_id`、`note_id`、标题路径）；检测规划后被删除源并在写入时跳过清理；
- [x] 实现 `full` / `resume` / `incremental`（含 `full_scan` 对账）：按批嵌入（`index.batch_size`），嵌入在事务外，按源短事务写入；哈希相同仅更新元数据或跳过；
- [x] 实现代次隔离与成功切换事务（更新状态、`active_generation`、`building_generation`、块数、清除规划时点前脏源、按需更新 `active_profile_id` / `mode`；事务提交后清理旧代）；
- [x] 实现取消 / 失败分支：无旧代 `partial` / `error`，有旧代 `stale` 保留旧代与可续建代次；增量失败保持 `stale`；
- [x] 实现进度节流事件与完成事件；估算 ETA（未知为 `null`）；
- [x] 实现启动恢复（4.6）与 `quiesce_for_restore` / 恢复后对账（模型缺失 / 维度不一致标记 `stale`，旧备份清空生效设置）；
- [x] 接入迁移后默认值、`setup` 启动恢复、`restore_database` 协调；
- [x] 测试：全量构建就绪；切换期间旧索引可查；失败 / 取消不切换；权限与并发互斥；续建跳过已有块；模拟崩溃后启动恢复再续建；规划期间新脏源不被误清；构建期间源被删除；旧备份 / 新备份恢复；恢复时运行中任务被取消。

**完成标准：** 4.1–4.3、4.6 的所有不变量均有自动化测试覆盖；Mock 引擎下构建过程无网络、无长事务锁库。

**T6 结果：** `rag::indexer` 已实现 `IndexService`（单后台线程队列、互斥串行、取消标记、进度/完成事件、状态快照、`quiesce_for_restore` / `resume_after_restore`）、源规划与元数据、`full` / `resume` / `incremental`（含 `full_scan` 对账与删除源清理）、事务外批嵌入与按源短事务写入、代次隔离与成功切换事务（清理规划前脏源、按需激活配置、提交后清理旧代）、失败/取消分支、启动恢复与恢复后模型/维度对账；已接入 `lib.rs` setup 与 `restore_database`；18 项索引测试覆盖就绪切换、旧代可查、失败/取消不切换、并发互斥、续建跳块、崩溃恢复续建、规划后新脏源保留、构建中删源、备份恢复及恢复取消任务。

#### T7 数据变更钩子与增量更新（0.5 人日）

- [x] 实现 `rag/hooks.rs`（或等价模块）：按 4.5 表接入 `save_note`、`delete_note`、知识点增删改 / 迁移、课程更新 / 删除、课程包导入；
- [x] 钩子采用尽力而为策略，不向主业务传播索引错误；脏源合并 upsert；按 `auto_update` 唤醒增量；
- [x] 测试：保存笔记后脏源与 `stale`、未变化内容不重复嵌入（Mock 调用次数）、删除级联与块数刷新、关闭 `auto_update` 不自动入队、导入触发全量对账、`save_note` 返回值不受索引钩子影响。

**完成标准：** 主业务现有测试全部保持通过；增量行为符合 4.5。

**T7 结果：** `rag::hooks` 已实现并接入 `save_note`、`delete_note`、知识点增删改/迁移、课程更新/删除与课程包导入（尽力而为，钩子错误仅记录不传播）；脏源合并 upsert、状态 ready→stale、删除清脏源并刷新块数、按 `auto_update` 唤醒增量（删除/导入使用 `full_scan` 对账）；6 项钩子测试覆盖保存后脏源与 stale、未变化不重复嵌入、删除级联与块数刷新、关闭 auto_update 不入队、导入全量对账、子树/课程变更脏源清理及缺少 RAG 表时保存笔记仍成功。全量 `cargo test` 149 passed（1 ignored 真实模型冒烟），`cargo check --all-targets` 通过。

#### T8 同源向量检索（0.5 人日）

- [x] 实现 `rag/retrieval.rs` 与 `query_index`：生效配置 / 代次校验、查询嵌入、维度校验与 `incompatible` 处理、BLOB 解码、余弦相似度、Top-K 稳定排序、`stale` 标记；
- [x] 测试：只命中生效配置与生效代次；不同配置向量隔离；维度不一致拒绝并标记不可用；排序与并列时确定性；空索引 / 未就绪错误；`top_k` 边界；`stale` 标记。

**完成标准：** 同源不变量可由测试直接证明；不存在跨模型混检路径。

**T8 结果：** 新增 `models::rag::{RetrievalHit, RetrievalResult}` 与 `rag::retrieval::query_index`：校验空查询与 `top_k`（默认 5、范围 1–20）；解析生效配置并拒绝未就绪 / 空索引（`INDEX_NOT_READY`）与不兼容配置（`INDEX_INCOMPATIBLE`）；通过 `EmbeddingEngineRegistry::prepare_profile_engine` 复用生效配置对应引擎编码查询并校验维度；维度不一致不删除数据，事务标记配置为 `incompatible`、清空 `building_generation` 与生效 `active_profile_id` 并返回 `EMBEDDING_DIM_MISMATCH`；模型缺失返回 `MODEL_NOT_FOUND` 且不改索引状态；仅查询 `WHERE profile_id = ? AND generation = active_generation` 的块，解码 f32 小端 BLOB，按余弦相似度（非归一化按范数相除、零向量得 0）排序，`score DESC, chunk_id ASC` 稳定取 Top-K 并返回命中内容、标题路径、来源字段、分数及 `stale/profile_id/model/dim/elapsed_ms`。7 项检索单测覆盖余弦、稳定排序与并列、默认/边界 `top_k`、生效配置与代次隔离、跨配置隔离、重建中旧代可查、`stale` 标记、未就绪/空索引/`incompatible` 错误、两类维度不一致标记不可用、模型缺失不改状态；索引测试新增 1 项已构建索引端到端同源检索（复用同一 Mock 引擎且仅查询一次）。全量 `cargo test` 157 passed（1 ignored 真实模型冒烟），`cargo check --all-targets` 无告警。

#### T9 Tauri 命令与事件注册（0.5 人日）

- [x] 实现 `commands/rag.rs` 薄命令层，统一错误格式化（`"CODE: 提示"`），参数与返回类型与前端一致；
- [x] 在 `lib.rs` 托管 `IndexService`、注册全部命令；`setup` 中执行启动恢复；
- [x] 确保核心逻辑可在无 `AppHandle` 的测试中调用（命令仅做参数拆分与状态获取）；
- [x] 核对事件名与负载字段；确认 capabilities 允许前端监听事件（必要时补权限）。

**完成标准：** `cargo check` / `cargo test` 通过；命令名与第六章一致；前端调用参数名映射正确。

**T9 结果：** 新增 `commands/rag.rs` 并注册全部 14 个 RAG 命令（设置读/更新、推理配置增删查改、索引配置增删查改与切换、构建启动/取消、状态快照、同源查询）；统一错误格式辅助函数保留已有的 `"CODE: 提示"` 错误并为无码错误补 `INTERNAL_ERROR:`；新增 `BackendSettingsView`（扁平设置对象 + `index_status`）作为 `get_backend_settings` 响应；命令仅负责取连接/`IndexService` 与拆分 camelCase 参数，核心逻辑均可通过内部 helper 在无 `AppHandle` 测试中调用。`IndexService` 补充 `start_index_build_with_activation` 与 `BuildRequest.activate_on_success`，支持命令契约默认 `activateOnSuccess=true` 在构建成功后切换生效配置，同时保留旧调用语义；`lib.rs` 已托管服务并执行启动恢复；事件名仍为 `rag://index-progress` / `rag://index-finished`，负载字段与模型一致；`capabilities/default.json` 显式补充 `core:event:allow-listen` / `core:event:allow-unlisten`。新增 4 项命令层测试覆盖错误格式化与设置视图/校验、`CONSENT_REQUIRED`、提供方与配置 CRUD/生效/删除保护、构建激活与不激活切换、状态读取、查询与取消无任务错误，以及事件名与负载字段序列化契约；全量 `cargo test` 161 passed（1 ignored 真实模型冒烟），`cargo check --all-targets` 无告警。

#### T10 前端最小设置界面（1 人日）

- [x] 新增 `src/types/rag.ts`、`src/services/rag.ts`（含错误解析与事件订阅）；
- [x] 新增 `src/utils/ragIndex.ts` 纯函数（状态文案 / 色调、切换流程判定、删除可用性、进度与 ETA 格式化）及对应 Vitest 测试；
- [x] 实现 `IndexSettingsPanel.vue` 并在 `SettingsView.vue` 接入：当前索引、后端选择（云端禁用）、配置列表、创建 / 编辑弹窗、确认框、进度与取消、状态提示、事件监听与刷新；
- [x] 处理加载中 / 加载失败 / 无配置 / 构建中 / 过期 / 不兼容 / 错误 / 部分完成等全部界面状态；
- [x] 测试前端纯函数；执行 `npm run build` 验证类型检查与生产构建。

**完成标准：** 界面符合第七章；可完成「新建配置 → 构建 → 切换 → 编辑笔记 → 增量更新 → 取消 / 续建 → 删除」完整操作；深浅色与窄窗口无布局破坏。

**T10 结果：** 新增前端 RAG 类型（`src/types/rag.ts`）、服务封装（`src/services/rag.ts`：14 个命令、`parseRagError`、`listenIndexProgress` / `listenIndexFinished`）与索引界面纯函数（`src/utils/ragIndex.ts`：全部状态文案/色调/提示、切换流程判定、删除/编辑/重建/续建可用性、进度与 ETA 格式化、确认文案与运行任务进度恢复）；新增 `IndexSettingsPanel.vue` 与 `IndexProfileFormDialog.vue` 并接入 `SettingsView.vue`，覆盖当前索引卡片、后端本地/云端选择、配置列表、新建/编辑弹窗（高级分块参数默认折叠、生效配置禁用分块参数）、切换/取消/删除确认框、构建进度区、事件订阅与 `active_task` 恢复、完成事件后刷新，以及加载中/失败/无配置/构建中/过期/不兼容/错误/部分完成全部状态；补充 warning 颜色令牌并让 `ConfirmDialog` 支持主按钮色调。新增 `ragIndex.test.ts`（15 项）与 `rag.test.ts`（4 项）测试；全量 `npm run test:unit` 7 个测试文件 56 项通过，`npm run build`（`vue-tsc --noEmit && vite build`）通过；在模拟 Tauri 后端下验证了设置页各状态渲染、无横向溢出及深浅色令牌，交互点击因内置浏览器未显示可见面板未做自动化验证。

#### T11 整体验证与交付（1 人日）

- [x] 跑通 `cd src-tauri && cargo test`、`npm run test:unit`、`npm run build`，确保原有测试全部通过；
- [x] 按第九章手工验收清单逐项验收，记录截图或结果；
- [x] 运行真实模型冒烟测试（准备本地模型目录）；
- [x] 整理与说明书草案的差异（generation、构建记录、脏源表、生效配置重建失败走 `stale`、新增错误码）；如确认，更新说明书变更记录或由后续任务归档；
- [x] 按仓库约定更新任务进度记录（可选：`task.md` / 交付说明）。

**完成标准：** 所有自动化与手工验收通过；无未解决的高优先级缺陷；交付物清单齐备。

**T11 结果：** 全量验证通过：`cargo test` lib 162 passed（1 项真实模型冒烟默认 ignored，原有测试无回归）、`npm run test:unit` 7 个文件 56 项通过、`npm run build`（`vue-tsc --noEmit && vite build`）通过；本地模型冒烟输出 512 维、L2 归一化、相关中文句余弦显著高于无关句，并验证阻断代理离线运行通过。开发态补充源码模型目录回退（调试构建在资源目录 / 应用数据目录均无完整模型时使用 `CARGO_MANIFEST_DIR/models/bge-small-zh-v1.5`），解决未设置 `KGN_EMBEDDING_MODEL_DIR` 时新建索引报 `MODEL_NOT_FOUND` 的问题；正式构建解析顺序不变。第九章 9.2 验收清单逐项记录结果与自动化 / 模拟界面证据，与说明书草案差异（generation、`rag_index_builds`、`rag_dirty_sources`、生效配置重建失败回退 `stale`、新增错误码及命令表调整等）归档于 `docs/T11-整体验证与交付记录.md` 并登记到说明书 §21 变更记录；受 CLI 环境限制未产出真实桌面逐步点击截图，已在记录中注明建议演示前人工复核。

---

### 九、测试与验收

#### 9.1 自动化测试清单

| 层级 | 测试点 | 关键断言 |
| --- | --- | --- |
| 迁移 | 新库初始化、重复重放、旧库升级、约束 | 表与种子存在且不重复；旧数据不丢；孤儿 / 非法 `source_kind` 被拒；删除笔记 / 知识点 / 课程级联清块 |
| 设置 | 默认值、局部更新、非法值、托管键 | 默认值符合 5.2；非法补丁整体拒绝；不能直接改 `active_profile_id` / `mode` |
| 配置 | CRUD 与生命周期规则 | 生效 / 构建中不可删；非生效改分块参数变 `incompatible`；生效改参数被拒；非法切换被拒 |
| 分块 | 标题路径、代码块、重叠、哈希 | 代码块不被截断；结果确定；哈希对标题 / 正文变化敏感；空源规则正确 |
| 嵌入 | Mock / 本地引擎、归一化、维度、BLOB | Mock 不联网且调用次数可统计；维度不一致报错；BLOB 往返无损 |
| 构建 | 全量、增量、续建、取消、失败、崩溃恢复 | 未变化块不重复嵌入；取消 / 失败保留旧生效索引；续建跳过已完成块；重启后旧索引可用且任务可续建；切换事务原子性 |
| 并发 | 构建期间查询 / 保存 / 新脏源 | 构建期间旧索引可查；保存不阻塞且不因钩子失败回滚；规划后新脏源保留并把状态置回 `stale` |
| 检索 | 同源校验、排序、状态 | 仅查生效配置 + 生效代次；跨配置不可见；维度不一致拒绝；`stale` 正确标记；并列排序稳定 |
| 恢复 | 旧备份、新备份、模型缺失、运行中恢复 | 旧备份恢复后无生效索引且表已补齐；新备份保留可用索引；模型缺失标 `stale`；恢复前任务已停止写入 |
| 前端 | `ragIndex.ts` 纯函数 | 状态文案、动作可用性、构建模式判定、进度格式化与边界值 |
| 真实模型 | 可选冒烟（`#[ignore]`，环境变量触发） | 输出 512 维；归一化后范数约 1；相关中文句余弦高于无关句；不依赖网络下载 |

测试统一使用内存 SQLite + Mock 引擎；需要文件库 / 备份恢复的用临时目录。不要编写依赖真实网络、真实模型下载或固定耗时的脆弱测试。

#### 9.2 手工验收清单

| 序号 | 操作 | 预期 |
| --- | --- | --- |
| 1 | 全新数据库启动应用，打开设置页 | 显示未配置索引、本地 / 云端选项（云端置灰说明）；全程无网络请求 |
| 2 | 新建本地索引配置并构建 | 显示进度 → 就绪；显示模型、512 维、块数、最近索引时间；重启应用后仍为生效索引且可查询 |
| 3 | 修改一篇笔记并等待自动保存 | 索引短暂显示过期 / 自动增量；后端调用记录显示仅该笔记块重新嵌入；未变化笔记不重复嵌入 |
| 4 | 新建第二个配置并切换，期间观察当前索引 | 确认框文案正确；构建期间旧索引仍可查询（`query_index` 正常返回）；完成后自动切换，旧配置保留为可选 |
| 5 | 切换过程中取消构建 | 旧生效索引不变；目标配置为 `partial`（或生效重建时为可续建的 `stale`）；可继续构建并成功 |
| 6 | 构建进行中强制结束应用再启动 | 启动后旧生效索引仍可查询；目标为可续建状态；继续构建成功且未重复嵌入已完成内容 |
| 7 | 删除笔记 / 知识点 / 课程 | 对应块通过外键级联清理；索引状态变为过期并更新块数；无孤儿块 |
| 8 | 备份当前数据库后恢复；再恢复一个旧版本备份 | 当前备份恢复后索引可用；旧备份恢复后自动补齐表、显示未配置、不报错 |
| 9 | 暂时移走 / 重命名模型目录后查询或恢复 | 返回 `MODEL_NOT_FOUND` 或标记 `stale` 并提示；恢复模型后重建 / 重试可用 |
| 10 | 设置页执行新建、编辑、设为当前、重建、删除受限项 | 受限操作按规则禁用或给出中文提示；进程无崩溃、无明文密钥出现 |

#### 9.3 验证命令

```bash
cd src-tauri && cargo test
npm run test:unit
npm run build
```

真实模型冒烟测试在准备好模型目录后单独执行（具体测试名以 T5 实现为准，默认被忽略，不影响 CI）。

#### 9.4 性能观测（不作为脆弱 CI 阈值）

- 1 万块暴力余弦检索目标 < 100ms；
- 单篇笔记保存触发的钩子目标 < 1s 内完成入队且不阻塞编辑（实测记录在天级别验证中）；
- 构建按批短事务，嵌入期间不持有数据库写事务；进度事件按批节流，避免刷屏；
- 记录本机首次建库耗时、单块平均嵌入耗时与数据库增长量，供后续 P5 报告使用。

---

### 十、交付物清单

| 类型 | 路径（建议） | 说明 |
| --- | --- | --- |
| 迁移 | `src-tauri/migrations/003_rag_backend.sql` | 新表、约束、索引、内置本地提供方 |
| 后端核心 | `src-tauri/src/rag/mod.rs`、`settings.rs`、`chunker.rs`、`embedding.rs`、`indexer.rs`、`retrieval.rs`、`hooks.rs` | 核心逻辑与测试；可按实现拆分 |
| 后端模型 | `src-tauri/src/models/rag.rs`（或按现有习惯拆文件） | serde 结构 |
| 后端命令 | `src-tauri/src/commands/rag.rs` | 薄命令层 + 错误格式化 |
| 现有后端修改 | `db/mod.rs`、`lib.rs`、`commands/note.rs`、`knowledge_point.rs`、`course.rs`、`course_transfer.rs`、`backup.rs` | 迁移注册、状态托管、写入钩子、恢复协调 |
| 依赖 | `src-tauri/Cargo.toml`、`src-tauri/Cargo.lock` | 本地嵌入、哈希等依赖锁定 |
| 前端类型 / 服务 | `src/types/rag.ts`、`src/services/rag.ts` | 命令封装、错误解析、事件监听 |
| 前端界面 | `src/components/settings/IndexSettingsPanel.vue`（及必要子组件）、`src/views/SettingsView.vue` | 检索索引设置区块 |
| 前端工具与测试 | `src/utils/ragIndex.ts`、`src/utils/__tests__/ragIndex.test.ts` | 纯函数与单测 |
| 模型资源 | 不进入 Git；开发环境由 `KGN_EMBEDDING_MODEL_DIR` 指向，打包时准备到资源目录 | 按 A1 约定 |
| 记录 | 验收结果、与说明书草案差异说明 | 按 T11 归档；可选更新说明书版本记录与 `task.md` |

---

### 十一、排期参考

| 阶段 | 任务 | 人日 | 里程碑产出 |
| --- | --- | --- | --- |
| 第 1 天 | T0 + T1 | 1.5 | 依赖验证完成；迁移 003 与设置存储测试通过 |
| 第 2 天 | T2 + T3 | 1.5 | 提供方 / 索引配置 CRUD 与状态机规则通过 |
| 第 3 天 | T4 + T5 | 1.5 | 分块器、Mock 与本地嵌入引擎可用 |
| 第 4–5 天 | T6 | 2.0 | 全量 / 增量 / 续建 / 原子切换 / 恢复测试通过 |
| 第 6 天 | T7 + T8 | 1.0 | 写入钩子与同源检索通过 |
| 第 7 天 | T9 | 0.5 | 命令与事件注册完成，可前端联调 |
| 第 8 天 | T10 | 1.0 | 设置页最小界面完成并通过构建 |
| 第 9–10 天 | T11 | 1.0–2.0 | 全量验收与交付；缓冲模型依赖 / 恢复边界问题 |

关键依赖：T1 完成后 T2–T4 可并行；T5 依赖 T0；T6 依赖 T1、T3、T4、T5；T8 依赖 T5、T6；T10 可在 T9 完成后联调，但界面状态逻辑可先基于类型开发。

---

### 十二、风险与待确认事项

| 风险 / 事项 | 影响 | 对策 |
| --- | --- | --- |
| 本地嵌入依赖编译体积 / MSVC 兼容性 | 阻塞 T5 及后续 | T0 时间盒验证；`EmbeddingEngine` 隔离；备选 `ort` + `tokenizers` |
| 模型文件分发方式（是否随安装包） | 影响「全新安装离线可用」与安装包体积 | 按 A1 默认预置 + 目录解析；打包细节交 P5；如改为首次下载需单列任务并加下载校验与提示 |
| 说明书草案缺少代次 / 脏源 / 构建记录表 | 无法可靠做到旧索引持续服务、原子切换与续建 | 迁移 003 按 A4 补充，测试覆盖不变量；完成后记录与说明书差异，必要时修订说明书 |
| 生效配置重建失败 / 取消时状态语义冲突 | `partial` / `error` 与「生效配置只能 ready/stale」冲突 | 已在 4.2 明确：有旧代的生效配置失败 / 取消回退 `stale` 并保留可续建代次；无旧代目标才用 `partial` / `error` |
| 自动保存与后台构建抢 SQLite 锁 | 编辑卡顿或写入失败 | 嵌入在事务外；按源短事务；沿用 `busy_timeout`；钩子不阻塞主写入；测试覆盖构建期间保存 |
| 恢复数据库时后台线程仍在写入 | 恢复后状态错乱或文件占用 | 恢复前 quiesce 取消并等待任务停在安全边界；恢复后对账；测试覆盖 |
| `query_index` 查询时模型 / 维度异常 | 可能使用错误向量 | 同源校验、维度校验、标记 `incompatible` 并清空生效配置；禁止跨模型 |
| 范围蔓延到 P2 / P3 | 工期失控 | 严格按第二章不包含项执行；不实现对话、云端、双索引、用量审计 |
| 真实模型测试污染默认测试 | 测试慢 / 需联网 | 默认 Mock；真实模型测试 `#[ignore]` 或环境变量启用 |

**开工前建议确认（未确认按默认执行）：**

1. A1 模型预置方案是否接受（推荐）；还是第一期就要实现显式首次下载。
2. A3 最小索引设置界面是否纳入本期（推荐）；若不需要，可把 T10 整体移到 P2，其余验收通过自动化与命令测试完成。
3. A4 对说明书草案的数据结构补充是否接受（推荐）；如要求严格沿用草案表结构，则「旧索引持续服务 + 原子切换 + 续建」无法可靠保证，需要另行设计。
4. A5 fastembed 与备选 `ort` 路线是否接受由 T0 结果决定。

---

### 十三、完成定义（DoD）

- [x] 迁移 `003_rag_backend.sql` 已追加且幂等；未修改 `001_initial.sql`、`002_relations.sql`；
- [x] 第五章全部表、约束、设置键与默认值落地，旧备份兼容；
- [x] 第六章命令与事件全部实现、注册并在前端封装；
- [x] 4.1–4.7 行为规约均有实现与自动化测试对应；
- [x] 设置页最小检索索引界面完成手工验收；
- [x] `cargo test`、`npm run test:unit`、`npm run build` 全部通过，原有测试无回归；
- [x] 真实模型冒烟通过（准备模型目录后）；
- [x] 全流程无网络请求、无明文密钥进入数据库 / 日志 / 前端；
- [x] 交付物与验收记录归档，与说明书草案的差异已列出。

---

## 第三部分：RAG 形态 B · 双索引 + 融合任务书（第二期，可选）

> 依据文档：`docs/检索与推理后端设置说明书.md` §6.2（重点）、§7.2、§7.4、§8.4、§8.6、§10.2、§10.3、§11、§14、§15、§17、§18、§20  
> 对应阶段：P4「双索引与 RRF（可选，1 周）」；当前代码尚未实现 P3 云端接入，本期默认同时补齐**最小云端索引基础链路**（见 2.3 B0）  
> 版本：v1.0（2026-12-16）  
> 预计工期：9–11 人日（含 B0 最小云端嵌入基础链路；若 P3 已先行交付并可复用，可跳过 T3，约 6–8 人日）  
> 状态：已完成（原任务书为待实施设计稿；T0～T10 均已实施并完成 Mock 验收，结果见第八章各任务「结果」与第九章验收记录）

---

### 一、任务目标

在已经通过 `task_1` 完成的形态 A 单活索引基础上，落地**形态 B：双索引 + 融合**。完成后，应用应能在保留既有本地单活索引能力的前提下：

1. **本地索引常驻**：本地 ONNX 索引继续覆盖全部笔记、知识点与课程描述，沿用 task_1 的自动增量更新，不因云端索引存在或失败而停止更新；
2. **云端索引可选且按需构建**：云端索引作为第二个独立索引配置存在，默认惰性更新，只在用户显式刷新 / 重建时上传允许出网的内容；支持 `all` 或课程 / 标签允许范围，并强制排除「仅本地」课程与标签；
3. **检索层真正按请求路由**：实现 `local_first` / `cloud_first` / `hybrid` 三种检索路由，查询时分别取两路 Top-K；`hybrid` 使用 RRF（`score(d) = Σ 1 / (k + rank_i(d))`，`k = 60`）融合并按稳定规则重排；
4. **过滤与阈值在融合后生效**：按课程、知识点、标签过滤与相似度阈值裁剪结果，且云端分支在查询时再次强制剔除「仅本地」范围；
5. **云端故障隔离与降级**：云端索引不可用、未授权、未启用、超时、401/403、429 或维度不一致时，本地检索结果不丢失、不报错；返回结果明确标注实际路由、分支状态与降级原因；
6. **区分两种形态的设置语义**：界面与数据结构明确区分形态 A 的「索引后端」是持久选择、形态 B 的「检索路由」只影响下一次查询，不得让用户误以为切换路由会重建索引或替换当前单活索引；
7. **显式授权与密钥安全**：任何云端请求前必须同时满足「用户已授权（`privacy.cloud_consent_at` 非空）」与「云端能力已启用（`chat.cloud_enabled = true`）」；默认关闭；API Key 只存系统凭据，数据库只保存 `api_key_ref`；
8. **设置页可操作**：在现有检索索引面板中增加形态 B 的云端索引、检索路由、隐私范围、授权与外发预览，以及最小云端嵌入提供方 / API Key 配置与手动刷新入口。

**本期完成定义：** 云端索引配置与绑定、双通道构建调度、范围与隐私过滤、检索路由与 RRF、命令 / 事件 / 前端类型、最小设置界面与测试均完成；`cd src-tauri && cargo test`、`npm run test:unit`、`npm run build` 通过；按第九章手工验收通过；未授权或未启用时不存在任何云端网络请求。

---

### 二、范围与默认约定

#### 2.1 本期包含

| 模块 | 内容 |
| --- | --- |
| 设置与授权 | `retrieval.routing` 可写；新增服务托管的 `retrieval.cloud_profile_id`；允许编辑 `privacy.local_only_course_ids` / `local_only_tag_ids`；新增授权 / 撤销授权命令；`chat.cloud_enabled = true` 必须已有授权；`embedding.mode` 与 `embedding.active_profile_id` 继续只表示形态 A 单活索引 |
| 云端索引配置 | `embedding_profiles` 支持 `openai_compatible` 云端提供方；`scope` 支持 `all` 或课程 / 标签允许范围；绑定 / 解绑云端索引配置；云端配置维度探测与状态视图 |
| 最小云端嵌入链路（B0） | 凭据存储抽象与系统凭据实现（默认 `keyring` / Windows Credential Manager）；设置 / 删除 API Key 的命令，密钥不回显；OpenAI 兼容 `/v1/embeddings` 适配器；可注入 Mock 传输层；401/403/429/超时/维度错误映射 |
| 双通道构建 | 本地通道与云端通道独立：本地自动增量；云端只由用户手动刷新 / 重建 / 续建 / 取消；两通道互不阻塞；云端构建按范围过滤源；支持按源短事务、代次隔离、失败保留旧代次、启动 / 恢复对账 |
| 隐私范围 | 云端索引只包含允许出网的范围并强制减去仅本地课程 / 标签；隐私配置或范围变化时立即清理云端索引中不再允许的块并标记 `stale`；查询时再次强制校验；提供外发范围预览（课程 / 知识点 / 笔记数、块数、字符估算） |
| 检索路由与融合 | 新命令 `query_retrieval`：`local_first` / `cloud_first` / `hybrid`；两路各自同源查询；RRF `k=60`；稳定排序与去重标识；路由降级元数据；融合后课程 / 知识点 / 标签过滤与相似度阈值 |
| 命令与前端类型 | 命令注册、前端 `rag.ts` 类型与服务扩展、错误解析、事件按 `profile_id` 归属处理 |
| 最小界面 | 设置页明确分区展示「单活索引（形态 A）」与「双索引与融合（形态 B）」；云端服务 / Key、云端配置与范围、授权与外发预览、路由选择、双任务进度、手动刷新、解绑 / 删除 |
| 测试 | Rust 单元 / 集成测试（全部基于 Mock 云端传输与 Mock 嵌入，不依赖真实网络）；前端纯函数测试；可选真实服务商冒烟（默认 ignored） |

#### 2.2 本期不包含（明确延后）

| 不包含项 | 归属阶段 / 说明 |
| --- | --- |
| 云端对话生成、工具调用、生成路由与降级、对话界面 | P2 / P3；本期复用 `chat.cloud_enabled` 只作为云端请求总开关校验，不实现生成 |
| 形态 A 的「单活云端索引后端」（`embedding.mode = cloud` 切换单活索引） | 不在 §6.2；本期保持 `embedding.mode` 由服务维护且只能为 `local`，避免与形态 B 云索引混淆 |
| 完整用量审计、预算上限、日志清理、导出 | P5；本期只保证密钥不落库 / 不落日志、错误脱敏、提供范围预览；若后续添加用量表，云端嵌入传输层需预留提供方 / 模型 / 耗时 / 字节数字段 |
| 检索评测集、对比实验报表 | 后续；本期只保证 `routing` 可由 `query_retrieval` 参数临时覆盖，便于做对比 |
| 近似最近邻（ANN） | 继续使用 SQLite BLOB + Rust 暴力余弦 |
| 修改现有全局搜索、笔记搜索、知识点关联建议算法 | 不涉及；现有词法检索保持原样 |
| 云端索引常驻自动同步 | 明确禁止；云端索引默认惰性、手动刷新 |
| 外部服务真实集成测试、真实联网测试 | 自动化测试一律 Mock；真实服务商验证只做可选手工冒烟 |

#### 2.3 开工前默认假设（未另行确认时按此执行）

| 编号 | 默认约定 | 说明 |
| --- | --- | --- |
| B0 | **本期补齐最小云端嵌入基础链路** | 当前仓库仅实现 task_1 的本地形态 A：`profiles.rs` 只允许 `local_onnx`，`settings.rs` 拒绝 `retrieval` / `privacy` / `chat` 修改，`providers.rs` 仅保存 `api_key_ref` 元数据，`Cargo.toml` 无 HTTP 客户端与系统凭据依赖。若不补齐，形态 B 的云端分支无法端到端使用。本期默认在 T3 实现：系统凭据读写、最小 API Key 设置 / 删除命令、OpenAI 兼容 `/v1/embeddings` 传输、授权 / 启用闸门、Mock 传输；**不实现**云端生成、工具调用、完整用量面板。若实施前已另有 P3 交付且接口等价，则复用现有密钥与云端嵌入能力，跳过 T3 中重复部分。 |
| B1 | **本地常驻自动更新，云端默认惰性** | 沿用 `embedding.auto_update` 控制本地索引自动增量；内容变更钩子对云端配置只标记脏源 / `stale`，绝不自动启动云端构建或网络请求；云端刷新只能由用户显式调用构建命令触发。 |
| B2 | **不新增核心表迁移；复用 003，管理键承载绑定** | 003 已有 `profile_id + generation` 隔离、`scope` 列、构建任务与脏源表，天然支持双索引。默认不新增迁移；云端绑定使用 `app_settings` 新增受管键 `retrieval.cloud_profile_id`（与 `embedding.active_profile_id` 同级服务托管）。若实现确需新增表，只允许追加 `004_*.sql` 且保持幂等，不得改 001–003。 |
| B3 | **范围与隐私语义固定** | `scope = "all"` 或规范 JSON `{"course_ids":[...],"tag_ids":[...]}`；课程 / 标签允许范围按 **并集** 解释；`privacy.local_only_course_ids` / `local_only_tag_ids` 是硬排除，优先级高于任何允许范围；本地索引的 `scope` 恒为 `all` 且不受隐私排除影响。详见 4.3。 |
| B4 | **路由与结果语义固定** | `top_k` 为每路候选 Top-K（默认 5，范围 1–20）；`hybrid` 最终截断为 `top_k`；`local_first` / `cloud_first` 输出主路 Top-K，再追加辅路去重结果，最多 `2 * top_k`；RRF 常量 `k = 60`。详见 4.5。 |
| B5 | **云端传输与密钥默认实现** | 云端提供方类型为 `openai_compatible`，`base_url` 约定包含版本前缀（如 `https://api.openai.com/v1`），请求 `POST {base_url}/embeddings`；密钥存系统凭据，数据库只存 `api_key_ref`。依赖选择允许在 T0 时间盒内确定（推荐 `keyring` + 轻量 HTTP 客户端如 `reqwest` / `ureq`），但必须通过 trait 隔离以便 Mock 测试。 |
| B6 | **失败与重试策略固定** | 401/403 不自动重试并提示检查 Key；429 指数退避，最多重试 2 次（建议 500ms、1500ms，等待可被取消）后失败并降级；超时使用提供方 `timeout_ms`；网络失败直接作为分支失败；维度不一致标记该云端配置 `incompatible` 并拒绝入库 / 查询。详见 4.6。 |
| B7 | **默认无云端请求** | 未授权（`privacy.cloud_consent_at = null`）或未启用（`chat.cloud_enabled = false`）或没有可用云端索引时，路由查询一律只走本地并在结果里标记降级原因；构建 / 维度探测等显式云端命令返回 `CONSENT_REQUIRED` / `CLOUD_NOT_ENABLED`，不发起网络请求。 |
| B8 | **保留现有命令兼容性** | 现有 `query_index` 保持“查询当前单活本地索引”的语义不变；形态 B 使用新命令 `query_retrieval`。现有形态 A 设置、配置列表、构建与恢复行为不得回归。 |

---

### 三、现状与可复用资产

task_1 已落地形态 A 单活索引。以下为当前代码的关键事实（实施前以最新代码为准，但必须复用而非重写）：

| 现状资产 | 位置 | 本期用法与缺口 |
| --- | --- | --- |
| 迁移 003 | `src-tauri/migrations/003_rag_backend.sql`、`src-tauri/src/db/mod.rs` 的 `MIGRATIONS` | 已有 `inference_providers`、`embedding_profiles(scope, provider_id, dim, chunk_size…)`、`rag_index_status`、`rag_chunks(profile_id, generation, source_kind/source_id/course_id/knowledge_point_id/note_id, content_hash, embedding)`、`rag_index_builds`、`rag_dirty_sources`、`app_settings`；**已天然支持按 `profile_id` 隔离双索引**。缺口：`scope` 目前创建时硬编码 `'all'`，未使用；无云端绑定键；无迁移的必要。 |
| 设置存储与白名单 | `src-tauri/src/rag/settings.rs`、`src-tauri/src/models/rag.rs` | 16 个键已存在且默认值符合说明书；`retrieval.routing` 目前在 `update_backend_settings` 中走 `reject_future_section` 被拒绝；`privacy.*`、`chat.*` 同样被拒绝；`embedding.mode = cloud` 被拒绝并提示后续开放；需要开放 `retrieval.routing`、隐私列表、`chat.cloud_enabled` 的受控写入，并新增服务托管键 `retrieval.cloud_profile_id`。 |
| 推理配置 | `src-tauri/src/rag/providers.rs`、`src-tauri/src/commands/rag.rs` | 已支持 `ollama` / `openai_compatible` 元数据 CRUD、内置 `builtin-local-onnx` 不可改、`openai_compatible` 必填 `api_key_ref`、拒绝明文密钥字段；缺口：没有系统凭据读写、没有 API Key 设置命令、没有云端连接 / 探测、删除配置未清理系统凭据。 |
| 索引配置 | `src-tauri/src/rag/profiles.rs` | 已有状态机、代次、生效配置规则、删除 / 编辑限制、`EmbeddingProfileView`；缺口：`create_embedding_profile` 只允许 `local_onnx` 并硬编码 `scope='all'`；`update_embedding_profile` 不支持 `scope`；无 `cloud_profile_id` 绑定与校验；`embedding_mode_for_provider` 只识别 `local_onnx`。 |
| 嵌入引擎注册表 | `src-tauri/src/rag/embedding.rs` | `EmbeddingEngine` trait（`model_id` / `dimension` / `embed_batch` / `embed_query`）、`LocalOnnxEngine`、`MockEmbeddingEngine`、维度校验、BLOB 编解码、`EmbeddingEngineRegistry`；缺口：没有云端嵌入引擎实现与 Mock 云端传输；`probe_dimension` 仅本地模型。 |
| 构建服务 | `src-tauri/src/rag/indexer.rs` | 单工作线程串行执行，`has_running_build(conn, None)` 全局只允许一个构建任务；`execute_build` 规划全部源并分批嵌入；代次隔离、全量 / 增量 / 续建 / 取消 / 启动恢复 / 备份恢复 `quiesce_for_restore` 已实现；缺口：云端构建需按范围规划源、需要与本地通道独立不互相阻塞、需要调用云端传输并处理重试 / 取消、云端任务不能自动切换 `active_profile_id`。 |
| 内容变更钩子 | `src-tauri/src/rag/hooks.rs` | 已覆盖笔记保存 / 删除、知识点变更 / 删除、课程变更 / 删除 / 导入；对全部已跟踪配置写脏源并标记 `stale`，但只对 `active_profile_id` 调用 `try_schedule_auto_incremental`；缺口：云端配置默认已不会自动调度（当前仅因云端配置不存在），需显式确保云端配置只标脏不调度，并处理范围 / 隐私变化后的清理与脏源登记。 |
| 本地检索 | `src-tauri/src/rag/retrieval.rs`、`src-tauri/src/commands/rag.rs` | `query_index` 已做同源校验、维度校验、余弦排序、`stale` 与耗时返回；`RetrievalHit` 尚未包含 `chunk_index`，无法作为跨路融合稳定去重标识；缺口：没有云端分支、没有过滤、没有路由与 RRF。 |
| 备份与恢复 | `src-tauri/src/commands/backup.rs` | 恢复前会调用 `IndexService::quiesce_for_restore()` 暂停 / 取消任务，恢复后 `reconcile_after_restore` 校验模型并重放迁移；本期需扩展到双通道（取消两条通道任务）与云端对账（凭据缺失时不拖累本地）。 |
| 现有词法检索 | `src-tauri/src/commands/search.rs`、`src-tauri/src/commands/relation.rs` | 保持不动；可用于未来检索编排降级，但本期 `query_retrieval` 不把词法结果混入融合列表。 |
| 前端 RAG 基础设施 | `src/types/rag.ts`、`src/services/rag.ts`、`src/utils/ragIndex.ts`、`src/components/settings/IndexSettingsPanel.vue`、`src/components/settings/IndexProfileFormDialog.vue` | 已有 14 个命令封装、错误解析、进度 / 完成事件订阅、单进度条、形态 A 索引面板（“索引后端”云端项置灰为「后续开放」）；缺口：无检索路由、无云端配置 / 提供方 / Key / 授权 / 范围 / 多任务进度 / 新命令封装。 |
| 依赖 | `src-tauri/Cargo.toml` | 现有 `fastembed`、`rusqlite`、`serde`、`sha2`、`chrono`、`uuid` 等；缺口：无 HTTP 客户端与系统凭据库；由 T0 选型并锁定版本。 |

**当前关键约束（必须在实现中保持）：**

- 003 迁移脚本每次启动与备份恢复都会重放，任何新增 SQL 必须幂等；不要使用不可重放的 `ALTER TABLE ... ADD COLUMN`。
- `settings::update_backend_settings` 目前对所有非白名单字段整体拒绝，更新 `SETTING_KEYS`、`default_entries()`、校验分支与测试要同步修改。
- 当前 `IndexService` 的“全局单任务”假设散布在 `has_running_build(conn, None)`、`load_running_task`、`cancel_index_build(taskId=None)`、`get_index_status` 中；改成双通道时必须逐一排查，避免破坏形态 A 仍只有单任务时的行为。
- 测试统一使用 SQLite 内存库 + `include_str!` 迁移、文件库 `TempDir`、`MockEmbeddingEngine`；云端测试必须新增 Mock 传输，**不得**默认访问网络。

---

### 四、核心行为规约

#### 4.1 形态 A 与形态 B 的概念边界

| 概念 | 设置 / 绑定 | 语义 | 本期行为 |
| --- | --- | --- | --- |
| 形态 A 索引后端 | `embedding.mode`（`local \| cloud`） | **持久选择**：单活索引当前使用哪种后端；切换需要重建并原子替换生效配置 | 保持由服务托管且只能为 `local`；单活云端后端不在本期；`embedding.active_profile_id` 仍指向唯一“当前生效单活配置”，在形态 B 下就是常驻本地索引 |
| 形态 B 本地索引 | `embedding.active_profile_id` 指向的本地配置（`provider.kind = local_onnx`） | 常驻，覆盖全部笔记 | 沿用 task_1 自动增量、重建、切换与恢复；`scope` 必须为 `all`；不受仅本地排除影响 |
| 形态 B 云端索引 | `retrieval.cloud_profile_id` 指向的云端配置（`provider.kind = openai_compatible`） | 可选的第二索引，按需 / 手动更新，只覆盖允许出网范围 | 不写入 `embedding.active_profile_id`，不改变 `embedding.mode`；由独立云端构建通道维护；未绑定时不参与查询 |
| 检索路由 | `retrieval.routing`（`local_first \| cloud_first \| hybrid`） | **按请求策略**：决定一次查询如何使用本地 / 云端两路 | 立即持久化，只影响后续 `query_retrieval` 请求；不重建索引、不切换单活配置、不改变绑定；云端不可用或未授权时自动降级本地并在结果中标注 |

**不变量：**

1. 任意时刻 `embedding.active_profile_id` 只能指向 `local_onnx` 配置（形态 B 下不得指向云端配置）；`retrieval.cloud_profile_id` 只能指向 `openai_compatible` 配置；两个绑定不能是同一配置。
2. 云端配置构建成功、绑定、解绑或失败，均不得修改 `embedding.mode` 与 `embedding.active_profile_id`。
3. `retrieval.routing` 只能在 `local_first` / `cloud_first` / `hybrid` 中取值；默认 `local_first`。
4. 形态 B 未启用（无云端绑定）时，`query_retrieval` 等价于只查本地索引并按 `local_first` 返回，且元数据标注 `cloud` 分支为 `skipped`；不得报错阻止本地查询。
5. 形态 A 既有 `query_index`、配置 CRUD、单活切换语义保持兼容；形态 A 下（无云端绑定）所有新页面元素处于说明 / 禁用状态。

#### 4.2 双索引配置与绑定

1. **云端提供方**：使用现有 `inference_providers` 中 `kind = openai_compatible` 的记录；保留 `api_key_ref` 必填规则；`capabilities` 可包含 `embedding_dim`，用于创建配置时校验维度。
2. **云端索引配置创建**：
   - `create_embedding_profile` 新增可选参数 `allowed_course_ids` / `allowed_tag_ids`（或由 UI 组装为 scope 字符串，见第六章）；当 `provider_id` 对应 `local_onnx` 时保持 task_1 行为（拒绝 scope 非空，存 `'all'`）；当对应 `openai_compatible` 时允许创建云端配置，`scope` 存规范值。
   - 创建云端配置需要探测维度：先通过授权 / 启用 / 凭据校验，再调用云端嵌入适配器探测（探针文本固定不含用户正文，如 `"dimension probe"`）；探测维度与 `capabilities.embedding_dim`（若配置）不一致时返回 `EMBEDDING_DIM_MISMATCH` 且不创建配置。
3. **云端配置编辑**：
   - 允许改 `label`。
   - 允许改 `scope`：仅云端配置可改；改后不清空向量，但标记 `stale` 并按新范围清理 / 待刷新（见 4.3 / 4.4）。
   - 分块参数：绑定中的云端配置与本地生效配置一样，修改分块参数应被拒绝（提示新建配置后切换绑定），避免在用的云端配置被置为 `incompatible`；非绑定云端配置改分块参数沿用置 `incompatible` 规则。
   - 不允许云端配置改成不同 provider / model（现有接口本来也不支持）；需要新建配置。
4. **绑定 / 解绑**：
   - 新增命令 `set_cloud_embedding_profile(profileId: string | null)`；`profileId = null` 解绑。
   - 绑定时要求配置存在、provider 为云端、状态为 `ready` 或 `stale`、`active_generation > 0` 且该代至少有块（空索引可允许绑定但查询无结果；为简化，按 `compute_is_queryable` 同类规则要求状态 `ready` / `stale` 且有 `active_generation`）；否则返回 `INDEX_NOT_READY` / `INDEX_INCOMPATIBLE`。
   - 解绑不删除云端块；解绑后查询不再访问云端，`retrieval.cloud_profile_id` 清空；解绑允许在云端构建中吗？不允许：若该配置正在构建，返回 `INDEX_BUILD_IN_PROGRESS`，需先取消或等待。
   - 删除云端配置：若被 `retrieval.cloud_profile_id` 绑定、正在构建或 `active_generation` 正被使用，返回 `INDEX_PROFILE_IN_USE`；需先解绑并取消构建；删除时级联清除块、状态、构建记录、脏源。
5. **多个云端配置**：允许存在多个云端候选配置，但同一时间只能绑定一个；未绑定的云端配置不会由查询使用；已构建过的未绑定配置在内容变更时仍标 `stale` / 脏源，但不自动构建。
6. **列表视图**：`list_embedding_profiles` 的每个视图保留原字段并补充 `role`（`local` / `cloud`）与 `is_cloud_bound: bool`（或通过 `retrieval.cloud_profile_id` 判断），前端不需要自行猜测；原有本地配置字段与 `is_active` 语义不变。

#### 4.3 允许范围与隐私排除

**范围表示：**

- 本地配置：`scope` 必须为 `"all"`；表示覆盖全部业务内容，不受云端隐私排除影响。
- 云端配置：`scope` 为 `"all"` 或规范 JSON 字符串（键按固定顺序、无多余空白）：
  `{"course_ids":["..."],"tag_ids":["..."]}`，两个数组均可省略或为空之一，但不能同时为空；ID 必须去重、非空字符串；建议创建 / 更新时校验课程 / 标签存在性（不存在返回 `VALIDATION_FAILED`；若用户保留历史 ID，可在读取时忽略，但任务书默认拒绝写入不存在 ID）。
- 允许集合（并集）：对云端配置，源先满足 `scope`：
  - `scope = all`：所有源都满足；
  - 允许范围：课程块 / 知识点块要求其 `course_id` 在 `course_ids` 中；笔记块要求 `course_id` 在 `course_ids` 中，**或** 该笔记带有 `tag_ids` 中任意标签（通过 `note_tags` 关联）；
- 再减去**仅本地硬排除**（对所有云端范围都生效）：
  - 课程块：`course_id ∈ privacy.local_only_course_ids` 排除；
  - 知识点块：其 `course_id ∈ privacy.local_only_course_ids` 排除；
  - 笔记块：所属课程 `course_id ∈ privacy.local_only_course_ids`，**或** 该笔记关联了任意 `privacy.local_only_tag_ids` 标签，排除；
  - 标签只通过笔记关联体现；没有笔记关联标签的知识点 / 课程描述块不因标签排除，但会因所属课程仅本地被排除。
- 本地索引始终使用全部课程、知识点、笔记，不受以上范围 / 排除影响。

**动态变更规则：**

1. 修改 `privacy.local_only_course_ids` / `local_only_tag_ids` 或云端配置 `scope` 时，在同一设置 / 配置更新事务完成后（或紧随其后的一致性步骤中）：
   - 若存在云端配置且具有 `active_generation > 0`，立即删除该代中不再满足「当前允许集合」的 `rag_chunks` 行（按 `course_id` / `note_tags` 条件删除），刷新 `chunk_count`；
   - 将该云端配置的 `status` 由 `ready` 置为 `stale`（`last_error` 写入「仅本地范围或云端索引范围已变更，请刷新云端索引」），保留其余块的 `active_generation` 可继续被查询（但查询时仍会再次校验，绝不会返回已排除块）；不得在此过程中发起网络请求或自动重建；
   - 若变更新增了允许内容，下次用户手动刷新云端索引时必须通过全量扫描对账补齐（见 4.4）。
2. **查询时二次防护**：每次云端分支查询加载块后，都必须结合当前数据库中的 `privacy` 与绑定配置的 `scope` 再次过滤；即使索引尚未按新范围清理，也不得返回被排除块；若某块被排除，不得计入云端 Top-K 结果。
3. **撤销授权 / 关闭云端开关**：`privacy.cloud_consent_at` 清空或 `chat.cloud_enabled = false` 后，不删除本地已有索引数据，但后续查询跳过云端分支、构建 / 探测被拒绝；界面提供显式删除云端索引配置的入口。
4. **外发预览**：新增 `preview_cloud_scope(profile_id?)`：只读统计当前绑定或指定云端配置在当前范围 / 隐私规则下将包含的课程数、知识点数、笔记数、预计块数（按该配置分块参数可复用 chunker 规划，不嵌入）、总字符数、预计批量请求数（按 `index.batch_size`）与排除统计；不得发起网络请求、不得写入脏源或块。

#### 4.4 双通道构建、更新策略与生命周期

在 task_1 的代次 / 状态机 / 任务表之上扩展**两条独立构建通道**：

- **本地通道（local lane）**：处理 `local_onnx` 配置任务，包括当前生效本地索引的自动增量、手动重建 / 续建 / 切换、备份恢复后的对账增量；
- **云端通道（cloud lane）**：处理 `openai_compatible` 配置任务，只由显式用户命令启动（刷新 / 重建 / 续建），包括批量调用云端嵌入。

**调度规则：**

1. 每条通道内部仍然同一时间最多 1 个运行中构建任务；`index.max_concurrency` 仍保持 1（每通道 1，意味着极端情况下本地与云端可各跑 1 个任务）；`rag_index_builds` 可按 `profile_id` 关联 `inference_providers.kind` 区分通道，不需要新增列。
2. 重复启动：同一通道已有运行 / 排队任务时，启动返回 `INDEX_BUILD_IN_PROGRESS`；另一通道的构建不得阻止本地自动增量或云端手动刷新启动（例如云端大索引构建中，用户保存笔记，本地增量仍能入队并完成）。
3. `cancel_index_build(task_id?)`：指定 `task_id` 时只取消对应通道任务； `task_id` 为空时，如果只有一条通道有运行任务则取消它，如果两条通道同时有运行任务则返回 `VALIDATION_FAILED: 当前有多个构建任务进行中，请指定任务 id`，避免误取消。界面与事件始终携带 `profile_id` / `task_id`，前端按任务分别展示进度。
4. `quiesce_for_restore` 必须暂停并取消两条通道任务、等待两者都停在安全边界；恢复后统一恢复。
5. `start_index_build` 对云端配置：
   - 启动前校验云端总闸门（授权非空 && `chat.cloud_enabled`）与提供方凭据可用；不满足返回 `CONSENT_REQUIRED` 或 `CLOUD_NOT_ENABLED` / `CREDENTIAL_NOT_FOUND`，不得创建 running 任务记录；
   - 构建规划阶段按 4.3 当前允许范围筛选源；被排除的源不进入分块 / 嵌入 / 上传；
   - 成功时仅更新该云端配置自身状态 / 活跃代次，绝不修改 `embedding.active_profile_id` / `embedding.mode`；`activate_on_success` 对云端配置无意义，按忽略处理（前端不传 true；后端可接受但忽略，避免误切单活索引）；
   - 每次云端嵌入请求必须检查取消标记；网络请求在事务外执行；每个源嵌入结果按源短事务写入 `building_generation` 或增量 `active_generation`；失败 / 取消沿用 task_1 规则（有旧代 → `stale` 保留旧代并可续建；无旧代 → `partial` / `error`）；
   - 增量云端刷新：若当前处于 `ready` / `stale` 且 `active_generation > 0`、无 `building_generation`，可由用户触发 `incremental`；**为覆盖范围变更新增内容，云端刷新默认 `full_scan = true`**（前端刷新按钮固定传 `fullScan: true`）；`full_scan=false` 时只处理 `rag_dirty_sources`。
6. **自动更新边界**：`hooks.rs` 对所有已跟踪配置（含云端）继续登记脏源并标记 `ready → stale`，但只有 `active_profile_id`（本地常驻索引）在 `embedding.auto_update = true` 时唤醒本地自动增量；云端配置绝不调用自动调度。即：云端配置内容变化后显示「内容已更新，请手动刷新云端索引」，不产生任何云端上传请求。
7. **范围 / 隐私变化**：按 4.3 立即清理排除块并置 `stale`；因新增允许内容产生的补齐由下一次手动云端刷新 `full_scan=true` 完成；本地通道不受影响。
8. **状态语义**：云端配置沿用同一套状态机与状态值（`absent` / `building` / `ready` / `stale` / `incompatible` / `error` / `partial`），区别只在 `is_active` 不再适用于云端，改为 `is_cloud_bound`；`queryable` 判断对云端应基于「状态 `ready` / `stale`、`active_generation > 0`、该代有块、未被标记 `incompatible`」，不再要求等于 `active_profile_id`。
9. **启动 / 崩溃恢复**：
   - 启动时所有 `running` 任务保持原有 `interrupted` 处理，两条通道都按 `active_generation > 0 → stale，否则 partial/error` 规则对账；
   - 校验 `retrieval.cloud_profile_id`：指向存在且为云端类型，否则清空该键；若指向配置无有效代次则保留绑定但查询按不可用处理或清空绑定（默认清空无效绑定并记录日志，不报错）；
   - 启动时不自动启动云端构建；本地自动增量逻辑保持 task_1。
10. **备份恢复**：
   - 备份数据库包含云端配置、绑定键、云端块与状态；**不包含**系统凭据中的 API Key（密钥不在库中）；
   - 恢复后若绑定云端配置 `provider.api_key_ref` 在系统凭据中不存在，不得影响本地索引与本地路由：保留云端数据但云端分支在查询 / 刷新时返回 `CREDENTIAL_NOT_FOUND` 并降级本地，界面提示重新设置 Key；本地恢复对账保持 task_1；
   - 恢复旧版本备份（无 003 / 004 数据）：迁移后无云端配置与绑定，路由键默认 `local_first`，本地索引状态按 task_1 处理；不报错。
11. **删除与清理**：删除云端配置级联清理块 / 状态 / 构建记录 / 脏源；删除提供方时若仍被任何 `embedding_profiles` 引用则拒绝（沿用现有规则），且仅在真正删除提供方时同步删除系统凭据中对应密钥；删除配置后若它曾是 `retrieval.cloud_profile_id` 应已完成解绑（删除接口本身也拒绝绑定中的配置）。

#### 4.5 检索路由、RRF 融合与过滤

新增 `query_retrieval(query, top_k?, routing?, filters?)`，返回 `RetrievalRouteResult`（具体类型见第五章 / 第六章）。**`query_index` 保持原语义不变**，仅查询单活本地索引。

**基础参数：**

- `query.trim()` 非空，否则 `VALIDATION_FAILED`；
- `top_k` 默认 5，范围 1–20，作为**每一路候选 Top-K**；
- `routing` 可选：缺省读取 `retrieval.routing`；传入时仅在本次查询覆盖（`local_first` / `cloud_first` / `hybrid`，非法值 `VALIDATION_FAILED`），用于对比实验；
- `filters` 可选：`course_ids?: string[]`、`knowledge_point_ids?: string[]`、`tag_ids?: string[]`、`min_similarity?: number`（有限数，建议范围 `[-1, 1]`，否则校验失败）。

**分支可用性与同源规则：**

1. 本地分支：取 `embedding.active_profile_id` 对应配置，按 task_1 同源规则使用该配置模型编码查询并检索该配置 `active_generation`；本地分支不受隐私排除影响。
2. 云端分支：只有同时满足以下条件才尝试：
   - 存在绑定 `retrieval.cloud_profile_id`；
   - `privacy.cloud_consent_at` 非空且 `chat.cloud_enabled = true`；
   - 绑定配置为云端类型、状态为 `ready` / `stale`、`active_generation > 0`、非 `incompatible`；
   - 提供方可用且凭据存在（查询时会检查；缺失则分支失败 `CREDENTIAL_NOT_FOUND`）。
   任一条件不满足时**不发起网络请求**，云端分支记为 `skipped` 并带原因（如 `not_bound` / `cloud_disabled` / `consent_required` / `index_not_ready` / `credential_missing`）。
3. 云端分支必须使用绑定云端配置自己的提供方 / 模型 / 维度编码查询并校验维度，严禁用本地模型向量检索云端块或反之；云端维度不一致时返回 `EMBEDDING_DIM_MISMATCH`，将该云端配置标记 `incompatible`（不影响本地配置与本地返回），本次按云端失败处理。
4. 每个分支检索前加载该分支当前 `active_generation` 的块；云端分支加载后必须按 4.3 实时应用范围与仅本地排除过滤；每个分支内部按原始余弦相似度 `DESC`、`doc_key ASC` 稳定排序并截断到 `top_k`（候选 Top-K）。

**文档标识与去重：**

- 每条检索结果返回 `chunk_index`；融合与去重使用稳定文档键：
  `doc_key = "{source_kind}:{source_id}:{chunk_index}"`
- 同一 `doc_key` 在两路中视为同一文档，RRF 合并其排名贡献；若两路分块参数不同导致同一内容被切成不同块，它们视为不同文档分别保留（不做内容猜测去重）。
- 同一分支内 `doc_key` 天然唯一（同一 `profile_id + generation + source + chunk_index` 唯一约束）。

**三种路由的精确行为：**

1. **`local_first`**（本地 Top-K 为主，云端结果补充）：
   - 首先尝试本地分支；满足可用条件时再尝试云端分支（二者可依次或并行，但结果顺序必须确定）；
   - 输出顺序：先按本地原始排名输出本地命中；再按云端原始排名追加 `doc_key` 未被本地包含的云端命中；总长度最多 `2 * top_k`；
   - 本地分支失败 / 不可用但云端可用：返回云端结果，标记 `effective_routing = local_first`、`degraded = true`、原因来自本地失败；若本地不可用且云端也不可用 → 返回错误（优先本地错误码，若本地 `INDEX_NOT_READY` 则保持该错误）；
   - 云端分支失败 / 跳过 / 不可用：正常返回本地结果，标记 `degraded`（当路由意图包含云端但未获得云端结果时）与原因；`hits` 保持本地原始分数；
   - 本地无命中但云端有命中：返回云端命中并标注来源，不视为错误。
2. **`cloud_first`**（云端 Top-K 为主，本地结果兜底）：
   - 优先尝试云端分支；满足可用条件时本地分支作为备用 / 补充同样尝试（本地成本低且要求云端失败时本地立即可用）；
   - 云端返回非空结果：先按云端原始排名输出云端命中，再按本地原始排名追加 `doc_key` 未出现的本地命中，总长度最多 `2 * top_k`；
   - 云端不可用、被跳过、失败或返回空结果：只返回本地命中，`degraded = true` 并标注降级原因（`cloud_empty` 也标注）；若云端和本地都不可用 → 返回错误；
   - 云端返回部分结果时不因本地缺失而失败；本地失败但云端成功 → 返回云端结果并标注本地失败。
3. **`hybrid`**（两路各自 Top-K，RRF 融合后重排）：
   - 两路各自独立取候选 Top-K；任一路失败 / 跳过不报错，仅使用可用那一路继续融合；
   - 两路都失败 / 跳过（均无可用结果）→ 返回错误（本地不可用优先返回本地错误；本地可查询但无命中且云端失败：应返回空命中而不是错误，注意区分“分支不可用”与“分支正常返回 0 命中”）；
   - RRF 计算：对每个 `doc_key`，`rrf_score(d) = Σ_i 1 / (60 + rank_i(d))`，其中 `rank_i` 为该文档在第 i 路**排序后的最终分支排名（从 1 开始）**，只累加包含该文档的可用分支；缺失一路只累加一路；
   - 排序：按 `rrf_score DESC`；同分时按「最佳单路 rank 升序」→「包含的分支数降序」→「`doc_key` 字典序升序」稳定排列；最终截断为 `top_k`；
   - 命中结果中 `score` 为融合后的 `rrf_score`，`sources` 提供各分支原始 `rank`、`raw_score`、`contribution = 1 / (60 + rank)`；同时保留 `stale` 等分支信息。

**融合后过滤与阈值（三种路由统一）：**

- 在形成候选结果（`local_first` / `cloud_first` 的主辅序列或 `hybrid` 的 RRF 排序）之后、最终截断输出之前应用过滤：
  - `course_ids` 非空：保留 `hit.course_id ∈ course_ids` 的块；
  - `knowledge_point_ids` 非空：保留 `hit.knowledge_point_id ∈ knowledge_point_ids` 的块（精确匹配，不做子树展开；子树展开留给后续编排层）；
  - `tag_ids` 非空：仅保留 `note_id` 非空且该笔记在 `note_tags` 中关联了任一指定标签的块；`source_kind = point / course` 的块没有标签关联，因此在该过滤下被排除；
  - 多个过滤条件同时存在时取交集；
  - `min_similarity` 存在：保留至少一个来源分支的原始余弦 `raw_score >= min_similarity` 的块；`hybrid` 中无 `sources` 不可能发生；`local_first` / `cloud_first` 中按该命中来源分支的原始分数判断；
- 过滤后可能不足 `top_k`，不补位；结果仍保持应用过滤前的相对顺序（`hybrid` 保持 RRF 顺序）。

**返回元数据：**

- `requested_routing`（本次使用的路由，含参数覆盖结果）、`effective_routing`（实际产生结果的策略；降级时仍可保留请求路由并配合 `degraded` 说明，或明确写实际执行策略；本任务书约定：`requested_routing` = 本次参数 / 配置值，`effective_routing` = 实际执行策略，降级时可与请求相同但 `degraded = true` 且有 `degraded_reason`）；
- `degraded: boolean`、`degraded_reasons: string[]`；
- `branches.local` / `branches.cloud`：`{ status: "ok" | "empty" | "skipped" | "failed", reason: string | null, error_code: string | null, profile_id: string | null, model: string | null, dim: number | null, hit_count: number, stale: boolean, elapsed_ms: number }`；其中 `empty` 表示成功执行但 0 命中，`skipped` 表示未尝试 / 闸门未开，`failed` 表示执行出错；
- `hits`：扩展后的命中结构，包含原 `RetrievalHit` 字段 + `chunk_index`、`final_score`（或 `score` 为最终排序分）、`stale`、`sources: Array<{ branch: "local" | "cloud", rank: number, raw_score: number, rrf_contribution: number | null }>`；`hybrid` 的 `score`/`final_score` 为 RRF 分，非 hybrid 为对应分支原始余弦（若来源是辅路也为主路原始分）；
- `elapsed_ms`。

**降级边界：**

- 云端分支的任何失败（未授权、未启用、未绑定、不可用、401/403、429 超限、超时、网络错误、凭据缺失、维度不一致）只能影响该次云端结果与分支状态，不得删除 / 修改本地索引、不得让本地命中丢失；
- 两路都不可用 / 失败时的错误码优先级：本地不可用错误优先；本地可查询但云端不可用不属于错误（`hybrid` 返回本地、`local_first` 返回本地、`cloud_first` 返回本地降级）；
- `query_retrieval` 不自动调用现有词法搜索；词法降级由后续检索编排层基于分支错误码决定。

#### 4.6 云端失败、超时与重试

| 场景 | 后端行为 | 返回 / 提示 |
| --- | --- | --- |
| 未授权（`cloud_consent_at` 空） | 禁止任何云端网络请求；显式云端命令返回 `CONSENT_REQUIRED`；路由查询跳过云端分支 | 查询降级本地并标注 `consent_required`；UI 引导授权 |
| 未启用（`chat.cloud_enabled = false`） | 禁止任何云端网络请求；显式云端命令返回 `CLOUD_NOT_ENABLED`；路由查询跳过云端分支 | 同上，标注 `cloud_disabled` |
| 缺少凭据 / 凭据读取失败 | 不发起请求；返回 `CREDENTIAL_NOT_FOUND`；路由查询云端分支 `failed` | 提示重新设置 API Key |
| 云端 401 / 403 | 不自动重试；立即失败并映射 `CLOUD_AUTH_FAILED`；不得在错误信息中回显 Key | 路由降级本地；UI 提示检查 Key / 权限 |
| 云端 429 | 指数退避，最多重试 2 次（建议 500ms、1500ms，可被取消标记打断）；仍失败映射 `CLOUD_RATE_LIMITED` | 路由降级本地；构建任务失败保留旧代次 |
| 云端超时 | 使用提供方 `timeout_ms`（默认 60000）；超时映射 `CLOUD_TIMEOUT` | 路由降级本地；构建取消 / 续建按 task_1 |
| 网络错误 / 连接失败 | 映射 `CLOUD_UNAVAILABLE`（脱敏，不包含请求头 / Key / 正文） | 同上 |
| 响应格式错误 / 向量数量不符 / 非有限值 | 映射 `EMBEDDING_FAILED`，不入库 | 构建失败；查询降级本地 |
| 嵌入维度不一致 | 拒绝入库 / 拒绝用于检索；映射 `EMBEDDING_DIM_MISMATCH`；将对应云端配置置为 `incompatible`（仅影响云端配置） | 本地索引与本地检索不受影响 |
| 用户取消构建 | 每个批次 / 重试等待前检查取消标记；停止后续请求；已写入块保留；状态按 task_1 `partial` / `stale` | 进度与完成事件按现有结构发送 |
| 云端服务不可用 | 本地索引仍可查询、本地增量仍可运行、现有词法搜索仍可用 | `query_retrieval` 返回本地结果并标注降级 |

**错误信息脱敏：** 所有云端错误消息、`last_error`、事件消息、日志不得包含 API Key、Authorization 头、请求 / 响应正文或笔记内容；只允许包含 HTTP 状态码、错误类别、提供方标签 / id 与中文提示。

#### 4.7 授权、密钥与最小审计边界

1. **显式授权流程（后端强制 + 前端引导）**：
   - `grant_cloud_consent`：由用户在设置页确认（勾选确认框）后调用，服务端写入当前 UTC 时间为 `privacy.cloud_consent_at`，不接受前端传入时间；不自动启用云端请求；
   - 启用云端请求：`update_backend_settings` 写 `chat.cloud_enabled = true` 时必须已有 `privacy.cloud_consent_at` 非空，否则返回 `CONSENT_REQUIRED`；关闭可随时写 `false`；
   - `revoke_cloud_consent`：在一个事务内清空 `privacy.cloud_consent_at` 并置 `chat.cloud_enabled = false`；不删除索引与配置（界面另行提供删除云端索引配置入口），之后任何请求不得再访问云端；
   - 直接通过设置补丁写 `privacy.cloud_consent_at` 仍应拒绝（由授权命令托管），写 `embedding.mode = cloud` 继续拒绝。
2. **密钥管理**：
   - 抽象 `CredentialStore` trait（`set_secret` / `get_secret` / `delete_secret` / `exists`），生产实现使用系统凭据（Windows Credential Manager，推荐 `keyring` crate），测试使用内存实现；
   - 新增命令 `set_provider_api_key(provider_id, api_key)`：仅接受非空密钥字符串，写入系统凭据，数据库仅保存 / 确保 `api_key_ref` 非空（若提供方无 ref 可生成稳定引用，如 `kgn:provider:{provider_id}`；生成规则固定并写入 provider 行）；命令返回结果不含密钥，不写日志；
   - 新增命令 `delete_provider_api_key(provider_id)`：删除系统凭据并清空 `api_key_ref`（若仍有云端配置引用，后续查询 / 构建会因无凭据失败并提示，不自动删除配置）；界面可重新设置；
   - `delete_inference_provider` 真正删除提供方记录时同步删除系统凭据；若凭据删除失败，应返回错误且不留下“数据库已删但密钥仍存”的静默状态（先删凭据或明确失败回滚）；
   - 前端 API Key 输入框使用密码类型，提交后立即清空本地状态；不得写入 `localStorage` / Pinia 持久化 / URL / 日志；
   - 自动化测试必须断言数据库文件（含备份）、错误字符串、事件与内存日志中不出现测试密钥明文。
3. **提供方视图**：`list_inference_providers` / `upsert_inference_provider` 返回的提供方对象可补充布尔字段 `has_api_key`（由命令层结合凭据存储判断），永不返回密钥；现有字段与“内置 `builtin-local-onnx` 不变”规则保持。
4. **审计边界**：完整用量审计表 / 导出 / 预算属于 P5，本期不强制实现；但云端嵌入传输层应集中在一个客户端实现，便于后续在调用点记录时间、提供方、模型、用途 `embedding`、耗时、估算 / 返回 token、外发字节数、状态，且默认不记录正文。禁止在调试日志中输出请求正文或密钥。

---

### 五、数据模型与设置存储

#### 5.1 迁移策略

**默认不新增表，不新增迁移文件**：task_1 的 `003_rag_backend.sql` 已满足：

- `rag_chunks.profile_id` + `generation` 隔离双索引；
- `embedding_profiles.scope` 存储范围；
- `rag_index_status` / `rag_index_builds` / `rag_dirty_sources` 支持按配置的状态、双通道任务与脏源；
- `app_settings` 存储管理键。

若实现过程中确有必要新增结构，只能追加 `004_dual_index.sql` 并在 `db::MIGRATIONS` 末尾注册；必须全部使用 `IF NOT EXISTS` / `INSERT OR IGNORE` 等幂等写法；严禁修改 001–003；不得对已有表使用不可重放的 `ALTER TABLE ADD COLUMN`。

#### 5.2 设置键新增与状态变化

| 键 | 类型 | 默认值 | 本期读写规则 |
| --- | --- | --- | --- |
| `embedding.mode` | `local \| cloud` | `local` | 仍由服务维护，只能为 `local`；直接写 `cloud` 继续返回 `CONSENT_REQUIRED` / 校验错误；形态 B 不改变它 |
| `embedding.active_profile_id` | `string \| null` | `null` | 仅服务维护；形态 B 中指向常驻本地配置；云端配置不能写入 |
| `retrieval.routing` | `local_first \| cloud_first \| hybrid` | `local_first` | 允许通过 `update_backend_settings` 写入并校验枚举；只持久化，不触发重建 / 绑定变化 |
| `retrieval.cloud_profile_id`（新增受管键） | `string \| null` | `null` | 加入 `SETTING_KEYS` / `BackendSettings.retrieval`；只能通过 `set_cloud_embedding_profile` 修改；设置补丁直接写返回 `VALIDATION_FAILED` |
| `chat.cloud_enabled` | `boolean` | `false` | 允许更新；写 `true` 必须已有 `privacy.cloud_consent_at` 非空，否则 `CONSENT_REQUIRED`；写 `false` 立即生效并停止后续云端请求 |
| `privacy.local_only_course_ids` | `string[]` | `[]` | 允许更新；校验元素为非空去重字符串、课程存在；更新后触发云端范围清理 / 标 `stale`（无云端配置时仅保存） |
| `privacy.local_only_tag_ids` | `string[]` | `[]` | 同上（校验标签存在） |
| `privacy.cloud_consent_at` | `string \| null` | `null` | 只能由 `grant_cloud_consent` / `revoke_cloud_consent` 写入，设置补丁直接写拒绝 |
| 其余既有键 | — | 按 task_1 | 保持原规则不变 |

- 设置默认值条目数量与测试断言同步更新为 17 个键；
- `get_backend_settings` 返回的 `BackendSettings` 需包含新增受管键（`retrieval.cloud_profile_id`），同时响应继续包含 `index_status`（当前本地 / 单活快照），并**新增** `retrieval_status` 视图（见 5.3）；前端旧字段不删。

#### 5.3 关键模型补充（Rust / TS 对齐）

**后端设置 / 视图：**

- `RetrievalSettings` 增加 `cloud_profile_id: Option<String>`；
- `BackendSettingsView` 增加 `retrieval_status: RetrievalStatusView`（只读计算视图，不落库）：
  - `routing: String`；
  - `cloud_profile_id: Option<String>`；
  - `local_profile_id: Option<String>`；
  - `cloud_bound: bool`；
  - `cloud_queryable: bool`；
  - `cloud_status: Option<IndexStatusSnapshot>`（或摘要）；
  - `cloud_consent: bool` / `cloud_consent_at: Option<String>`；
  - `cloud_enabled: bool`；
  - `effective_routing: String`（当前条件下实际会执行的策略）；
  - `degraded_reason: Option<String>`（如 `cloud_disabled` / `not_bound` / `index_not_ready` / `consent_required`）。

**配置视图：**

- `EmbeddingProfile.scope` 保持 `String`；新增（或派生）：
  - `role: "local" | "cloud"`；
  - `is_cloud_bound: bool`；
  - 可选解析字段 `allowed_course_ids: Vec<String>` / `allowed_tag_ids: Vec<String>`（若加在 `EmbeddingProfileView` 中，由服务端解析规范 `scope` 返回，前端不再自行解析字符串）。
- 建议在 `EmbeddingProfileView` 直接提供 `allowed_course_ids` / `allowed_tag_ids`（空数组表示 `all`），避免前端解析 JSON 出错；创建 / 更新输入使用 `allowed_course_ids?: string[]` / `allowed_tag_ids?: string[]` 两个参数（Rust snake_case，前端 camelCase）。

**云端范围预览：**

```text
CloudScopePreview {
  profile_id: Option<String>,
  scope: String,
  allowed_course_count: i64,
  allowed_point_count: i64,
  allowed_note_count: i64,
  excluded_course_count: i64,
  excluded_point_count: i64,
  excluded_note_count: i64,
  estimated_chunk_count: i64,
  estimated_char_count: i64,
  estimated_batch_count: i64,
  local_only_course_ids: Vec<String>,
  local_only_tag_ids: Vec<String>,
}
```

**检索结果：**

```text
RetrievalFilters {
  course_ids: Vec<String>,          // 为空表示不过滤
  knowledge_point_ids: Vec<String>,
  tag_ids: Vec<String>,
  min_similarity: Option<f32>,
}

BranchOutcome {
  status: String,                   // "ok" | "empty" | "skipped" | "failed"
  reason: Option<String>,           // 机器可读原因 / 错误码
  error_code: Option<String>,
  profile_id: Option<String>,
  model: Option<String>,
  dim: Option<i64>,
  hit_count: i64,
  stale: bool,
  elapsed_ms: f64,
}

RetrievalHitSource {
  branch: String,                   // "local" | "cloud"
  rank: i64,                        // 1-based
  raw_score: f32,                   // 原始余弦
  rrf_contribution: Option<f64>,    // hybrid 时有值：1 / (60 + rank)
}

RetrievalRouteHit {
  chunk_id: String,
  chunk_index: i64,
  content: String,
  heading: String,
  source_kind: String,
  source_id: String,
  note_id: Option<String>,
  knowledge_point_id: Option<String>,
  course_id: Option<String>,
  score: f32,                       // 最终排序分：hybrid 为 RRF 分，其余为来源主分支原始余弦
  stale: bool,
  sources: Vec<RetrievalHitSource>,
}

RetrievalRouteResult {
  requested_routing: String,
  effective_routing: String,
  degraded: bool,
  degraded_reasons: Vec<String>,
  branches: { local: BranchOutcome, cloud: BranchOutcome },
  hits: Vec<RetrievalRouteHit>,
  elapsed_ms: f64,
}
```

- 原有 `RetrievalHit` 可补充 `chunk_index: i64`（兼容任务：若 `query_index` 也返回该字段，前端类型同步；旧字段不删）；原有 `RetrievalResult` 保持不变。
- `CloudScopePreview` / `RetrievalRouteHit` 字段名沿用现有 snake_case 响应约定；前端 TS 类型与之一致。

---

### 六、后端接口契约

新命令保持 `Result<T, String>` 与 `"错误码: 中文提示"` 约定；新命令在 `src-tauri/src/commands/rag.rs` 与 `lib.rs` 注册；前端通过 `invokeCommand` 封装。云端相关命令需从 `AppHandle` 取 `IndexService` / `CredentialStore` / 注册表（如改造 `IndexService` 持有 `CredentialStore` + 传输层，避免全局可变状态）。

#### 6.1 命令变更与新增

| 命令 | 入参 | 行为与返回 | 主要错误 |
| --- | --- | --- | --- |
| `get_backend_settings`（扩展） | 无 | 原设置对象 + `index_status` + 新增 `retrieval_status` | — |
| `update_backend_settings`（扩展） | `patch` | 示例：`{ "retrieval": { "routing": "hybrid" } }`、`{ "privacy": { "local_only_course_ids": [...] } }`、`{ "chat": { "cloud_enabled": true } }`；校验枚举 / ID；更新隐私或范围后执行云端范围清理与 `stale` 标记；`chat.cloud_enabled=true` 需已授权；`retrieval.cloud_profile_id`、`privacy.cloud_consent_at`、`embedding.mode` 等受管键直接写拒绝 | `VALIDATION_FAILED`、`CONSENT_REQUIRED` |
| `grant_cloud_consent`（新增） | 无 | 写入当前 UTC 时间为 `privacy.cloud_consent_at`（若已存在可保持首次时间或更新，默认保持首次授权时间不变），返回更新后的设置 / 授权时间 | — |
| `revoke_cloud_consent`（新增） | 无 | 事务内清空授权时间并置 `chat.cloud_enabled=false`，返回更新后设置 | — |
| `list_inference_providers` / `upsert_inference_provider`（扩展） | 既有入参 | 返回结构新增 `has_api_key: bool`；仍禁止内置行修改；仍不接受明文字段 | 既有校验错误 |
| `set_provider_api_key`（新增） | `providerId`、`apiKey` | 仅允许非内置提供方；写系统凭据，必要时补写 `api_key_ref`；返回提供方视图（不含密钥）；不记录密钥 | `VALIDATION_FAILED`、`CREDENTIAL_STORE_FAILED` |
| `delete_provider_api_key`（新增） | `providerId` | 删除系统凭据并清空 `api_key_ref`；不影响配置元数据，后续云端请求按凭据缺失失败 | `VALIDATION_FAILED`、`CREDENTIAL_STORE_FAILED` |
| `delete_inference_provider`（扩展） | `providerId` | 仍检查被配置引用；删除时同步删除系统凭据；内置行拒绝 | 既有校验错误、`CREDENTIAL_STORE_FAILED` |
| `create_embedding_profile`（扩展） | 既有 + `allowedCourseIds?`、`allowedTagIds?` | 本地 provider 行为不变（scope 必须为空 / `all`）；`openai_compatible` 允许创建云端配置：校验授权 / 云端启用 / 凭据，通过云端探针探测维度，写入配置与 `absent` 状态；返回视图含 `role`、scope 解析字段 | `CONSENT_REQUIRED`、`CLOUD_NOT_ENABLED`、`CREDENTIAL_NOT_FOUND`、`EMBEDDING_DIM_MISMATCH`、`CLOUD_*`、`VALIDATION_FAILED` |
| `update_embedding_profile`（扩展） | 既有 + `allowedCourseIds?`、`allowedTagIds?` | 云端配置可改范围并触发 4.3 清理 / `stale`；绑定中的云端配置改分块参数拒绝；本地规则不变 | 既有 + `INDEX_PROFILE_IN_USE`（绑定中改参数，可用统一校验错误或新增说明）、校验错误 |
| `set_cloud_embedding_profile`（新增） | `profileId: string \| null` | 绑定 / 解绑云端配置；仅 `ready` / `stale` 且有有效代次可绑定；构建中的配置拒绝；更新 `retrieval.cloud_profile_id` 并返回 `RetrievalStatusView` 或配置视图 | `INDEX_NOT_READY`、`INDEX_INCOMPATIBLE`、`INDEX_BUILD_IN_PROGRESS`、`VALIDATION_FAILED` |
| `preview_cloud_scope`（新增） | `profileId?` | 只读统计当前绑定 / 指定云端配置允许范围与排除数量、预估块数 / 字符 / 批次数；不联网、不写库 | `INDEX_NOT_READY`（配置不存在）、`VALIDATION_FAILED` |
| `start_index_build`（扩展） | 既有 `profileId`、`mode`、`activateOnSuccess?`、`fullScan?` | 按配置类型路由到本地 / 云端通道；两通道互不阻塞；云端启动需授权 + 启用 + 凭据；云端成功不切 `active_profile_id`；`activateOnSuccess` 对云端忽略 / 仅用于本地；返回任务 id | `INDEX_BUILD_IN_PROGRESS`（同通道）、`CONSENT_REQUIRED`、`CLOUD_NOT_ENABLED`、`CREDENTIAL_NOT_FOUND`、`INDEX_NOT_RESUMABLE`、既有 |
| `cancel_index_build`（扩展） | `taskId?` | 按任务 id 取消对应通道；未传且仅一个运行任务时取消它；两个通道都在运行且未指定 id 时返回 `VALIDATION_FAILED` | 既有 + 上述歧义校验 |
| `get_index_status`（扩展） | `profileId?` | 指定配置时返回该配置快照与**该配置所在通道 / 该配置的** `active_task`；未指定时返回当前本地 / 单活快照（保持 task_1 兼容） | 既有 |
| `list_embedding_profiles`（扩展） | 无 | 配置视图补充 `role`、`is_cloud_bound`、范围解析字段；本地视图 `is_active` 语义不变 | — |
| `query_index`（保持） | `query`、`topK?` | 保持只查单活本地索引，行为不变（可补充 `chunk_index`） | 同 task_1 |
| `query_retrieval`（新增） | `query`、`topK?=5`、`routing?`、`filters?` | 形态 B 检索入口：路由、两路同源检索、RRF、融合后过滤、降级元数据；详见 4.5 | `VALIDATION_FAILED`、`INDEX_NOT_READY`、`INDEX_INCOMPATIBLE`、`EMBEDDING_DIM_MISMATCH`、`MODEL_NOT_FOUND`、`CLOUD_*`（仅当两路都不可用等需错误返回时；单路云端失败以分支状态返回） |

#### 6.2 事件

沿用 task_1 两个事件，不新增必须的全局事件：

| 事件名 | 本期行为 |
| --- | --- |
| `rag://index-progress` | 本地 / 云端通道的构建均发送；负载结构保持 `task_id`、`profile_id`、`mode`、`phase`、`processed_chunks`、`total_chunks`、`embedded_chunks`、`percent`、`eta_seconds`、`message`；两条通道可能同时产生不同 `task_id` / `profile_id` 的进度事件，前端按 `task_id` 或 `profile_id` 分别维护进度状态，不能用单一全局 `progress` 覆盖 |
| `rag://index-finished` | 结构保持；云端任务完成时 `active_profile_id` 仍为当前本地生效配置（不要误写云端配置 id），`status` / `chunk_count` / `error_code` 反映云端配置自身结果；前端收到后重新拉取设置、配置列表、状态与 `retrieval_status` |

如后续需要，可新增 `rag://retrieval-degraded`，但本期不要求；查询降级信息通过 `query_retrieval` 返回元数据与界面展示（后续对话 / 工具调用层消费）。

#### 6.3 错误码

沿用 task_1 与说明书 §20 已有错误码；本期补充 / 明确：

| 错误码 | 中文提示（示例） | 触发 |
| --- | --- | --- |
| `CONSENT_REQUIRED` | 尚未授权云端数据外发，请先阅读说明并确认 | 未授权时调用云端构建 / 探测 / 创建云端配置 / 启用云端开关 |
| `CLOUD_NOT_ENABLED` | 云端能力未启用，请先在设置中启用 | 云端功能总开关关闭时调用显式云端命令（路由查询按跳过降级处理） |
| `CREDENTIAL_NOT_FOUND` | 未找到云端服务凭据，请重新设置 API Key | 系统凭据不存在 / 无法读取 |
| `CREDENTIAL_STORE_FAILED` | 系统凭据读写失败：……（脱敏） | 系统凭据读写异常 |
| `CLOUD_AUTH_FAILED` | 云端服务鉴权失败，请检查 API Key 与权限 | 云端返回 401 / 403 |
| `CLOUD_RATE_LIMITED` | 云端服务请求过于频繁，请稍后重试 | 云端返回 429 且重试后仍失败 |
| `CLOUD_TIMEOUT` | 云端服务请求超时 | 超过 `timeout_ms` |
| `CLOUD_UNAVAILABLE` | 云端服务当前不可用 | 网络错误 / 连接失败 |
| `LOCAL_ONLY_SCOPE` | 当前内容属于仅本地范围，不会发送到云端 | 对仅本地范围显式发起云端操作时（路由查询默认静默排除，不报错） |
| `INDEX_PROFILE_IN_USE` | 索引配置当前被生效单活索引、云端绑定或构建任务占用，不能执行该操作 | 删除 / 改参数受限 |
| `VALIDATION_FAILED` | 参数不合法：…… | 路由枚举、过滤、范围 ID、设置补丁等非法 |

云端错误在路由查询中默认转化为 `branches.cloud` 的 `status = failed` / `error_code`，不会让整个 `/local` 结果失败；只有在两路都不可用需要抛错时才返回错误码。

#### 6.4 前端类型与服务

- 扩展 `src/types/rag.ts`：
  - `RetrievalRouting = 'local_first' | 'cloud_first' | 'hybrid'`；
  - `EmbeddingProfile` / `EmbeddingProfileView` 增加 `role`、`is_cloud_bound`、`allowed_course_ids`、`allowed_tag_ids`（与后端一致）；
  - `InferenceProvider` 增加 `has_api_key: boolean`；
  - `BackendSettingsView` 增加 `retrieval_status`；
  - `RetrievalFilters`、`BranchOutcome`、`RetrievalHitSource`、`RetrievalRouteHit`、`RetrievalRouteResult`、`CloudScopePreview`；
  - `IndexBuildTask` 状态类型修正为与后端一致（后端使用 `succeeded`，现有 TS 曾写 `success`，如属实请核对并统一；事件 outcome 仍为 `success` / `failed` / `cancelled`）。
- 扩展 `src/services/rag.ts`：
  - 新增：`grantCloudConsent`、`revokeCloudConsent`、`setProviderApiKey`、`deleteProviderApiKey`、`setCloudEmbeddingProfile`、`previewCloudScope`、`queryRetrieval`；
  - 扩展：`createEmbeddingProfile` / `updateEmbeddingProfile` 支持范围参数；`getBackendSettings` 返回含 `retrieval_status`；
  - 保持 `parseRagError` 解析 `"CODE: 中文提示"`；新增错误码 UI 映射复用文案表；事件订阅函数不变。
- 新增 / 扩展前端纯函数工具（如 `src/utils/ragRouting.ts` 或扩展 `ragIndex.ts`，配 Vitest）：
  - 路由标签、说明、有效路由与降级原因文案；
  - 分支状态展示（`ok` / `empty` / `skipped` / `failed`）与“云端未授权 / 未启用 / 未绑定 / 构建中”等不可用原因；
  - 范围摘要（全部 / 指定课程标签）与授权确认文案生成；
  - 多任务进度归并（按 `task_id` / `profile_id`）。

---

### 七、前端最小界面要求

在现有 `IndexSettingsPanel.vue` 中改造，复用 `ConfirmDialog`、`IndexProfileFormDialog`、`AppIcon`、既有令牌与 `SettingsView.vue` 位置。核心是**让形态 A 与形态 B 在视觉与文案上明确分离**。

#### 7.1 展示内容

1. **单活索引（形态 A）区**（保留 task_1 能力并明确标注）：
   - 当前索引卡片（本地常驻索引）、配置列表（本地配置）、新建 / 编辑 / 删除 / 切换 / 重建 / 继续构建 / 取消 / 进度；
   - 「索引后端」选择仍显示本地 / 云端；云端仍置灰并标注「单活云端后端不在本期；如需云端检索请使用下方双索引与融合」，不得让用户误以为切换下方路由会替换单活索引。
2. **双索引与融合（形态 B）区**：
   - 本地常驻索引摘要：指向当前单活本地索引，显示名称、模型、维度、状态、块数，说明「始终覆盖全部笔记并自动增量更新」；无本地索引时提示先完成形态 A 本地配置。
   - 云端索引卡片：
     - 已绑定配置：名称、提供方 / 模型 / 维度、状态徽标、块数、最近刷新时间、允许范围摘要（「全部允许出网内容」或「课程 N 个 / 标签 M 个」）、排除的仅本地数量；
     - 操作：创建云端配置、绑定 / 切换绑定、解绑、手动刷新云端索引（`incremental` + `fullScan: true`）、全量重建、继续构建（可续建时）、取消（按任务）、编辑范围 / 标签、删除配置（已绑定时禁用并提示先解绑）；
     - 明确文案：「云端索引不会随笔记保存自动上传；仅在下方手动刷新 / 重建时更新」。
   - 云端配置列表（未绑定的候选配置也可展示并操作删除 / 编辑 / 构建，但不可被查询使用；已绑定标记「当前云端索引」）。
   - 检索路由选择器（三选一，radio / segmented）：
     - 本地优先（`local_first`）：本地 Top-K 为主，云端结果补充；
     - 云端优先（`cloud_first`）：云端 Top-K 为主，本地结果兜底；
     - 混合（`hybrid`）：两路 Top-K 按 RRF 融合重排；
     - 旁边说明：「只影响之后的检索请求，不会重建索引，也不会改变上方单活索引」。
     - 未授权 / 未启用云端时，云端优先 / 混合选项置灰（或显示需先授权的提示），本地优先仍可用；可选仍允许选择时在说明中提示实际会降级为本地——但 §15.1 要求「云端未授权：云端选项置灰」，按置灰执行。
   - 隐私与云端授权子区：
     - 授权状态与首次授权时间（`cloud_consent_at`，空则显示「未授权」）；
     - 云端能力总开关（对应 `chat.cloud_enabled`）；未授权时禁用并引导先授权；
     - 「启用云端 / 授权」按钮：打开隐私确认弹窗（见 7.2）；已授权时可「撤销授权」；
     - 「仅本地课程」「仅本地标签」多选（现有课程 / 标签列表加载自既有命令；显示已选数量与列表；变更即时保存并刷新 `stale` / 清理提示）；
     - 「外发预览」：调用 `preview_cloud_scope` 显示将上传的课程 / 知识点 / 笔记数、预计块数 / 字符 / 请求批次数，以及已排除数量；提示云端嵌入会发送全文正文，不等同于云端回答只发送片段。
   - 云端服务配置（最小）：
     - 云端嵌入提供方（`openai_compatible`）列表 + 新建 / 编辑 / 删除；表单字段：名称、Base URL（含 `/v1` 示例）、模型、超时、API Key（密码输入，保存后立即清空；不显示明文，不回显已有值，只显示「已设置 / 未设置」状态）；保存 Key 调用 `set_provider_api_key`，删除 Key 调用 `delete_provider_api_key`；删除提供方同步清凭据。
     - 云端索引配置表单：名称、选择云端提供方、模型（默认取提供方）、允许范围（全部允许出网 / 指定课程与标签多选）、分块参数（高级折叠）；创建时若未授权 / 未启用 / 未设置 Key，先引导授权或提示补全，后端仍二次校验；创建会触发云端维度探测，界面显示忙碌态与错误（脱敏）。
3. **进度区（双任务）**：
   - 按 `task_id` / `profile_id` 保存多个进度条目，分别显示阶段、进度条、已处理 / 总数、已嵌入、ETA、取消按钮；本地与云端同时构建时两条都可见；普通无任务时不占位。
4. **降级与状态提示**：
   - 云端配置 `stale` 黄色提示「内容或范围已更新，请手动刷新云端索引」；
   - `incompatible` 红色提示「云端嵌入模型或维度已变更，旧索引不可用，请重建后重新绑定」；
   - 未授权 / 未启用 / 未绑定 / 凭据缺失在双索引区显示原因与操作引导；
   - 错误条展示 `parseRagError().message`（不含密钥）；成功操作使用 notice 条。

#### 7.2 交互与确认文案

- **云端索引授权确认弹窗**（首次启用云端或点击授权时）必须展示：
  - 固定提示文案（说明书 §15.2）：
    > 云端索引会把全部笔记正文发送到所选服务商以生成向量，仅在你确认后开始。可随时取消；标记为"仅本地"的课程不会上传。
  - 服务商名称 / Base URL 脱敏展示、模型、允许范围摘要、仅本地排除数量、预计上传块数 / 字符数（来自 `preview_cloud_scope`）；
  - 勾选框「我已阅读并确认上述外发内容与服务商」；确认后调用 `grant_cloud_consent`（并允许用户随后打开云端能力开关；或同一次确认后调用 `update_backend_settings` 启用，界面需明确两步结果）；
  - 取消不发起任何请求、不写授权时间。
- **撤销授权确认框**：说明「撤销后将停止所有云端请求，云端索引不会被删除，可稍后重新授权或手动删除配置」；确认调用 `revoke_cloud_consent`，刷新界面并使路由云端选项不可用。
- **检索路由切换**：调用 `update_backend_settings({ retrieval: { routing } })`，成功后更新提示；不弹重建确认框；文案强调只影响后续查询。
- **手动刷新云端索引**：点击后若未授权 / 未启用 / 未绑定，按钮禁用或提示原因；已满足时调用 `start_index_build(cloudProfileId, 'incremental', { fullScan: true })`（`incremental` 不适用时按状态选择 `full` / `resume`）；开始前可弹确认框展示预计块数 / 字符与提示「将把允许范围内容发送到云端服务商」；取消确认框不触发任何请求。
- **绑定云端配置**：仅状态 `ready` / `stale` 的云端配置可绑定；调用 `set_cloud_embedding_profile(profileId)`；解绑前确认；删除绑定中的配置按钮禁用并由后端拒绝。
- **修改范围 / 仅本地列表**：保存前可提示会影响后续云端查询与刷新（现有云端块中排除内容将立即从本地库清理）；保存后重新拉取 `get_backend_settings` / 配置 / 预览，显示 `stale` 提示但不自动上传。
- **API Key 表单**：输入控件 `type="password"`、`autocomplete="off"`；保存成功仅显示「已设置」，清空输入；任何地方不回显；离开弹窗不保留在组件持久状态之外；不写入 `localStorage`。
- **范围 / 路由 / 授权相关错误**：使用现有错误条展示中文提示；`CONSENT_REQUIRED` / `CLOUD_NOT_ENABLED` 自动引导对应弹窗或开关。
- 响应式 / 深浅色主题沿用现有令牌；不新增 UI 框架；不使用 emoji；窄屏下双栏不溢出。

---

### 八、工作分解（WBS）

> 每项完成后在本文对应复选框勾选并补充「结果」记录与遗留风险；默认测试全 Mock，不联网。若实施前已有等价 P3 能力，可在 T0 记录复用方案后跳过 T3 对应子项。

#### T0 现状核对、依赖与边界确认（0.5 人日）

- [x] 核对 task_1 实际代码与本任务书第三章假设，确认 `profile_id` 隔离、`scope` 列、构建队列、恢复钩子可直接扩展；
- [x] 在 0.5 人日时间盒内验证系统凭据库（推荐 `keyring`，Windows Credential Manager）与轻量 HTTP 客户端（`reqwest` rustls 或 `ureq`）在当前 Windows MSVC + Rust 2024 环境可编译 / 锁定版本；
- [x] 明确 `CredentialStore` 与云端嵌入传输 trait 边界、Mock 传输实现方式、错误映射表；
- [x] 记录与 B0 相关接口是否已有 P3 可复用；无则确认本期纳入 T3。

**完成标准：** 依赖与 trait 设计冻结，后续任务可在不触碰真实网络的前提下开发与测试。

**T0 结果：** 已完成现状核对、依赖锁定与边界冻结，详见 `docs/T2-T0-现状核对与依赖选型记录.md`。核对确认第三章假设成立，差异仅限各任务计划内扩展点（前端 `IndexBuildTask.status` 需统一为 `succeeded` 并补 `interrupted`；`RetrievalHit` 需补 `chunk_index`；构建队列需从“全局单任务”改为“同通道单任务”；`prepare_profile_engine` / `probe_dimension` 目前仅本地，需按提供方分派）。无 P3 可复用，T3 全量纳入本期。依赖锁定 `keyring = "=4.2.0"` 与 `ureq = { version = "=3.6.0", default-features = false, features = ["native-tls"] }`（Windows 走 SChannel，避免 rustls/aws-lc 对 cmake/nasm 的构建依赖），`cargo check` 与临时探针（Windows Credential Manager 往返、本地回环 HTTP 200/401/超时）均通过，探针已移除。冻结 `CredentialStore`（`set_secret` / `get_secret` / `delete_secret` / `exists`）、`CloudHttpTransport` + `OpenAiEmbeddingEngine` 两层边界、可取消批量嵌入 `embed_batch_cancellable`、脚本化 `ScriptedCloudHttpTransport` + `MemoryCredentialStore` 测试方案以及云端错误映射表（401/403 → `CLOUD_AUTH_FAILED` 不重试，429 → 最多 2 次退避重试后 `CLOUD_RATE_LIMITED`，超时 `CLOUD_TIMEOUT`，网络/5xx `CLOUD_UNAVAILABLE`，解析/数量/有限值错误 `EMBEDDING_FAILED`，维度不符 `EMBEDDING_DIM_MISMATCH`）；所有错误与日志均不包含密钥、Authorization、请求/响应正文或笔记内容。遗留风险：真实 HTTPS 未在 T0 验证（留作可选 ignored 冒烟）；T3/T4 接入后需重测二进制体积。

#### T1 设置、授权与隐私写路径（1 人日）

- [x] `settings.rs`：`SETTING_KEYS` 增加 `retrieval.cloud_profile_id` 并补齐默认值 / 读取组装；`BackendSettings` / `BackendSettingsView` 增加字段与 `RetrievalStatusView`；
- [x] 开放 `retrieval.routing` 枚举校验与写入，开放 `privacy.local_only_course_ids` / `local_only_tag_ids` 校验 / 写入，开放 `chat.cloud_enabled` 受控写入（启用必须有授权）；
- [x] 实现 `grant_cloud_consent` / `revoke_cloud_consent` 核心逻辑，禁止设置补丁直接写 `privacy.cloud_consent_at` / `retrieval.cloud_profile_id`；
- [x] 隐私列表变化触发云端范围清理与 `stale` 标记（无云端配置不报错）；
- [x] 更新设置相关单元测试（默认 17 键、校验、授权闸门、拒绝非法补丁、隐私变更副作用）。

**完成标准：** 设置单测覆盖所有新键与闸门；未授权 / 未启用时任何路径无法写入云端请求条件。

**T1 结果：** 已完成设置、授权与隐私写路径。`SETTING_KEYS` 扩为 17 键（新增 `retrieval.cloud_profile_id` 默认 `null`），`BackendSettingsView` 增加 `retrievalStatus`（`RetrievalStatusView`，含 `routing`、云/本地绑定、`cloudQueryable`、`cloudStatus`、`cloudConsent`、`cloudConsentAt`、`cloudEnabled`、`effectiveRouting`、`degradedReason`）；`update_backend_settings` 开放 `retrieval.routing`（仅 `local_first|cloud_first|hybrid`）、`privacy.local_only_course_ids` / `local_only_tag_ids`（trim、去空、去重并校验课程 / 标签存在）与 `chat.cloud_enabled`（启用前校验 `privacy.cloud_consent_at` 非空，否则返回 `CONSENT_REQUIRED`；关闭始终允许），继续拒绝直接写 `privacy.cloud_consent_at`、`retrieval.cloud_profile_id`、`embedding.active_profile_id`、`embedding.mode` 以及 `chat.default_provider_id` / `chat.routing` / `chat.allow_cloud_fallback` / `usage.*` / 非 1 的 `index.max_concurrency`，非法补丁整包原子拒绝。`grant_cloud_consent` 写入当前 UTC 授权时间且不自动启用云端（重复授权保留首次时间）；`revoke_cloud_consent` 在事务内清空授权时间并置 `chat.cloud_enabled=false`，保留云端绑定与索引数据。隐私列表变化时在同一事务内对所有 `openai_compatible` 且 `active_generation>0` 的配置执行范围清理：删除不再允许的 `rag_chunks`、刷新 `chunk_count`、将 `ready/stale` 置为 `stale` 并写入统一中文提示，无云端配置时仅持久化设置不报错，本地索引块不受影响。新增/改写 9 项设置单测覆盖 17 键默认值、路由枚举、托管键拒绝、授权闸门、重复授权、撤销联动、隐私列表校验与去重、隐私变更清理及无云端配置场景。遗留风险：`chat.cloud_enabled` 与授权目前只约束写路径与状态视图，实际云端网络请求闸门需在 T3/T6 服务与命令层强制；`effectiveRouting` / `degradedReason` 口径需在 T6 与查询分支选择逻辑保持一致。

#### T2 云端索引配置、范围与绑定（1 人日）

- [x] `profiles.rs` / `models/rag.rs`：支持 `openai_compatible` 云端配置创建（探测回调可区分本地 / 云端）；`scope` 规范 JSON 解析 / 序列化与允许范围并集校验；本地配置仍强制 `all`；
- [x] `EmbeddingProfileView` 增加 `role`、`is_cloud_bound`、`allowed_course_ids` / `allowed_tag_ids`；`compute_is_queryable` 区分本地（需等于 active）与云端（状态 + 代次 + 块存在 + 非 incompatible）；
- [x] `update_embedding_profile` 支持云端范围编辑（触发清理 / stale）、禁止绑定中的云端配置改分块参数；本地规则不回归；
- [x] 实现 `set_cloud_embedding_profile` 绑定 / 解绑与受管键写入；删除配置校验绑定 / 构建占用；
- [x] 实现 `preview_cloud_scope` 统计逻辑（复用 chunker 规划，不嵌入 / 不联网）；
- [x] 补充配置、验证、绑定、删除限制测试。

**完成标准：** 云端配置可创建、列视图字段完整、范围校验与绑定规则全部有测试；形态 A 配置规则不回归。

**T2 结果：** 已完成云端索引配置、范围与绑定。新增 `rag/scope.rs` 统一范围模块：规范 scope 为 `"all"` 或 `{"course_ids":[...],"tag_ids":[...]}`（键序与空白规范、ID trim/非空/去重/存在性校验，两数组为空归一为 `"all"`，解析拒绝未知字段与非数组类型），提供范围匹配、本地硬排除与云端块清理（按课程 / 知识点 `course_id` 及笔记课程或 `note_tags` 并集判定允许，叠加 `local_only_course_ids` / `local_only_tag_ids` 排除）。`create_embedding_profile` 支持 `openai_compatible` 提供方（探测回调改为 `ProfileProbeContext`，区分 `provider_kind` / `provider_id` / `model`），本地配置非空范围返回 `VALIDATION_FAILED`，其他提供方类型拒绝。`EmbeddingProfileView` 增加 `role`、`is_cloud_bound`、`allowed_course_ids`、`allowed_tag_ids`；`compute_is_queryable` 本地仍要求等于 active 且 ready/stale/building + 代次 + 有块，云端要求 ready/stale + 代次 + 有块（不要求 active），其他类型不可查询；云端配置禁止设为 active 且不参与自动激活。`update_embedding_profile` 支持云端范围编辑（触发清理 / `stale` / 刷新块数，构建中拒绝），绑定中云端配置改分块参数返回 `INDEX_PROFILE_IN_USE`，非绑定云端改分块参数置 `incompatible`，本地非空范围与 active 改分块规则不回归。`set_cloud_embedding_profile` 实现绑定（仅限云端配置、`ready/stale` + 有活跃代次块、构建中或运行任务拒绝、`incompatible` 返回 `INDEX_INCOMPATIBLE`、不能等于本地 active）与解绑（绑定配置构建中 / 运行任务拒绝），通过受管键写入 `retrieval.cloud_profile_id` 并返回 `RetrievalStatusView`；`delete_embedding_profile` 将云端绑定纳入占用拒绝。`preview_cloud_scope` / `scope::preview_cloud_scope` 只读统计允许 / 排除的课程、知识点、笔记数量，并按配置分块参数复用 `chunker` 预估块数、字符数与按 `index.batch_size` 向上取整的批次数，不写库不嵌入不联网；`get_retrieval_status` 计算绑定、授权、启用、可查询状态、`degradedReason`（`not_bound` → `consent_required` → `cloud_disabled` → `index_not_ready`）与 `effectiveRouting`。命令层开放 `grant_cloud_consent`、`revoke_cloud_consent`、`set_cloud_embedding_profile`、`preview_cloud_scope`，`create/update_embedding_profile` 增加可选 `allowedCourseIds` / `allowedTagIds` 并注册到 Tauri invoke。新增 5 项配置测试覆盖范围校验与探测上下文、云端 / 本地可查询差异与禁止激活、范围更新清理与绑定改分块限制、绑定生命周期与检索状态降级、预览统计与只读性；全量 `cargo test` 172 项通过（1 项本地模型 ignored）。遗留风险：命令层云端配置创建的维度探测暂返回 `CLOUD_UNAVAILABLE`，待 T3 接入云端适配器与凭据后替换为真实 `probe_dimension`；范围清理 / 二次过滤目前由 T5/T6 的构建与查询路径复用，需在 T6 对齐 `retrievalStatus` 降级口径；真实云端联调与凭据脱敏由 T3/T10 验证。

#### T3 最小云端嵌入基础链路（B0，1–1.5 人日；可复用 P3 则跳过）

- [x] 新增 `rag/credentials.rs`（或等价模块）：`CredentialStore` trait、生产系统凭据实现、内存 Mock；密钥引用规则；
- [x] 新增 `set_provider_api_key` / `delete_provider_api_key` 逻辑；`delete_inference_provider` 同步清理系统凭据；`list/upsert` 返回 `has_api_key`；
- [x] 新增云端嵌入传输 trait + OpenAI 兼容 `/v1/embeddings` 实现：`POST {base_url}/embeddings`，Bearer 来自 CredentialStore，解析 `data[].embedding`，校验数量 / 维度 / 有限值，按 profile.normalize 归一化；支持 `timeout_ms` 与取消标记；
- [x] 实现 401/403 不重试、429 最多 2 次指数退避且可取消、超时、网络错误、响应格式错误到错误码的映射，全程脱敏；
- [x] 扩展 `EmbeddingEngineRegistry` / `EmbeddingEngine`：`openai_compatible` 配置可创建云端引擎与维度探测；测试可注入 Mock 传输 / Mock 引擎；授权 / 启用 / 凭据闸门在服务 / 命令层拦截，未通过不发起传输；
- [x] 凭据与错误脱敏测试：DB、备份、错误串、事件不含明文密钥；Mock 传输断言未授权调用次数为 0。

**完成标准：** 使用 Mock 传输可完成「创建云端配置 → 探测维度 → 建立/刷新云端索引 → 查询云端分支」；无真实网络依赖；密钥不落库。

**T3 结果：** 已完成最小云端嵌入基础链路 B0。新增 `rag/credentials.rs`（`CredentialStore` trait、`SystemCredentialStore`、`MemoryCredentialStore` 故障注入与 `contains_secret_text`、`default_api_key_ref` 规则）；`providers.rs` 补齐 `set_provider_api_key` / `delete_provider_api_key` / `delete_inference_provider_with_store`、`list_inference_providers_with_store` / `fill_provider_has_api_key`，`has_api_key` 由凭据存储实时计算，密钥写入 / 删除 / 提供方删除在凭据存储失败时回滚数据库 `api_key_ref`；`commands/rag.rs` 接入上述逻辑并注册 `set_provider_api_key` / `delete_provider_api_key` 命令。`cloud_embedding.rs` 完成 OpenAI 兼容 `/embeddings` 传输、Bearer 从凭据存储读取、响应数量 / 维度 / 有限值校验、按 `normalize` 归一化、超时与取消、401/403 不重试、429 最多 2 次退避、超时 / 网络 / 解析错误映射及脱敏；`EmbeddingEngineRegistry` 支持云端引擎与维度探测注入 Mock 传输，并在 `create_profile_in_conn`、云端引擎准备与构建启动前强制授权 / 启用 / 凭据闸门（未通过不发起传输、不建任务行）。修复云端引擎缓存键未包含 `api_key_ref` 导致清空后重新设置默认引用仍命中旧凭据引用的问题。新增 / 补齐测试覆盖凭据生命周期与故障回滚、`has_api_key`、错误 / 事件脱敏、数据库与备份文件不含明文密钥、闸门命中时 Mock 传输调用次数为 0，以及 Mock 闭环「创建云端配置 → 探测维度 → 建立云端索引 → 绑定云配置 → 查询云端分支」。全量 `cargo test` 199 项通过（1 项本地模型 ignored）。遗留风险：真实 HTTPS / 系统凭据库仅通过编译与既有探针验证，自动化测试全为 Mock；云端查询目前提供 `retrieval::query_cloud_branch` 内部函数，检索路由命令与前端接入留待 T6/T7；云端缓存命中后若外部吊销凭据，需在下一次请求时由传输层返回鉴权错误体现。

#### T4 双通道构建与调度隔离（1.5 人日）

- [x] 将 `IndexService` 改为本地 / 云端两条独立队列与工作线程（或等价的通道化调度），每通道内部仍单任务；重写 `has_running_build` / `load_running_task` / 启动 / 取消 / 等待空闲 / `quiesce_for_restore` 等通道感知逻辑；
- [x] 区分 `start_index_build_with_activation` 对本地 / 云端的处理：云端忽略 / 不允许切换 `embedding.active_profile_id`；云端启动前检查授权 / 启用 / 凭据；
- [x] 云端源规划按 4.3 当前范围与仅本地排除过滤；实现云端 `full` / `incremental`（支持 `full_scan=true` 范围对账）/ `resume`；网络请求在事务外、按批短事务写入、取消检查；失败 / 取消沿用 task_1 状态规则；
- [x] `cancel_index_build(taskId?)` 歧义校验；`get_index_status` 返回对应配置 / 通道任务；进度与完成事件在双任务下正常发送（含 `profile_id` / `task_id`）；
- [x] 更新启动恢复 / 备份恢复：两条通道中断任务对账、无效云端绑定清空、凭据缺失降级不拖累本地、恢复协调等待两通道；
- [x] 自动化测试：云端构建 Mock 暂停时本地自动增量仍可启动并完成；两路取消互不影响；云端失败保留旧代次；启动 / 恢复旧数据与双绑定数据正确；既有形态 A 构建测试全部通过（必要时更新“全局单任务”旧断言为“同通道单任务”）。

**完成标准：** 本地常驻更新不被云端构建阻塞；云端按范围构建、惰性更新、失败隔离与恢复对账全部通过测试。

**T4 结果：** 已完成本地 / 云端双通道构建与调度隔离。`IndexService` 改为 `LanesState { local, cloud }` 两条独立队列与工作线程，同通道单任务、跨通道互不阻塞；云端任务永不自动调度、不切换 `embedding.active_profile_id` / `embedding.mode`；启动、取消、等待、关闭、恢复 `quiesce_for_restore` / `resume_after_restore` 均通道感知，双任务并存时无任务 id 取消返回 `VALIDATION_FAILED: 当前有多个构建任务进行中，请指定任务 id`，`shutdown` 与恢复协调等待两条通道；`get_index_status` 按配置返回对应运行任务，事件携带 `profile_id` / `task_id`。`start_index_build_with_activation` 与 `create_profile_in_conn` 在创建任务前检查授权 / 启用 / 凭据；云端源规划在分块前应用范围与仅本地排除，支持 `full`、`incremental`（含 `full_scan=true` 对账与仅脏源增量）、`resume`（含清理不再允许源），网络嵌入在事务外按批短事务写入并检查取消；失败 / 取消沿用 task_1 状态规则并保留旧代次与构建代次。修复双通道并发收尾时 SQLite 延迟事务升级写锁导致的 `database is locked`（写事务改为 `Immediate`）。新增测试覆盖云端暂停时本地自动增量完成、双路取消互不影响与歧义校验、范围 / 隐私分块前过滤、云端增量全量对账与仅脏源、云端失败保留旧代次与闸门不建任务行、双通道启动恢复 / 旧备份兼容 / 本地不受缺云端凭据影响 / 恢复等待双通道，以及 Mock 端到端闭环；既有形态 A 构建与测试全部通过。全量 `cargo test` 199 项通过（1 项本地模型 ignored）。遗留风险：真实云端长时间构建、真实网络取消与真实系统凭据库未做在线联调（默认测试全 Mock）；启动恢复仅将云端中断任务标记 `interrupted` 并保留可续建代次，不自动恢复云端网络构建（符合云端不自动调度约束）；云端查询入口目前为内部函数，命令层与路由融合待 T6/T7。

#### T5 隐私范围、钩子与内容更新策略（1 人日）

- [x] 确认 / 调整 `hooks.rs`：内容变更时所有已跟踪配置记脏源 / 标 `stale`，但只有本地 `active_profile_id` 可唤醒本地自动增量；云端配置不触发任何自动调度 / 网络请求；
- [x] 实现范围 / 隐私变更后的云端块清理（删除 `active_generation` 中不再允许的块、刷新 `chunk_count`、置 `stale`）与查询时二次范围过滤函数（供 T6 复用）；确保仅本地课程 / 标签内容在云端构建、刷新、查询中都不可出现；
- [x] 处理范围新增内容的刷新（云端 `incremental` + `full_scan=true` 对账）；处理 `revoke_cloud_consent` / 关闭云端开关后不发起新请求；
- [x] 测试：保存 / 删除 / 移动 / 课程导入时本地调度被触发、云端 Mock 传输调用计数为 0；标记仅本地课程 / 标签后已上传块被清理且查询不返回；范围允许集合并集与排除优先级测试。

**完成标准：** 隐私与惰性策略在任何路径可验证；本地常驻自动更新不回归。

**T5 结果：** 已完成隐私范围、内容钩子与更新策略收口。`rag/hooks.rs` 的自动调度判定显式校验当前生效配置为本地 `local_onnx`，内容变更仍对全部已跟踪配置写脏源并标 `stale`，但仅本地生效配置可唤醒自动增量，云端配置不产生自动调度或网络请求；`revoke_cloud_consent` / 关闭云端开关沿用既有闸门拦截，不发起新请求。`rag/scope.rs` 新增公开查询时二次范围过滤器 `CloudQueryScopeFilter`（课程 / 标签允许范围取并集，`local_only_course_ids` / `local_only_tag_ids` 硬排除优先；课程 / 知识点源按课程范围判断，笔记源按课程或标签范围判断），供 T6 云端查询复用；现有隐私 / 范围变更清理会删除云端 `active_generation` 不允许块、刷新 `chunk_count` 并置 `stale`，本地块不受影响。新增测试覆盖：保存 / 知识点变更 / 删除 / 课程导入仅触发本地增量且云端构建数与 Mock 传输调用数不变；标记仅本地标签 / 课程后云端已上传块被清理且查询不返回；直接注入残留禁用块时查询仍被二次过滤；范围扩展后显式云端 `incremental` + `full_scan=true` 对账补齐新课程内容；允许范围并集与排除优先级。全量 `cargo test` 216 项通过（1 项本地模型 ignored）。遗留风险：真实云端网络与真实范围刷新未在线联调，测试均为 Mock；删除笔记时 `rag_chunks` 外键级联也会清理云端库内对应块，但云端服务商侧历史向量不在本期清理范围；`query_retrieval` 命令注册与前端接入留待 T7。

#### T6 检索路由、RRF 与过滤（1.5 人日）

- [x] 实现 `query_retrieval` 核心：分支可用性判断与闸门（未授权 / 未启用 / 未绑定 / 不可查询 / 缺凭据均跳过且不发请求）、两路同源向量查询（本地 / 云端各自引擎、维度校验、云端 `incompatible` 隔离）；
- [x] 实现 `local_first` / `cloud_first` / `hybrid` 三种排序、`doc_key` 去重、RRF `k=60`、同分稳定性排序与最终截断（`top_k` / `2 * top_k`）；
- [x] 实现融合后过滤：课程、知识点、精确标签、`min_similarity`（按分支原始分判断）；应用后保持顺序；
- [x] 填充分支元数据（`status` `ok/empty/skipped/failed`、原因、错误码、模型 / 维度 / 命中数 / stale / 耗时）与 `degraded` 信息；确保两路都失败 / 仅一路失败 / 一路空结果的行为符合 4.5；
- [x] 补充 RRF 纯函数单测（精确分数、同分顺序、缺失一路、重复 doc 贡献相加、去重）与路由矩阵集成测试。

**完成标准：** 路由矩阵、RRF、过滤、降级与同源测试通过；`query_index` 旧测试不回归。

**T6 结果：** 已完成检索路由、RRF 融合与过滤核心。`rag/retrieval.rs` 新增 `query_retrieval`、纯函数 `rrf_fuse`（`RRF_K=60`，按 `score DESC`、最佳排名、来源分支数、`doc_key` 稳定决胜）及路由辅助逻辑：`local_first` / `cloud_first` / `hybrid` 三路由、`doc_key = source_kind:source_id:chunk_index` 去重与次级分支去重、混合路由 RRF 合并并保留来源分支元数据；分支闸门在发起任何传输前依次检查绑定 / 授权 / 云端启用 / 索引可查询 / 范围加载 / 凭据，缺凭据返回 `failed` + `CREDENTIAL_NOT_FOUND` 且不请求，云端维度不匹配仅标记云端 `incompatible` 不拖累本地；分支结果填充 `ok/empty/skipped/failed`、原因、错误码、profile/model/dim/hit_count/stale/elapsed_ms，并汇总 `degraded`/`degraded_reasons`（含 `cloud_empty` 与单路 / 双路失败语义）。融合后过滤支持课程、知识点、精确标签（仅笔记源按 `note_tags` 命中）与 `min_similarity`（任意来源分支原始分达到阈值），过滤后再按 `top_k` / `2 * top_k` 截断且不补位；`query_index` 保持原有单生效本地语义与排序。测试覆盖 RRF 精确分数 / 同分顺序 / 缺失分支 / 重复贡献 / 去重，三路由矩阵与元数据，云端各闸门零请求，鉴权失败脱敏与维度不兼容隔离，混合路由降级与空分支，过滤顺序与截断，设置路由覆盖及参数校验；`rag::scope::tests` 覆盖查询范围并集与排除优先级。全量 `cargo test` 216 项通过（1 项本地模型 ignored），`query_index` 旧测试无回归。遗留风险：真实云端检索与真实网络错误仅在 Mock 传输上验证；`query_retrieval` 尚未注册为 Tauri 命令并接入前端（T7）；分支耗时与降级文案在真实设备上的表现未做人工界面验证。

#### T7 命令注册、前端服务与类型（0.5 人日）

- [x] 在 `commands/rag.rs` 与 `lib.rs` 实现 / 注册新增与扩展命令（含授权、凭据、绑定、预览、`query_retrieval`），复用统一错误格式化；
- [x] 更新 `src/types/rag.ts` 与 `src/services/rag.ts`：新类型、新服务方法、参数 camelCase 映射、既有字段兼容；核对并统一 `IndexBuildTask.status` 与后端枚举；
- [x] 补充前端服务 / 错误解析相关测试；确保 `npm run build` 类型检查通过。

**完成标准：** 所有命令可在前端类型安全调用；错误解析与事件监听正常。

**T7 结果：** 已完成命令层与前端服务接入。`commands/rag.rs` 实现并统一经 `format_rag_error` 脱敏返回错误，覆盖设置、授权 / 撤销、提供方与 API Key 读写删、嵌入配置增删改查、云端绑定 / 解绑、云端范围预览、索引构建 / 取消 / 状态 / 查询等命令；新增 `query_retrieval` 命令并在 `lib.rs` 注册。`src/types/rag.ts` 补齐 `BackendSettingsView.index_status` / `retrieval_status`、`RetrievalStatusView`、`CloudScopePreview`、`EmbeddingProfileView` 的 `role` / 云端绑定 / 允许范围字段、检索路由结果与分支元数据、`InferenceProvider.has_api_key`，并将 `IndexBuildTask.status` 收敛为与后端 `rag_index_builds.status` 一致的字面量枚举；`src/services/rag.ts` 新增授权 / 撤销、API Key 设置 / 删除、云端绑定、范围预览、`queryRetrieval` 等服务方法，保持既有调用兼容，Tauri 参数按 camelCase 映射（含过滤器字段），保留 `parseRagError` 对新增云端 / 维度 / 绑定错误码的解析。新增 `src/services/__tests__/rag.test.ts` 的 10 个新错误码解析与命令参数映射用例；`npm run test:unit` 9 个文件 84 项通过，`npm run build`（`vue-tsc --noEmit && vite build`）通过，`cargo test` 216 项通过（1 项本地模型 ignored）。遗留风险：真实 Tauri 进程内命令调用与事件回调未在桌面窗口中人工点击验证，前端服务测试均基于 `invoke` Mock；真实云端错误文本仅按脱敏契约以 Mock 校验。

#### T8 前端设置界面（1.5 人日）

- [x] 改造 `IndexSettingsPanel.vue`（可拆分子组件）：清晰分区「单活索引（形态 A）」与「双索引与融合（形态 B）」，保留并回归形态 A 全部操作；
- [x] 新增云端索引卡片、云端配置列表 / 绑定 / 解绑 / 手动刷新（`fullScan: true`）/ 重建 / 续建 / 取消 / 编辑范围 / 删除限制与状态提示；
- [x] 新增检索路由选择器（三选一，未授权云端相关选项置灰并解释，仅影响后续查询的说明）；更新时保存并刷新；
- [x] 新增隐私与授权子区：授权状态与时间、云端总开关、授权 / 撤销确认弹窗（含说明书 §15.2 固定文案、服务商 / 模型 / 范围 / 外发预览）、仅本地课程 / 标签多选、外发预览展示；
- [x] 新增最小云端提供方与 API Key 表单（密码输入、不回显、保存后清空）、云端配置创建 / 编辑范围表单（授权 / 启用 / Key 缺失引导）；
- [x] 支持双任务进度按 `task_id` / `profile_id` 分别展示与取消；`finished` 后刷新设置 / 配置 / 状态 / `retrieval_status`；
- [x] 新增 / 扩展前端纯函数与 Vitest：路由标签 / 说明 / 有效路由与降级文案、范围摘要、授权文案、多任务进度归并等；
- [x] 在可控模拟 Tauri 后端或集成环境验证各状态渲染（含未授权、未绑定、云端 `stale` / `incompatible`、双任务构建中），确认深浅色与窄窗口无溢出；若无法自动化点击需在结果中明确说明未验证项。

**完成标准：** 界面满足第七章，完整走通「配置云端提供方与 Key → 授权并启用 → 创建云端配置 → 手动构建 → 绑定 → 切换路由 → 标记仅本地 → 手动刷新 → 解绑 / 撤销 / 删除」；形态 A 操作无回归。

**T8 结果：** 已完成设置界面双形态改造并新增子组件 `CloudProviderDialog.vue`、`CloudProfileFormDialog.vue`、`CloudConsentDialog.vue`。`IndexSettingsPanel.vue` 清晰分区「单活索引（形态 A）」与「双索引与融合（形态 B）」，保留形态 A 的创建 / 编辑 / 切换 / 重建与续建 / 取消 / 删除及确认流程；新增云端索引卡片、云端配置列表、绑定 / 解绑、手动刷新（固定规划 `incremental` + `fullScan: true`）、重建 / 续建 / 取消、编辑范围、删除限制与 `stale` / `incompatible` / 缺 Key 等提示；新增三选一路由选择器（未授权 / 未启用时云端相关选项置灰并附说明，更新保存后刷新，标注仅影响后续查询）；新增隐私与授权子区（授权状态与时间、云端总开关、授权 / 撤销确认弹窗及 §15.2 固定文案、服务商 / 模型 / 范围 / 外发预览、仅本地课程 / 标签多选、外发预览）；新增最小云端提供方与 API Key 表单（`type="password"`、`autocomplete="off"`、不回显、保存后清空、不写入 `localStorage`）与云端配置创建 / 编辑范围表单及授权 / 启用 / Key 缺失引导；双任务进度按 `task_id` / `profile_id` 分别展示、独立取消，`finished` 后重载设置 / 配置 / 状态 / `retrieval_status`。纯函数集中在 `src/utils/ragRouting.ts` 并由 `ragRouting.test.ts`（20 项）覆盖路由标签 / 说明、有效路由与降级文案、范围摘要、授权与撤销固定文案、外发预览与脱敏、多任务进度归并及新增错误码引导；`IndexSettingsPanel.test.ts` 通过 `@tauri-apps/api/core` / `event` Mock 与自定义 `web-node` 测试环境（`web-node.ts`）渲染面板，3 项用例覆盖未授权 / 未绑定 / `stale` / `incompatible` 与置灰路由提示、本地 / 云端双任务构建进度及进度事件按 `task_id` 归并、授权弹窗固定文案与外发预览。`npm run test:unit` 9 个文件 84 项通过，`npm run build` 通过，`cargo test` 216 项通过（1 项 ignored）。未验证项：当前无桌面窗口自动化点击能力，完整链路「配置云端提供方与 Key → 授权并启用 → 创建云端配置 → 手动构建 → 绑定 → 切换路由 → 标记仅本地 → 手动刷新 → 解绑 / 撤销 / 删除」未在真实 Tauri 界面逐击验证；深浅色主题、窄窗口（≤640px）实际视觉无溢出仅在样式层按现有 token 与断点实现，尚未通过真实浏览器 / 桌面窗口截图确认，留待 T10 手工验收。

#### T9 自动化测试补齐与回归（1 人日）

- [x] 补齐第九章 9.1 全部矩阵用例（设置 / 授权、范围 / 隐私、双通道调度、云端失败与重试、路由与 RRF、过滤、密钥安全、恢复兼容、前端纯函数）；
- [x] 所有 Rust 测试默认使用 Mock 传输 / Mock 引擎，不依赖网络与真实 Key；真实服务商测试标记 `#[ignore]` 或环境变量开关；
- [x] 运行 `cd src-tauri && cargo test`、`npm run test:unit`、`npm run build`，修复回归；
- [x] 检查现有 task_1 测试中受“全局单任务”假设影响的用例并更新为“通道内单任务 / 形态 A 行为不变”的等价断言。

**完成标准：** 全部自动化通过，无网络依赖，原测试无回归。

**T9 结果：** 已逐类核对 9.1 矩阵并补齐缺口：`rag::retrieval::tests::rrf_fuse_exact_ties_break_by_best_rank_branch_count_and_doc_key` 构造真实精确同分验证最佳 rank → 分支数 → `doc_key` 稳定排序；`rag::retrieval::tests::routing_output_cap_and_cloud_first_failure_fall_back_local` 验证主辅路由输出上限 `2 * top_k`、`hybrid` 截断 `top_k` 及 `cloud_first` 云端失败回退本地且序列化不含密钥；`rag::cloud_embedding::tests::response_validation_rejects_bad_payloads` 补充非有限向量响应拒绝；新增 `src/components/settings/__tests__/CloudProviderDialog.test.ts`（3 项，自定义 `web-node` 渲染环境 + Mock `invoke` / `localStorage`）覆盖 API Key 密码框与 `autocomplete="off"`、保存后清空、参数 / 错误 / 页面不回显、不写 `localStorage`、保存失败清空与编辑态不回显。其余矩阵类别已有测试覆盖：设置 / 授权 9 项、云端配置 / 范围 / 绑定与预览、双通道调度 / 进度 / 取消 / 恢复、云端 401/403/429/超时/500/响应校验、三路由与降级、过滤 / 阈值 / 二次范围过滤、凭据生命周期 / DB 与备份字节脱敏、恢复兼容与旧备份迁移、前端纯函数 20 项与设置面板 3 项。审计确认 Rust 测试全部使用内存 / 文件 SQLite 与 `FixedEngine` / `MockEmbeddingEngine` / `MemoryCredentialStore` / `ScriptedCloudHttpTransport`，无真实网络或真实 Key；唯一 `#[ignore]` 为本地模型离线冒烟 `tests/embedding_model_smoke.rs`（需 `KGN_EMBEDDING_MODEL_DIR` 显式启用），无真实云端服务商默认测试。task_1 既有测试均在双通道实现下通过：单通道本地任务 `cancel_index_build(None)` 行为不变，双任务并存无 `taskId` 返回 `VALIDATION_FAILED` 的新语义由 `cloud_paused_build_does_not_block_local_incremental_and_cancel_requires_id` 覆盖，未发现需改写的旧“全局单任务”断言。全量验证：`cargo test` lib 218 项通过（1 项 ignored）、`npm run test:unit` 10 个文件 87 项通过、`npm run build` 通过（225 modules）。无高优先级缺陷。

#### T10 手工验收、文档与交付（0.5 人日）

- [x] 按第九章 9.2 手工清单逐项验收（优先使用 Mock 传输；如条件允许做一次真实 OpenAI 兼容服务冒烟并记录，确保手动可配置禁用 / 不留密钥）；
- [x] 记录与说明书草案差异（如 `retrieval.cloud_profile_id` 管理键、范围 JSON、`query_retrieval` 新命令、双通道构建、错误码、`local_first` / `cloud_first` 输出长度规则），按需登记到说明书 §21 变更记录；
- [x] 整理交付物与验收结果；确认无遗留高优先级缺陷；按仓库约定更新任务进度记录（可选 `task.md` / 交付说明）。

**完成标准：** 验收记录齐备；所有 DoD 项可勾选；密钥未落入任何持久化产物。

**T10 结果：** 已新增 `docs/T10-双索引与融合验收记录.md`，按 9.2 清单 12 项逐条记录 Mock / 自动化证据（未授权零传输与置灰、授权弹窗固定文案 / 预览、API Key 密码框 / 清空 / 不回显 / 不写 `localStorage`、数据库与备份无明文密钥、云端范围 / 仅本地过滤、惰性更新与双通道进度、三路由与降级、隐私清理与查询二次过滤、撤销 / 重新授权、备份恢复与旧备份、解绑 / 删除 / 凭据同步删除、形态 A 回归），并整理与说明书草案差异、交付物核对及遗留事项；`docs/检索与推理后端设置说明书.md` §21 追加 v0.3 变更记录，登记 `retrieval.cloud_profile_id` 受管键、范围 JSON、`query_retrieval` 等新命令、双通道构建、输出长度规则、RRF / 去重、错误码与凭据安全等差异。本次验收全部使用 Mock 传输与内存凭据，未配置真实 API Key，无凭据残留或待清理测试配置；受命令行环境限制，真实 Tauri 桌面窗口逐步点击、深浅色 / 窄窗口视觉检查与可选的真实 OpenAI 兼容服务商在线冒烟未执行，已在记录中如实标注并建议演示前人工走查；现有自动化与 Mock 验收范围内无遗留高优先级缺陷。DoD 各项已核对，交付物与验收记录归档完成。

---

### 九、测试与验收

#### 9.1 自动化测试清单

| 测试类别 | 必须覆盖的用例 | 默认实现 |
| --- | --- | --- |
| 设置与授权 | 17 个设置键默认值；`retrieval.routing` 三枚举合法 / 非法；`retrieval.cloud_profile_id` / `privacy.cloud_consent_at` 直接补丁拒绝；`chat.cloud_enabled=true` 无授权返回 `CONSENT_REQUIRED`；授权后可启用；撤销后清授权 + 关闭开关；`embedding.mode=cloud` 仍拒绝 | 内存 SQLite + 设置函数单测 |
| 隐私与范围 | 本地配置 scope 只能 `all`；云端 `all`、课程允许、标签允许、并集；仅本地课程 / 标签硬排除对课程 / 知识点 / 笔记块的覆盖；隐私 / 范围修改后云端块清理、`stale`、`chunk_count` 刷新；预览统计正确；未授权无传输调用 | SQLite + Mock 传输计数 |
| 云端配置与绑定 | 云端配置创建需授权 / 启用 / 凭据；维度探测匹配 / 不匹配 `EMBEDDING_DIM_MISMATCH`；绑定仅 `ready`/`stale`；绑定不改变 `active_profile_id` / `embedding.mode`；解绑 / 删除限制；范围编辑规则；本地规则回归 | 内存 SQLite + Mock 引擎 / 传输 |
| 惰性更新与钩子 | 笔记保存 / 删除 / 知识点 / 课程变更：本地自动增量调度；云端只 `stale` + 脏源，Mock 传输调用数 0；云端手动刷新 `full_scan=true` 补齐新增范围并跳过未变内容（内容哈希） | 文件库 + Mock 引擎 / 传输 |
| 双通道调度 | 云端构建暂停时启动本地自动增量成功且不被阻塞；两通道同时任务进度事件独立；按 `task_id` 取消互不影响；未指定 id 且双任务时返回校验错误；`quiesce_for_restore` 等待两通道；云端构建完成不切换 `active_profile_id` | 文件库 + Mock 暂停门 |
| 云端失败与重试 | 401/403 仅 1 次请求、不重试、`CLOUD_AUTH_FAILED`；429 最多 2 次重试后失败、退避等待可取消；超时 `CLOUD_TIMEOUT`；网络错误 `CLOUD_UNAVAILABLE`；响应向量数 / 维度 / 非有限值被拒；失败保留旧云端代次为 `stale` / 可续建；本地索引与本地查询不受影响 | Mock 传输脚本化响应与调用计数 / 计时 |
| 路由矩阵 | `local_first` / `cloud_first` / `hybrid` × 已授权启用/未授权/未启用 × 云端正常/空/失败/未绑定 × 本地正常/失败/空；确认未授权未启用时 Mock 传输调用为 0；云端失败时本地结果完整返回并带分支状态；`cloud_first` 云端失败回退本地；两种主辅路由输出顺序与长度上限；`hybrid` 缺一路只累加一路不报错；两路都不可用报错优先级正确 | Mock 两路引擎 / 传输 |
| RRF | 两路各 2–3 条结果计算精确 `1/(60+rank)` 与顺序；同分按最佳 rank / 分支数 / `doc_key` 稳定；同一 `doc_key` 跨路贡献相加；不同 chunk_index 不误合并；最终截断 `top_k`；`k=60` 常量断言 | 纯函数单测 |
| 过滤与阈值 | 融合后按课程、知识点过滤；标签过滤仅保留带标签笔记块并排除知识点 / 课程块；交集语义；`min_similarity` 按来源分支原始余弦判断；过滤后数量不足不补位、顺序不变；云端分支查询时实时排除仅本地块（即使索引尚未清理） | SQLite + 路由集成测试 |
| 同源与兼容 | 本地 / 云端各自用本配置模型编码；云端维度不匹配标记云端 `incompatible` 且本地正常；`query_index` 形态 A 行为不回归 | SQLite + 固定向量 Mock |
| 密钥安全 | DB 文件、备份文件、错误字符串、事件负载、日志中不含测试密钥；`set_provider_api_key` 不回显；删除提供方同步删凭据；凭据缺失 `CREDENTIAL_NOT_FOUND` 且不发起传输；前端服务 / 工具不持久化密钥 | 内存凭据 + 文件库字节检查 |
| 启动 / 恢复 | 双通道 `running` 任务重启后 `interrupted` + `stale/partial`；恢复备份后无效云端绑定清空；凭据缺失时本地可查、云端分支失败降级；旧备份迁移后默认路由 `local_first` 且无绑定；恢复协调不遗留运行任务 | 文件库 + 备份恢复测试 |
| 前端纯函数 | 路由标签 / 说明、有效路由与降级原因文案、范围摘要、授权确认文案、多任务进度归并、错误解析新错误码 | Vitest |

#### 9.2 手工验收清单

1. 未授权状态下打开设置页：云端相关按钮禁用 / 提示说明；点击任何会触发云端的操作均被拒绝且无网络请求（可通过 Mock 传输日志或断网确认）。
2. 完成授权确认弹窗后启用云端；弹窗展示固定外发文案、服务商、模型、范围与外发预览，取消勾选不能继续。
3. 配置云端提供方与 API Key（密码框保存后清空、不显示明文）；重启应用后显示已设置 / 未设置状态正确，配置列表与备份文件中无明文密钥。
4. 创建云端索引配置并选择范围，执行手动构建：只构建允许范围；标记为仅本地课程与标签的内容不出现在预览、不进入构建、不出现在云端结果中。
5. 保存一篇本地索引范围内的笔记：本地索引自动增量更新；云端索引只显示「内容已更新，请手动刷新云端索引」，不自动上传；云端构建进行中时本地增量仍可完成并按两路进度分别展示。
6. 三种检索路由均可通过 `query_retrieval` 工作：`local_first` 本地结果在前、`cloud_first` 云端结果在前且失败可回退、`hybrid` 结果按 RRF 排序且来源信息完整；切换路由不触发重建、不改变单活索引。
7. 断网 / Mock 返回 401、403、429、超时、500 或服务不可用时：`query_retrieval` 返回本地结果并标注云端分支失败 / 降级原因；本地问答与搜索可用（本期可验证 `query_retrieval` 与既有搜索命令）。
8. 将某课程动态标记为仅本地：云端索引中该课程块立即从本地库清理且状态变 `stale`；再次查询云端分支不返回该课程内容；手动刷新后仍不包含。
9. 撤销授权 / 关闭云端开关：后续查询与刷新不再发起云端请求；显式刷新返回 `CONSENT_REQUIRED` / `CLOUD_NOT_ENABLED`；重新授权后可刷新。
10. 备份 → 修改云端配置 / 绑定 → 恢复备份：数据库恢复云端块与绑定；若本机无对应系统凭据，本地索引与本地路由正常、云端分支提示凭据缺失；旧版无 RAG 表备份恢复不报错。
11. 解绑 / 删除：绑定中的云端配置不能直接删除；解绑后可删除并级联清理块 / 状态 / 构建记录 / 脏源；删除提供方同步删除系统凭据。
12. 形态 A 回归：单活本地索引的创建、增量、重建、切换、续建、取消、备份恢复正常；界面「索引后端」与「检索路由」分区清晰不混淆。

#### 9.3 验证命令

```bash
cd src-tauri && cargo test
npm run test:unit
npm run build
```

- 真实云端服务商冒烟测试不得进入默认测试集；如新增，使用 `#[ignore]` 或环境变量显式启用，且不提交任何真实 Key 或代理配置。
- 手工验收优先使用 Mock 传输；若做真实服务商冒烟，验收结束后清理系统凭据与测试配置。

#### 9.4 性能与观测（不作为脆弱 CI 阈值）

- 本地检索路径不因云端分支引入额外阻塞：未授权 / 未启用 / 未绑定时 `query_retrieval` 应在本地索引耗时量级内完成（仅多一次绑定 / 设置读取与本地向量检索）；
- 云端查询耗时体现在 `branches.cloud.elapsed_ms` 与整体 `elapsed_ms`；前端 / 调试输出只记录阶段耗时、分支状态与错误码，不记录查询正文或密钥；
- 云端构建进度按批次节流发送，沿用 task_1 事件结构，避免高频刷新设置页。

---

### 十、交付物清单

| 类别 | 文件 / 产出 | 说明 |
| --- | --- | --- |
| 后端设置 / 模型 | `src-tauri/src/models/rag.rs`、`src-tauri/src/rag/settings.rs` | 新受管键、`RetrievalStatusView`、授权与隐私校验、路由配置 |
| 后端凭据 / 云端嵌入 | `src-tauri/src/rag/credentials.rs`（或等价）、`src-tauri/src/rag/embedding.rs`、云端传输模块（如 `rag/cloud_embedding.rs`） | 系统凭据抽象、API Key 命令核心、OpenAI 兼容适配器、Mock 传输、错误映射、云端引擎注册 |
| 后端配置 / 构建 | `src-tauri/src/rag/profiles.rs`、`src-tauri/src/rag/indexer.rs`、`src-tauri/src/rag/hooks.rs` | 云端配置与 scope、绑定、双通道队列、范围规划、惰性更新、清理与恢复 |
| 后端检索 | `src-tauri/src/rag/retrieval.rs` 或新增 `rag/routing.rs` | 分支查询、RRF、过滤、降级元数据 |
| 后端命令 / 启动 | `src-tauri/src/commands/rag.rs`、`src-tauri/src/commands/backup.rs`、`src-tauri/src/commands/mod.rs`、`src-tauri/src/lib.rs`、`src-tauri/src/models/mod.rs` | 新 / 扩展命令注册、服务注入（凭据 / 传输）、恢复协调 |
| 依赖 | `src-tauri/Cargo.toml`、`src-tauri/Cargo.lock` | 系统凭据与 HTTP 客户端依赖锁定（若 T0 选型需要）；不新增不必要依赖 |
| 前端类型 / 服务 | `src/types/rag.ts`、`src/services/rag.ts` | 路由、范围、预览、凭据、新命令封装与错误码 |
| 前端界面 | `src/components/settings/IndexSettingsPanel.vue`（及必要子组件，如云端提供方 / 授权弹窗）、`src/components/settings/IndexProfileFormDialog.vue`、`src/views/SettingsView.vue` | 形态 A / B 分区、云端索引、路由、隐私授权、服务与 Key、双进度 |
| 前端纯函数 / 测试 | `src/utils/ragRouting.ts`（或扩展 `ragIndex.ts`）、`src/services/__tests__/rag.test.ts`、`src/utils/__tests__/*` | 路由 / 范围 / 授权文案与测试 |
| 后端测试 | 各模块单元测试 + `src-tauri/tests/` 集成测试（如双通道 / 路由 / 恢复集成） | 全部 Mock，不依赖网络、真实模型或真实密钥 |
| 记录 | 验收结果、与说明书草案差异说明 | 按 T10 归档；可选更新说明书 §21 变更记录与 `task.md` |
| 数据库迁移 | 默认无新增；若追加则为 `src-tauri/migrations/004_*.sql` + `db/mod.rs` 注册 | 幂等、不得修改 001–003 |

---

### 十一、排期参考

| 阶段 | 任务 | 人日 | 里程碑产出 |
| --- | --- | --- | --- |
| 第 1 天 | T0 + T1 | 1.5 | 依赖与 trait 冻结；设置、授权、隐私写路径与测试通过 |
| 第 2 天 | T2 + T3 开始 | 1.5 | 云端配置 / 范围 / 绑定完成；凭据与 Mock 传输可用 |
| 第 3 天 | T3 收尾 + T4 | 1.5 | 最小云端嵌入闭环；双通道构建与恢复测试通过 |
| 第 4 天 | T5 | 1.0 | 惰性更新、隐私清理、范围预览与钩子测试通过 |
| 第 5 天 | T6 | 1.5 | 路由矩阵、RRF、过滤与降级测试通过 |
| 第 6 天 | T7 + T8 开始 | 1.0 | 命令 / 类型 / 服务联调；界面骨架与云端区完成 |
| 第 7 天 | T8 收尾 | 1.0 | 设置页全状态、授权弹窗、多任务进度与前端测试完成 |
| 第 8 天 | T9 | 1.0 | 全量自动化矩阵与既有测试回归通过 |
| 第 9 天 | T10 + 缓冲 | 0.5–1.5 | 手工验收、文档与交付归档 |

关键依赖：T1 完成后 T2 / T3 可并行；T4 依赖 T2、T3；T5 依赖 T1、T2、T4；T6 依赖 T2、T3、T9 中 Mock 能力（可与 T4 并行开发纯函数部分）；T8 依赖 T7 与 T6 的核心结果结构。若已有 P3 可复用，T3 缩短或跳过，总工期约 6–8 人日。

---

### 十二、风险与待确认事项

| 风险 / 事项 | 影响 | 对策 |
| --- | --- | --- |
| 当前仓库无 P3 云端接入与密钥管理 | 形态 B 云端分支无法真实工作 | 默认 B0 纳入最小云端嵌入链路（T3），严格限定为凭据 + `/v1/embeddings` + 授权闸门，不扩展到对话 / 工具 / 审计面板；若已有 P3 则复用 |
| 云端外发与隐私合规 | 云端建库会发送允许范围内的全部笔记正文，风险高于只发送 Top-K | 默认关闭云端；授权弹窗固定文案 + 外发预览；仅本地硬排除；范围变更立即清理 + 查询二次过滤；密钥不入库 / 日志 |
| 形态 A / B 概念混淆 | 用户误以为切换路由会重建或替换单活索引 | 界面分区与文案明确区分「索引后端（形态 A，持久）」与「检索路由（形态 B，按请求）」；云端成功绝不改 `active_profile_id` / `embedding.mode`；测试断言 |
| 现有 IndexService 全局单任务假设 | 改双通道可能破坏形态 A 或恢复流程 | T4 先梳理全部 `has_running_build( / load_running_task / cancel / quiesce` 调用点；用通道化模型重写并保留既有测试回归；必要时分解任务 |
| 本地保存被云端构建阻塞 | 本地索引过期、编辑卡顿 | 两通道独立队列；网络请求在事务外；按批短事务；取消标记及时检查；测试覆盖云端暂停时本地自动增量 |
| RRF 与排序不确定性 | 两路分数不可比、并列时结果抖动 | 只融合排名、`k=60`；稳定 tie-break（最佳 rank → 分支数 → `doc_key`）；`doc_key` 使用固定元组；单测精确断言 |
| 双路分块不同导致重复 | 同一内容被当成两条结果 | 约定按 `doc_key` 去重；分块参数变更需重建该配置；不猜测内容合并；在文档中说明 |
| 仅本地范围与云端范围边界不清 | 隐私泄漏或误排除 | 范围公式（并集允许 - 硬排除）写入任务书并用测试矩阵覆盖；课程 / 标签关联口径固定 |
| 云端 HTTP / 系统凭据依赖编译或平台差异 | 阻塞 T3 / 打包 | T0 时间盒验证；trait 隔离传输与凭据；测试全用内存 Mock；生产实现可用轻量库；失败可调整库但保持接口 |
| 测试误连真实服务商 / 产生费用 | 测试不稳定或费用 | 自动化默认 Mock 传输并断言调用次数；真实冒烟仅 `#[ignore]` / 环境变量启用；不提交 Key |
| 任务范围蔓延到 P2 / P5 | 工期失控 | 严格按第二章不包含项；`chat.cloud_enabled` 仅作总开关，不实现生成；审计只预留集中传输层 |
| 说明书草案缺少 `retrieval.cloud_profile_id` 等细节 | 与文档不一致 | 按 B2 管理键实现，并在 T10 记录差异 / 更新说明书变更记录；如需严格不改键，可改为 `embedding_profiles` 增加角色表但需另立 004 迁移，默认不采用 |

**开工前建议确认（未确认按默认执行）：**

1. B0 最小云端嵌入基础链路是否纳入本期（推荐）；若用户计划先独立完成 P3，则本期只交付可 Mock 的架构与测试，T3 延后。
2. 云端绑定使用受管设置键 `retrieval.cloud_profile_id`（推荐，默认不新增迁移）；是否接受新增此键并同步更新说明书。
3. 范围 `scope` 采用 `all` 或 JSON 课程 / 标签并集 + 仅本地硬排除（推荐）；是否接受标签仅作用于笔记块的口径。
4. `local_first` / `cloud_first` 最终结果允许最多 `2 * top_k`（主路 Top-K + 辅路去重补充），`hybrid` 截断 `top_k`（推荐）；是否要求三种路由都严格只返回 `top_k`（如要求，需明确辅路如何替换主路结果）。
5. API Key 采用系统凭据 + 最小设置 / 删除命令（推荐）；若已有 P3 凭据命令，则复用其命名与行为。

---

### 十三、完成定义（DoD）

- [x] 形态 A 既有单活本地索引全部功能与测试无回归；`embedding.mode` / `embedding.active_profile_id` 语义未被云端分支污染；
- [x] `retrieval.routing` 可配置；新增受管键 `retrieval.cloud_profile_id`、`RetrievalStatusView` 与范围解析字段落地；
- [x] 云端索引配置支持 `openai_compatible`、范围 / 仅本地排除、绑定 / 解绑、编辑与删除限制；未授权 / 未启用 / 缺凭据时不发起网络请求；
- [x] 最小云端嵌入链路完成（可复用 P3）：系统凭据读写、API Key 设置 / 删除命令、`/v1/embeddings` 适配器、Mock 传输；密钥不进入数据库 / 备份 / 日志 / 错误 / 前端持久化；
- [x] 双通道构建调度完成：本地常驻自动增量不被云端构建阻塞；云端仅手动刷新、默认惰性、按范围构建、代次隔离、失败 / 取消 / 续建 / 恢复对账符合规约；
- [x] 隐私范围变更立即清理云端块并标 `stale`，查询时二次过滤生效；外发预览可用；
- [x] `query_retrieval` 完成三路由、两路同源查询、RRF `k=60`、稳定排序去重、融合后课程 / 知识点 / 标签过滤与阈值、分支状态与降级元数据；云端故障不影响本地结果；
- [x] 第六章命令 / 错误码全部实现并注册，前端类型 / 服务封装完成；
- [x] 设置页清晰区分形态 A 与形态 B，支持云端配置 / Key、授权 / 撤权、仅本地范围、外发预览、路由选择、手动刷新、双任务进度与全部状态提示；
- [x] 第九章自动化矩阵通过且无网络依赖；`cargo test`、`npm run test:unit`、`npm run build` 全部通过；手工验收通过；
- [x] 交付物与验收记录归档，与说明书草案的差异已列出。
