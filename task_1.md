# 云端备份任务书（第一期 · 单设备快照备份）

> 依据文档：`docs/云端备份说明书.md` v0.1（重点 §5、§6.1、§7–§18、§19、§21）  
> 对应阶段：说明书 §19 的 P0–P5；实施任务 T0–T12  
> 版本：v1.0（2026-12-17）  
> 预计工期：9–10 人日（说明书 P0–P5 估算 9 天；增量用于公共恢复管线抽取与 Folder / WebDAV 双适配器测试）  
> 状态：已完成并验收（T0～T12 全部勾选；验收记录见 `docs/T12-云端备份验收记录.md`）  
> 说明：原 `task_1.md`（RAG 形态 A）已并入 `task.md`；本文档是云端备份功能的新任务书，不修改 `task.md` 中已完成的历史任务。

---

## 阶段总览

| 阶段 | 实施任务 | 主要内容 | 人日 |
| --- | --- | --- | --- |
| P0 方案确认与依赖验证 | T0 | 确认提供方 / 口令 / 保留 / 数据范围 / 文案与 A1–A9；验证 age、gzip、ureq WebDAV、keyring | 0.5 |
| P1 数据模型、公共管线与配置凭据 | T1–T3 | 迁移 `004`、公共快照 / 恢复管线抽取、配置 CRUD、凭据与设备身份 | 2.0 |
| P2 快照、加密与远端存储 | T4–T7 | 快照与数据裁剪、内容指纹、gzip + age、manifest / 保留策略、Folder 与 WebDAV 适配器 | 2.75 |
| P3 编排、调度与恢复 | T8–T10 | 备份编排与单飞、事件与历史、调度 / 重试 / 启动恢复、云端恢复与回滚 | 2.0 |
| P4 前端设置与交互 | T11 | 设置页云端备份面板、配置弹窗、快照列表、恢复流程与状态提示 | 1.75 |
| P5 测试、文档与交付 | T12 | 全量测试、手工验收、文档、打包冒烟与差异记录 | 0.75 |
| **合计** | **T0–T12** | 完整第一期 | **约 9.75** |

建议交付顺序与说明书一致：先打通 **P1 + P2** 的「手动备份 → 列表 → 恢复」闭环，再补 **P3 + P4** 的自动备份与完整界面，最后完成 **P5**。

---

## 一、任务目标

在现有 Tauri 2 + Vue 3 + Rust + SQLite 桌面应用中落地**云端备份说明书 · 形态 A：单设备快照备份**。完成后，应用应能：

1. 通过 SQLite `VACUUM INTO` 生成一致快照，默认排除 RAG 派生索引、云端备份运行历史与设备本地状态，计算业务内容指纹；
2. 在数据离开本机前完成 gzip 压缩与 `age` 口令加密，计算密文 SHA-256；云端只接触 `.db.age` 密文；
3. 通过 WebDAV 与本地同步文件夹（Folder）两种远端存储上传 / 下载快照，维护 `manifest.json`、`.meta.json` 与按设备隔离的命名空间；
4. 支持手动、启动检查与定时自动备份；未变化内容跳过上传；单飞互斥；失败按策略退避重试；提供进度事件与脱敏运行历史；
5. 按份数与保护天数清理旧快照，最新一份永不自动删除；远端 manifest 缺失或损坏时可从 `.meta.json` 重建；
6. 从云端快照恢复：下载 → 校验 SHA-256 → 解密 → SQLite 校验 → 安全副本 → 暂停索引 → 替换数据库 → 重放迁移 → 索引对账 → 失败回滚；恢复后云端备份保持暂停并重新生成设备 ID；
7. 在「设置 → 数据与备份」中提供完整的云端备份面板：配置、连接测试、口令与凭据状态、立即备份 / 取消、进度与错误、快照列表、恢复与删除，覆盖说明书 §16 的全部状态与文案；
8. 默认关闭、显式启用；未配置云端时不存在任何云端请求，本地编辑、检索、图谱与本地备份恢复完全不受影响；WebDAV 密码、加密口令与 API Key 不进入数据库、备份、日志或前端持久化存储。

### 本期完成定义

后端命令、迁移 `004`、共享恢复管线、快照 / 加密 / 远端适配器、编排与调度、最小完整设置界面与自动化测试均完成；`cd src-tauri && cargo test`、`npm run test:unit`、`npm run build` 通过；按第九章手工验收通过；Folder 适配器完成真实文件系统闭环；WebDAV 完成 Mock 自动化与可选的在线冒烟；全流程无明文密钥泄露。

---

## 二、范围与默认约定

### 2.1 本期包含

| 模块 | 内容 |
| --- | --- |
| 数据模型 | 追加迁移 `004_cloud_backup.sql`：云端备份配置、状态、运行历史、快照缓存；设备身份写入 `app_settings` |
| 公共基础 | 从现有本地备份 / 恢复代码抽取可复用的校验、安全副本、替换数据库、失败回滚与索引协调管线 |
| 配置与凭据 | 单配置 CRUD、字段与路径校验、WebDAV 密码 / 加密口令的 keyring 存储与清除、设备身份、启用 / 暂停规则 |
| 快照服务 | `VACUUM INTO`、数据范围裁剪、`quick_check` / 必要表校验、`VACUUM` 回收、内容指纹、元数据与计数、临时文件清理 |
| 加密服务 | gzip 流式压缩、`age` 口令加密、密文 SHA-256、流式解密与错误口令 / 篡改识别 |
| 远端存储 | `RemoteStorage` 抽象；Folder 适配器；WebDAV 适配器（MKCOL / PUT / GET / PROPFIND / DELETE / MOVE）；连接测试 |
| manifest 与保留 | 设备命名空间、manifest / meta 读写、原子更新、缺失 / 损坏重建、保留策略、孤立 `.tmp` 清理 |
| 编排与调度 | 单飞与恢复互斥、触发方式、指纹跳过 / 强制、阶段进度事件、取消、运行历史、启动恢复、退避重试 |
| 云端恢复 | 恢复前检查、下载校验、解密、复用安全恢复管线、索引暂停 / 对账 / 恢复、失败回滚、恢复后状态 |
| 设置界面 | 「数据与备份」内新增云端备份卡片 / 面板：配置弹窗、连接测试、凭据状态、进度、快照列表、恢复与删除确认、全部确认文案 |
| 测试与文档 | Rust 单元 / 集成测试、前端纯函数与服务测试、Mock 传输 / Mock 凭据 / 临时目录、手工验收记录与文档 |

### 2.2 本期不包含（明确延后）

| 不包含项 | 说明 / 归属 |
| --- | --- |
| S3 兼容适配器与界面 | 数据库 `provider` 字段与前端类型保留 `s3`，第一期界面不提供，命令返回 `UNSUPPORTED_PROVIDER`；后续版本 |
| OneDrive / Google Drive OAuth | 不引入应用注册、OAuth 回调与 Refresh Token；后续独立设计 |
| 多端实时同步 / 双向合并 / CRDT / 协同编辑 | 明确不做；云端备份是快照式单向备份 |
| 同步客户端本身 | Folder 依赖 OneDrive / Dropbox / 坚果云等客户端同步目录；应用不实现上传客户端 |
| 恢复密钥导出 | `export_cloud_backup_recovery_key` 为后续可选能力；第一期不注册命令、不显示入口 |
| 托盘常驻 / 开机自启 / 应用关闭后自动备份 | 不纳入第一期；文档明确应用关闭后调度停止 |
| 自签名证书、企业代理、忽略证书错误 | 不提供默认开关；第一期明确不支持，后续单独设计受控能力 |
| Digest Auth 的 WebDAV / NAS | 第一期使用 Basic Auth + 应用专用密码；仅支持 Digest 的服务提示改用 Folder 或后续适配 |
| manifest / meta 加密 | 默认正文加密、元数据可见（时间、大小、设备名、数据量、快照数），在隐私说明中明确告知 |
| 多配置管理界面 | 表结构以 `id` 主键支持后续多配置，但第一期命令与界面只维护一个配置 |
| 修改本地备份 / 恢复行为、现有搜索与 RAG 索引算法 | 本地恢复命令行为保持不变；仅抽取共享实现，不改外部语义 |
| 云端用量审计、预算、日志清理 | 不属于本说明书范围 |

### 2.3 开工前默认假设（未另行确认时按此执行）

| 编号 | 默认约定 | 说明 |
| --- | --- | --- |
| A1 | **提供方范围：WebDAV + Folder** | 第一期同时实现 WebDAV 与本地同步文件夹；S3 仅保留 schema / 类型占位并返回 `UNSUPPORTED_PROVIDER`。Folder 作为离线验收与演示兜底；WebDAV 自动化使用 Mock，真实坚果云 / Nextcloud 为可选手工验收。 |
| A2 | **单配置 + 设备命名空间 + 只读多设备发现** | 第一期命令与设置页只维护一个云端备份配置（`cloud_backup_configs` 至多一行；schema 仍支持未来多配置）。每台设备使用独立 `device_id` 命名空间；第一期支持列出其他设备快照并恢复（显示设备警告），但不做自动合并或同步。 |
| A3 | **加密与口令策略** | 第一期固定 `age_passphrase` + gzip，扩展名 `.db.age`；正文加密、manifest / meta 明文；口令至少 12 位；「记住口令」默认关闭；自动备份必须已有记住的口令，未记住时只能手动输入口令备份；不实现恢复密钥导出。 |
| A4 | **数据结构必要补充** | 为落实说明书 §8.1 局域网 HTTP 显式确认、§12.4 重试状态与审计、§9.2 配置表范围，迁移 `004` 增补 `cloud_backup_configs.allow_insecure_http`、`cloud_backup_status.retry_count`、`cloud_backup_runs.trigger='retry'`；`schema_version` 定义为迁移数量（`004` 后为 4）；`embedding_profiles` 作为配置元数据纳入快照，默认排除 RAG 索引时同时清空 `app_settings.embedding.active_profile_id`。详见 5.2。 |
| A5 | **传输安全** | WebDAV 默认只允许 HTTPS；HTTP 仅自动允许 `localhost` / `127.0.0.1` / `[::1]`；用户显式勾选风险确认后才允许局域网 HTTP（`allow_insecure_http=1`），设置页持续显示风险提示；不默认关闭证书校验；不跟随跨主机重定向。 |
| A6 | **调度与重试** | 启动后延迟 60 秒首次检查，运行期间每 60 秒检查；`next_run_at = last_success_at + interval_minutes`；自动备份遇到 423 / 429 / 5xx / 超时 / 网络错误按 1 / 5 / 15 分钟退避，最多 3 次，由调度器通过持久化的 `next_run_at` 与 `retry_count` 执行；手动备份不在命令线程里长时间等待退避，失败后由用户重试（若已启用自动备份，调度器继续按策略重试）。 |
| A7 | **`include_rag_index` 默认关闭** | 默认 false；第一期在配置弹窗「高级」中提供开关，开启时二次确认并提示备份体积显著增大、恢复后仍建议重建索引；无论开关如何，`cloud_backup_runs` / `cloud_backup_snapshots` / `cloud_backup_status` 与设备设置永不进入快照。 |
| A8 | **验收方式** | Folder 必须完成真实文件系统端到端验收；WebDAV 自动化使用 Mock 传输，真实服务作为可选手工验收；所有自动化测试不依赖网络、真实云账号或真实等待（使用 Mock 时钟与临时目录）。 |
| A9 | **本地恢复保持不变** | 现有 `get_database_info` / `backup_database` / `restore_database` 对外行为不变；云端恢复只是在下载并解密到临时文件后复用同一恢复管线。本地恢复后若云端配置为启用状态但本机凭据缺失，启动恢复会暂停自动备份并提示补录凭据。 |

---

## 三、现状与可复用资产

当前仓库已有 RAG 后端与云端嵌入（迁移 `003`），但**没有**云端备份表、云端备份命令、远端存储适配器、快照加密模块与云端备份设置面板。以下现有实现必须复用或接入：

| 现状资产 | 位置 | 本期用法 |
| --- | --- | --- |
| 本地数据库备份 | `src-tauri/src/commands/backup.rs` 的 `backup_to`、`VACUUM INTO`、`validate_database_file` | 复用一致快照与文件校验思路；`backup_to` 的临时文件 + 校验 + 重命名策略可参考 |
| 本地恢复与回滚 | `src-tauri/src/commands/backup.rs` 的 `create_safety_backup`、`replace_database`、`restore_from`、`restore_database` | 抽取到公共模块，供云端恢复复用安全副本、替换、重放迁移与失败回滚 |
| 索引恢复协调 | `src-tauri/src/rag/indexer.rs` 的 `IndexService::quiesce_for_restore` / `resume_after_restore`、`reconcile_after_restore` | 云端恢复前暂停索引、恢复后对账并恢复索引服务 |
| 系统凭据库 | `src-tauri/src/rag/credentials.rs` 的 `CredentialStore`、`SystemCredentialStore`、`MemoryCredentialStore` | 复用凭据读写与故障注入；云端备份层需映射为密码 / 口令文案，不沿用 API Key 提示 |
| 云端 HTTP 基础设施 | `src-tauri/src/rag/cloud_embedding.rs` 的 `ureq 3.6`、`native-tls`、超时、错误脱敏、`ScriptedCloudHttpTransport` 写法 | 复用 TLS / 超时 / 脱敏约定；注意现有 `CloudHttpTransport` 只发 POST 且 body 为 `String`，WebDAV 需要扩展或新增独立传输抽象以支持自定义方法、响应头与流式读写，不能破坏现有嵌入测试 |
| 追加式迁移 | `src-tauri/src/db/mod.rs` 的 `MIGRATIONS`、`run_migrations`、`open_connection`、`initialize_database` | 追加 `004_cloud_backup.sql`；保持幂等；`open_connection` 已启用外键与 `busy_timeout = 5000` |
| 数据库恢复入口 | `src-tauri/src/commands/backup.rs` 的 `restore_database`、`initialize_database` | 恢复后重放迁移补齐 `004`；旧版本备份（仅 001–003）恢复不报错；`REQUIRED_TABLES` 保持六张业务表不变 |
| 设置页数据区块 | `src/views/SettingsView.vue`「数据与备份」、`src/components/settings/IndexSettingsPanel.vue` | 在「数据与备份」内新增「云端备份」卡片；复用现有卡片、状态、按钮、弹窗与进度样式，不新增顶级设置分区 |
| 前端通用组件 | `BaseModal.vue`、`ConfirmDialog.vue`、`AppIcon.vue`、`PageHeader.vue`、主题令牌 | 配置弹窗、快照列表、确认框、恢复进度；复用现有弹窗栈与主题变量，不新增 UI 依赖 |
| 前端命令封装 | `src/services/tauri.ts` 的 `invokeCommand`、`CommandError` | 所有新命令通过 `invokeCommand` 调用；参数名 camelCase 对应 Rust snake_case |
| 前端服务与事件写法 | `src/services/rag.ts` 的 `parseRagError`、`listenIndexProgress` / `listenIndexFinished`、`src/services/__tests__/rag.test.ts` | 沿用 `"CODE: 中文提示"` 解析模式与事件订阅 / 取消模式；新增云端备份独立解析函数与服务 |
| 文件对话框 | `src/services/database.ts`、`tauri-plugin-dialog`、`capabilities/default.json` 的 `dialog:default` | Folder 提供方选择本地目录；现有事件权限已含 `core:event:allow-listen` / `allow-unlisten`，无需新增插件 |
| 笔记草稿落盘 | `src/stores/notes.ts` 的 `flushSave()` | 云端恢复前调用，确保没有未落盘笔记内容 |
| 测试写法 | Rust 内存 SQLite + `run_migrations` + 临时目录；前端 Vitest + `web-node` 组件渲染器 | 复用同一风格；新增 `MemoryRemoteStorage`、Mock HTTP 传输与 Mock 时钟，保证不联网、不等待 |

---

## 四、核心行为规约

### 4.1 配置、凭据与设备身份

**配置生命周期：** 未配置 → 已保存未启用（`enabled=0`）→ 已启用（`enabled=1`）→ 运行中 / 失败 / 凭据缺失；用户可随时暂停（`enabled=0`）或删除配置。`enabled` 仅控制自动备份（启动检查与定时调度）；已配置时仍允许手动备份与恢复（需要可用的密码与口令）。

**字段校验规则：**

| 字段 | 校验 / 行为 |
| --- | --- |
| `provider` | 仅 `webdav` / `folder`；`s3` 返回 `UNSUPPORTED_PROVIDER`（schema 保留 `s3` 的 CHECK） |
| `label` | 去除首尾空白后非空，长度 1–60；默认「我的云端备份」 |
| `endpoint` | WebDAV：绝对 `http(s)` URL，禁止 URL 内嵌用户名 / 密码、query 中携带凭据；Folder：绝对路径，必须是已存在的目录，禁止指向当前数据库文件、数据库所在目录及其子目录或包含数据库目录的父目录（避免同步客户端锁定数据库） |
| `remote_path` | 默认 `knowledge-graph-notes`；去除首尾空白与多余斜杠；不得为空；不得包含 `..`、反斜杠、绝对路径前缀或控制字符；每段使用安全编码 |
| `username` | WebDAV 可选；不用于 Folder |
| `password_ref` / `passphrase_ref` | 只由凭据命令维护，`save_cloud_backup_config` 不接收、不返回明文，也不接受直接指定引用名 |
| `encryption_mode` | 第一期固定 `age_passphrase`；`aes_gcm` 仅保留占位，写入返回校验错误 |
| `enabled` | WebDAV `enabled=1` 必须已有可用 `password_ref`；任何提供方自动备份都要求 `passphrase_ref` 非空；Folder 不要求远端密码 |
| `interval_minutes` | 整数 5–10080（默认 60）；最小 5 分钟 |
| `retention_count` | 整数 1–100（默认 10） |
| `retention_days` | 整数 0–3650（默认 7）；0 表示只按份数保留 |
| `include_rag_index` | 布尔，默认 false；开启时前端二次确认 |
| `timeout_ms` | 整数 1000–600000（默认 60000） |
| `allow_insecure_http` | 布尔，默认 false；仅对非 localhost 的 HTTP WebDAV 地址有意义；为 true 时设置页持续显示风险提示 |

**单配置约束：** 第一期 `save_cloud_backup_config` 在无 `id` 时仅在不存在配置时创建（生成 UUID）；已存在配置时返回 `VALIDATION_FAILED` 并提示编辑现有配置；修改必须携带已有 `id`。删除配置使用补充命令 `delete_cloud_backup_config`；运行中 / 恢复中拒绝删除（`CLOUD_BUSY`），删除时级联清理状态、运行历史、快照缓存并同步删除两条系统凭据。

**凭据规则：**

- 系统凭据键名：`kgn:cloud-backup:<configId>:password`（WebDAV 密码 / 后续 S3 Secret Key）与 `kgn:cloud-backup:<configId>:passphrase`（加密口令）；
- `set_cloud_backup_secret(configId, kind, value)` 中 `kind` 为 `password | passphrase`；口令至少 12 位；命令参数不回显、不写日志、不进错误信息；
- `passphrase_ref` 非空表示「已记住口令」；未记住时口令只在单次 `run_cloud_backup_now` / `restore_from_cloud_backup` 调用的内存中使用；
- 清除口令同步清空 `passphrase_ref` 并将 `cloud_backup_configs.enabled=0`；清除 WebDAV 密码同步清空 `password_ref` 并关闭自动备份；清除口令时提示已有快照仍需原口令才能恢复；
- 所有返回配置对象的命令只返回 `has_password` / `has_passphrase` 布尔值，不返回引用名或明文；
- 自动化测试须扫描数据库文件、快照文件、manifest、meta、日志与错误字符串，确认测试密钥字符串不出现。

**设备身份：**

| 键 | 位置 | 行为 |
| --- | --- | --- |
| `cloud_backup.device_id` | `app_settings`（JSON 字符串） | 首次启用云端备份时生成 UUID；用于远端 `devices/<device-id>/` 命名空间；快照中清除；云恢复后重新生成 |
| `cloud_backup.device_label` | `app_settings`（JSON 字符串） | 默认取主机名，可修改；快照中清除；云恢复后重置为主机名；删除配置不删除设备身份 |

### 4.2 快照生成、数据范围与内容指纹

**唯一来源：** 快照只能是 `VACUUM INTO` 生成的一致副本，禁止直接上传正在使用的 `.db`、`-wal` 或 `-shm`。完整流程：

1. 获取备份单飞锁，确认当前没有恢复任务，且配置存在、凭据 / 口令可用；
2. 在应用缓存目录创建临时路径，使用当前数据库执行 `VACUUM INTO <临时 db>`；
3. 打开临时副本，执行 `PRAGMA quick_check` 与必要业务表校验（六张业务表 + RAG 配置表存在性）；
4. 若 `include_rag_index=false`，删除 `rag_dirty_sources`、`rag_index_builds`、`rag_chunks`、`rag_index_status`，并清空 `app_settings` 中 `embedding.active_profile_id`；保留 `embedding_profiles`、`inference_providers` 等配置元数据；
5. 删除 `cloud_backup_runs`、`cloud_backup_snapshots`、`cloud_backup_status` 的全部记录，清除 `app_settings` 中的 `cloud_backup.device_id` / `cloud_backup.device_label`，将 `cloud_backup_configs.enabled` 置为 `0`；
6. 执行一次 `VACUUM` 回收空间，并再次校验 SQLite 文件头、`quick_check`、必要业务表与关键计数；
7. 读取计数与快照元数据，计算业务内容指纹；
8. 关闭副本，进入 gzip 压缩与 `age` 加密；加密完成后计算密文 SHA-256 并写入 meta；
9. 上传密文 `.db.age` 与 `.meta.json`，原子更新 manifest；
10. 上传成功后按保留策略清理旧快照；
11. 无论成功、失败或取消，删除所有本地临时文件与远端孤立 `.tmp`（启动时清理超过 24 小时的孤立 `.tmp`）。

**数据范围（默认）：** 详见 5.4。核心业务数据、`app_settings`（无设备字段）、`inference_providers`（仅元数据）、`embedding_profiles`（仅配置）、`cloud_backup_configs`（`enabled=0`，仅引用）随快照保存；RAG 派生表、云端备份本地运行表、WAL / SHM 与所有密钥永不进入快照。

**内容指纹：**

- 对快照中最终保留的业务与配置表按主键升序逐行哈希，至少包含：`courses`、`knowledge_points`、`notes`、`tags`、`note_tags`、`knowledge_relations`、`relation_types`、`relation_suggestions`、`app_settings`、`inference_providers`、`embedding_profiles`、`cloud_backup_configs`；
- 哈希输入包含表名、列名、列类型标记、NULL 标记与带长度前缀的值，避免拼接歧义；不包含 `rag_*` 表、`cloud_backup_*` 本地运行表与文件页面布局；
- 同一逻辑数据多次计算结果完全一致；任一业务 / 配置字段变化（包括笔记保存、标签增删、关联变更）导致指纹变化；
- 指纹与 `cloud_backup_status.last_fingerprint` 相同且 `force=false` 时跳过上传，记录一条 `skipped` 运行，不生成加密文件、不修改远端；
- 手动备份可选择强制上传绕过指纹检查；`force=true` 时仍按完整流程上传。

**空库与超大库：**

- 空库允许备份，元数据计数为 0，界面提示「当前没有业务数据」；
- 数据库超过 100 MB 时，状态 / 快照元数据提供体积提示字段，界面提示备份体积与预计耗时；
- 快照、压缩、加密、上传、下载全部使用流式读写，不把整个文件读入内存；临时文件放在应用缓存目录并保证失败 / 取消后立即清理。

### 4.3 加密、传输与脱敏

**加密流程：**

```text
SQLite 快照
  → gzip 压缩（流式）
  → age 口令加密（scrypt，流式）
  → 计算密文 SHA-256
  → 上传 .db.age
```

- 文件扩展名 `.db.age`；meta 中 `sha256` 为密文哈希，`content_fingerprint` 为业务内容指纹；
- 解密前先校验密文 SHA-256：不一致返回 `SNAPSHOT_CORRUPTED`，不触碰当前数据库；
- 口令错误或密文认证失败返回 `PASSPHRASE_INVALID`（提示「口令错误或快照已损坏」）；哈希一致但 SQLite 校验失败返回 `SNAPSHOT_CORRUPTED`；
- 若 T0 确认不引入 `age`，备选 Argon2id + AES-256-GCM 必须保持同一 `SnapshotCipher` 接口并满足随机 nonce、认证标签、分块格式与流式要求；第一期推荐直接使用 `age`；
- 口令不进入数据库、manifest、meta、日志、前端 `localStorage`；错误信息不回显完整密码、口令、Authorization 头或带凭据 URL；
- `manifest.json` 与 `.meta.json` 默认不加密，云端可见备份时间、大小、设备名、数据量计数与快照数，需在隐私说明与设置页文案中明确告知；后续可将 manifest / meta 改为加密，第一期不做。

**传输安全（WebDAV）：**

- 只允许 HTTPS；HTTP 仅自动允许 `localhost` / `127.0.0.1` / `[::1]`；其他 HTTP 地址必须用户显式确认 `allow_insecure_http=true`，设置页持续显示风险提示；
- Basic Auth + 应用专用密码；第一期不支持 Digest；不默认关闭证书校验；不跟随跨主机重定向（避免 Authorization 头泄露）；
- 每个路径段做 percent-encoding，不直接拼接中文、空格或特殊字符；
- 错误信息脱敏，不回显完整 URL 中的账号密码或 Authorization 头；`Debug` 实现不得泄露敏感字段。

### 4.4 远端目录、manifest 与保留策略

**远端目录结构：**

```text
<remote_path>/
  devices/
    <device-id>/
      manifest.json
      snapshots/
        kgn-20261217T103000Z-ab12cd34.db.age
        kgn-20261217T103000Z-ab12cd34.meta.json
```

- 快照文件名使用 UTC 时间戳 `yyyyMMddTHHmmssZ` + 8 位短随机十六进制，避免中文与特殊字符；`.meta.json` 与 `.db.age` 同名；
- 用户修改 `remote_path` 只改变应用根目录，不改变 `devices/<device-id>/` 命名空间结构；
- 目录不存在时逐级创建；WebDAV `MKCOL` 返回 405 按目录已存在处理。

**meta 结构：** 至少包含说明书 §9.3 字段：`format`、`id`、`file`、`size_bytes`、`sha256`、`content_fingerprint`、`created_at`、`app_version`、`schema_version`、`device_id`、`device_label`、`counts`（`course_count`、`knowledge_point_count`、`note_count`、`tag_count`、`relation_count`）与 `encryption`（`alg`、`compression`）。可附加非破坏性字段（如 `rag_index_included`），但旧版本字段缺失时不得崩溃。

**manifest 结构：** `format`、`app`（`knowledge-graph-notes`）、`device_id`、`device_label`、`updated_at`、`snapshots` 数组；每个条目是 meta 的精简索引（`id`、`file`、`meta`、`size_bytes`、`sha256`、`content_fingerprint`、`created_at`、`app_version`、`schema_version`）。

**原子更新与重建：**

1. 先上传 `manifest.json.tmp`，再用 `MOVE` 覆盖 `manifest.json`；
2. 服务不支持 `MOVE`（405 / 501 等）时退化为直接 `PUT`，并在本地或远端保留上一版 manifest 供失败恢复；
3. 快照文件同样是先写 `.tmp`，成功后再 `MOVE` 到正式键；
4. manifest 缺失或损坏时，列出 `snapshots/*.meta.json` 重建；单个 meta 损坏只跳过该条目并提示，不影响其他快照；
5. 启动时清理远端超过 24 小时的孤立 `.tmp` 文件；上传中断时保留旧 manifest，不影响已有快照。

**保留策略：**

- 按 `created_at` 倒序排序；**最新一份永不删除**；
- `retention_days` 内的快照即使超过 `retention_count` 也暂不删除；
- 只有超过保护期且超过份数的快照才删除，删除对应 `.db.age` 与 `.meta.json`；
- 删除成功后更新 manifest 与本地快照缓存；删除失败只记录错误，不阻断本次备份；
- 上传失败时不得执行清理；清理只作用于当前设备命名空间，不影响其他设备。

**多设备列表：** `list_remote_cloud_backups` 先列 `devices/`，再读取每个设备目录的 manifest；返回按设备分组的结果（设备名、快照数、最近备份时间、快照数组）；某个设备 manifest 损坏只影响该设备分组；恢复其他设备快照时返回来源设备信息，界面提示「该快照来自设备 X，恢复会覆盖本机数据」。

**WebDAV 方法与状态映射：** 支持 `MKCOL`、`PUT`、`GET`、`PROPFIND`（`Depth: 1`，解析 `getcontentlength`、`getlastmodified`、`resourcetype`、`href`）、`DELETE`、`MOVE`。连接测试按 §8.1 六步执行：格式校验 → `PROPFIND` 根 → `MKCOL` 应用 / 设备目录 → 上传随机小文件 → 下载比对 → 删除；返回延迟、可用状态与失败原因，不自动保存草稿配置。

### 4.5 调度、单飞、重试、事件与运行历史

**触发方式：**

| 触发 | 说明 |
| --- | --- |
| `manual` | 用户点击「立即备份」；可 `force` 绕过指纹；未记住口令时可临时传入口令 |
| `startup` | 应用启动后延迟 60 秒检查一次 |
| `schedule` | 运行期间每 60 秒检查是否到达 `next_run_at` |
| `retry` | 调度器按退避策略触发的重试（A4 / A6 补充枚举） |

**调度规则：**

- 应用启动后延迟 60 秒进行首次检查；运行期间每 60 秒轮询一次；
- `next_run_at = last_success_at + interval_minutes`；从未成功时取当前时间 + 启动延迟；失败时按 4.5 重试规则更新，不改变 `last_success_at`；
- 仅当 `enabled=1`、密码可用（WebDAV）且 `passphrase_ref` 非空时自动备份；缺任何一项时暂停自动备份并发出 `cloud-backup://status` 事件，绝不静默失败；
- 到达时间后先计算内容指纹，未变化则记录 `skipped`，不上传；手动「强制上传」绕过；
- 应用关闭后调度器停止；下次启动补一次检查，不承诺关机期间自动备份。

**单飞与互斥：**

- 同一时间只允许一个备份或恢复任务；`CloudBackupService` 内维护单飞状态；
- 备份与恢复互斥：备份运行中请求恢复返回 `CLOUD_BUSY`；恢复运行中备份触发返回 `CLOUD_BUSY`；重复触发不排队堆积；
- 恢复优先：检测到恢复任务开始后，调度器不启动新的备份；恢复时复用 `IndexService::quiesce_for_restore()` / `resume_after_restore()`；
- 备份期间允许正常编辑与索引；`VACUUM INTO` 可能短暂等待数据库锁，沿用 `busy_timeout` 与重试；
- 取消在阶段边界生效：已提交阶段保留，当前阶段完成后停止；取消后清理临时文件并记录 `cancelled`；不中断无法取消的当前 HTTP 请求。

**失败与重试：**

| 场景 | 行为 |
| --- | --- |
| 401 / 403 | 不自动重试；提示检查用户名、应用专用密码或权限（`CLOUD_AUTH_FAILED`） |
| 404 / 409 | 不自动重试；提示远端路径无效或目录冲突（`CLOUD_PATH_INVALID` / `CLOUD_CONFLICT`） |
| 405（`MKCOL` 已存在） | 按目录已存在处理，不视为失败；`MOVE` 不支持时退化为直接 PUT |
| 423 Locked | 可重试，退避后最多 3 次（`CLOUD_LOCKED` 作为最终错误） |
| 429 / 5xx | 可重试，指数退避最多 3 次，间隔 1 / 5 / 15 分钟（`CLOUD_RATE_LIMITED` 或网络错误） |
| 超时 / DNS / TLS | 记录网络错误，退避重试；不阻塞本地功能（`CLOUD_TIMEOUT` / `CLOUD_UNREACHABLE` / `NETWORK_UNAVAILABLE`） |
| 507 配额不足 | 不重试；提示清理旧快照或扩容（`CLOUD_QUOTA_EXCEEDED`） |
| 本地文件锁 | 临时文件 + 重命名 + 重试，沿用本地备份的 IO 重试策略 |
| 加密失败 | 不重试；记录 `ENCRYPTION_FAILED`，保留临时文件清理 |
| 上传中断 | 保留旧 manifest；下次启动清理 `.tmp`，不影响已有快照 |

- 成功后重置 `retry_count=0`；失败不改变 `last_success_at`，但更新 `last_attempt_at`、`last_error`、`duration_ms` 与 `retry_count`；
- 自动备份遇到可重试错误时把下一次尝试时间写入 `next_run_at`（1 / 5 / 15 分钟退避，`retry_count` 最多 3）；手动备份直接返回失败结果，不阻塞命令线程等待退避；
- 手动备份失败且自动备份未启用时不自动重试；手动备份失败且自动备份已启用时，调度器按策略继续重试；
- 所有重试逻辑通过注入时钟测试，不在测试中真实等待。

**进度事件：**

```text
cloud-backup://progress
{
  "configId": "uuid",
  "runId": "uuid",
  "phase": "snapshot | encrypt | upload | manifest | prune | download | decrypt | restore",
  "processedBytes": 12345,
  "totalBytes": 123456,
  "message": "正在上传快照"
}
```

```text
cloud-backup://finished
{
  "configId": "uuid",
  "runId": "uuid",
  "status": "succeeded | failed | skipped | cancelled",
  "snapshot": { ... } | null,
  "error": "脱敏错误信息" | null
}
```

```text
cloud-backup://status
{
  "configId": "uuid",
  "enabled": true,
  "credentialState": "ok | password_missing | passphrase_missing",
  "nextRunAt": "2026-12-17T11:00:00Z" | null,
  "message": "下次自动备份时间已更新"
}
```

- 事件按阶段 / 百分之一进度节流，避免刷屏；总字节未知时 `totalBytes=0`，前端按不确定进度展示；
- 事件只携带状态与计数，不携带笔记正文、口令、密码、Authorization 或完整 URL 查询参数；
- 前端仅在设置页打开时订阅事件，离开时取消订阅；收到 `finished` 后重新拉取配置与状态作为事实来源。

**运行历史：** `cloud_backup_runs` 记录触发方式、开始 / 结束时间、状态、快照 ID、远端键、大小、耗时、脱敏错误摘要；不记录笔记正文、口令、密码或完整 URL 查询参数；默认保留最近 50 条，超出时删除最旧记录。

### 4.6 恢复流程与回滚

**恢复前检查：**

1. 前端先调用现有 `notes.flushSave()` 保存当前笔记草稿，确保没有未落盘内容；
2. 用户从快照列表选择目标快照；若当前有备份任务运行返回 `CLOUD_BUSY`；
3. 若口令未记住，弹出输入框并只把口令作为本次调用内存参数传入；
4. 若快照来自其他设备，显示设备名与「恢复会覆盖本机数据」警告；
5. 远程 meta 或快照的 `schema_version` 高于当前应用 `MIGRATIONS.len()`（当前为 4）时拒绝恢复并提示升级应用（`SNAPSHOT_INCOMPATIBLE`），绝不尝试降级。

**恢复步骤：**

```text
下载 .db.age 到临时文件（边写边算 SHA-256）
  → 与 meta.sha256 比对
  → 解密到临时 .db（校验口令 / 认证）
  → 校验 SQLite 文件头 / quick_check / 必要业务表
  → 创建本地安全副本（knowledge_graph-before-restore-<时间>.db）
  → 暂停 RAG 索引服务（quiesce_for_restore）
  → 替换数据库（复用共享 restore_from）
  → 重放幂等迁移（initialize_database）
  → 重建 / 对账 RAG 索引（reconcile_after_restore）
  → 恢复索引服务（resume_after_restore）
  → 返回恢复结果，前端重新加载应用
```

**失败与回滚：**

- 下载失败、哈希不一致、解密失败、SQLite 校验失败：不触碰当前数据库，清理临时文件；
- 替换数据库失败：尝试用安全副本回滚；
- 迁移重放失败：回滚安全副本并重新初始化、重新对账索引；
- 索引对账失败：回滚安全副本、重新初始化并恢复索引服务；
- 所有临时文件在成功或失败后都清理；
- 返回恢复结果（`CloudRestoreResult`）：源快照 ID、来源设备信息、安全副本路径、恢复时间与恢复后的数据库信息；错误统一脱敏。

**恢复后的状态：**

- 快照内 `cloud_backup_configs.enabled` 已强制为 0，恢复后云端备份保持暂停；
- 用户需重新确认配置、补录本机缺失的凭据（来自其他设备时 `has_password` / `has_passphrase` 可能为 false），并手动重新启用；
- `cloud_backup.device_id` 不随快照恢复：恢复成功后清除并重新生成 UUID，`device_label` 重置为主机名，避免写入原设备命名空间；
- RAG 推理配置的 API Key 不随备份恢复，恢复后如使用云端推理需重新设置；
- RAG 索引由现有服务重建或对账，期间检索可能提示「索引未就绪」；若快照包含 RAG 索引（`include_rag_index=true`），对账时模型不可用 / 维度不一致仍按现有规则标记 `stale` 并提示重建；
- 前端重新加载应用，确保所有页面读取恢复后的数据。

**与本地恢复的关系：** 云端恢复必须复用本地恢复的共享函数（`validate_database_file`、`restore_from`、`initialize_database`、`reconcile_after_restore`），不得复制一套替换逻辑；`restore_database` 本地命令保持现有行为与测试不变，云端恢复只是多了一步「下载 + 解密到临时文件」，之后调用同一恢复编排。

### 4.7 隐私、审计与失败边界

- 主要防护：云端存储未授权访问、传输窃听、服务商 / 管理员查看文件、备份被误拷贝；不防护本机已被完全控制、用户主动泄露口令或账号与本机凭据同时失守；
- 所有远端请求由 Rust 端发出，不经过 WebView，不新增 Tauri HTTP 插件；前端不持久化密码 / 口令；
- 错误信息、运行历史、事件、日志与可复制的错误详情全部脱敏（密码、口令、Authorization、带凭据 URL、完整查询参数不出现）；
- 云端备份失败只影响备份状态与提示，不得回滚笔记、知识点、课程、标签、关联等主数据操作，也不得影响本地检索、图谱与本地备份；
- 默认不向云端发送任何数据；未配置或未启用自动备份且用户未手动触发时，不产生云端请求；
- 多设备互不覆盖：所有远端写操作限定在 `devices/<当前 device-id>/`；恢复其他设备快照需明确警告。

---

## 五、数据模型与设置存储

### 5.1 迁移 `004_cloud_backup.sql`

追加到 `MIGRATIONS`，不修改 `001`–`003`；所有语句幂等（`IF NOT EXISTS`），启动与数据库恢复时都重放：

```sql
CREATE TABLE IF NOT EXISTS cloud_backup_configs (
    id TEXT PRIMARY KEY,
    provider TEXT NOT NULL CHECK (provider IN ('webdav', 'folder', 's3')),
    label TEXT NOT NULL,
    endpoint TEXT NOT NULL,
    remote_path TEXT NOT NULL DEFAULT 'knowledge-graph-notes',
    username TEXT,
    password_ref TEXT,
    passphrase_ref TEXT,
    encryption_mode TEXT NOT NULL DEFAULT 'age_passphrase'
        CHECK (encryption_mode IN ('age_passphrase', 'aes_gcm')),
    enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    interval_minutes INTEGER NOT NULL DEFAULT 60 CHECK (interval_minutes >= 5),
    retention_count INTEGER NOT NULL DEFAULT 10 CHECK (retention_count >= 1),
    retention_days INTEGER NOT NULL DEFAULT 7 CHECK (retention_days >= 0),
    include_rag_index INTEGER NOT NULL DEFAULT 0 CHECK (include_rag_index IN (0, 1)),
    timeout_ms INTEGER NOT NULL DEFAULT 60000 CHECK (timeout_ms >= 1000),
    allow_insecure_http INTEGER NOT NULL DEFAULT 0
        CHECK (allow_insecure_http IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cloud_backup_status (
    config_id TEXT PRIMARY KEY
        REFERENCES cloud_backup_configs(id)
        ON DELETE CASCADE,
    last_attempt_at TEXT,
    last_success_at TEXT,
    last_fingerprint TEXT,
    last_error TEXT,
    next_run_at TEXT,
    retry_count INTEGER NOT NULL DEFAULT 0 CHECK (retry_count >= 0),
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cloud_backup_runs (
    id TEXT PRIMARY KEY,
    config_id TEXT NOT NULL
        REFERENCES cloud_backup_configs(id)
        ON DELETE CASCADE,
    trigger TEXT NOT NULL CHECK (trigger IN ('manual', 'startup', 'schedule', 'retry')),
    status TEXT NOT NULL CHECK (status IN ('running', 'succeeded', 'failed', 'skipped', 'cancelled')),
    snapshot_id TEXT,
    remote_key TEXT,
    size_bytes INTEGER,
    duration_ms INTEGER,
    error TEXT,
    started_at TEXT NOT NULL,
    finished_at TEXT
);

CREATE TABLE IF NOT EXISTS cloud_backup_snapshots (
    config_id TEXT NOT NULL
        REFERENCES cloud_backup_configs(id)
        ON DELETE CASCADE,
    snapshot_id TEXT NOT NULL,
    remote_key TEXT NOT NULL,
    meta_key TEXT,
    file_hash TEXT NOT NULL,
    content_fingerprint TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    app_version TEXT,
    schema_version INTEGER,
    device_id TEXT,
    created_at TEXT NOT NULL,
    uploaded_at TEXT NOT NULL,
    PRIMARY KEY (config_id, snapshot_id)
);

CREATE INDEX IF NOT EXISTS idx_cloud_backup_runs_config
ON cloud_backup_runs(config_id, started_at);

CREATE INDEX IF NOT EXISTS idx_cloud_backup_snapshots_config
ON cloud_backup_snapshots(config_id, created_at);
```

### 5.2 相对说明书草案的必要补充

| 补充项 | 原因 | 实现约束 |
| --- | --- | --- |
| `cloud_backup_configs.allow_insecure_http` | 说明书 §8.1 要求局域网 HTTP 必须用户显式确认并持续提示，需要持久化确认状态 | 默认 0；非 `localhost` 的 `http://` WebDAV 地址未显式确认时拒绝保存 / 连接测试；界面持续显示风险提示 |
| `cloud_backup_status.retry_count` | 说明书 §12.4 要求失败退避重试并重置计数，需跨重启保留重试状态 | 成功清零；可重试失败递增；达到 3 次后不再自动重试；手动备份不受退避阻塞 |
| `cloud_backup_runs.trigger` 增加 `'retry'` | 让退避重试在运行历史中可审计，与用户手动触发区分 | 仅新增允许值；`status` 与其它字段沿用说明书 |
| `schema_version` 定义 | 说明书 §9.3 / §13.1 需要比较快照与当前应用版本 | 定义为 `MIGRATIONS.len()`（`004` 落地后为 4），由 `db::current_schema_version()` 提供；meta / manifest 写入 4；恢复时 `snapshot.schema_version > 当前值` 拒绝 |
| `embedding_profiles` 纳入快照 | 说明书 §9.2 列出 `inference_providers` 但未列 `embedding_profiles`；后者属于配置元数据，不含向量，保留后可重建索引 | 默认保留 `inference_providers` 与 `embedding_profiles`；排除 RAG 索引时清空 `app_settings.embedding.active_profile_id`，恢复后由现有索引服务重建 / 对账 |
| 单配置约束 | 说明书 §6.1 形态 A 为一台设备一个目标，schema 支持未来多配置 | 不加数据库唯一约束；由 `cloud_backup` 命令层保证第一期至多一行，避免阻断后续多配置扩展 |
| `delete_cloud_backup_config` 命令 | 说明书 §7.4 / §14 要求删除配置同步删除凭据并级联清理，但 §15 命令表未列删除命令 | 作为补充命令加入；运行中 / 恢复中拒绝；删除配置、凭据、状态、历史与快照缓存 |

### 5.3 设置键与设备身份

| 键 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `cloud_backup.device_id` | `string \| null`（JSON） | 不存在 / `null` | 首次启用云端备份时生成 UUID；快照中删除；云恢复后重新生成；删除配置保留 |
| `cloud_backup.device_label` | `string`（JSON） | 主机名 | 可由用户修改；快照中删除；云恢复后重置为主机名 |

`app_settings` 由现有 `rag::settings::ensure_defaults` 维护其他键；云端设备键在首次启用 / 修改标签 / 恢复时由 `cloud_backup` 模块读写，不要求迁移种子。设备 ID 生成失败的兜底：返回校验 / 内部错误，不创建启用配置。

### 5.4 快照数据范围与 `schema_version`

| 内容 | 默认进入快照 | 说明 |
| --- | --- | --- |
| `courses`、`knowledge_points`、`notes`、`tags`、`note_tags` | ✅ | 核心业务数据 |
| `knowledge_relations`、`relation_types`、`relation_suggestions` | ✅ | 核心业务数据 |
| `app_settings` | ✅ | 清除 `cloud_backup.device_id` / `device_label`；排除 RAG 索引时清空 `embedding.active_profile_id` |
| `inference_providers` | ✅ | 仅元数据；`api_key_ref` 为引用，不含 API Key |
| `embedding_profiles` | ✅ | 配置元数据，不含向量；恢复后用于重建索引 |
| `cloud_backup_configs` | ✅（`enabled=0`） | 保留配置元数据；凭据引用不包含密钥 |
| `rag_chunks`、`rag_index_builds`、`rag_dirty_sources`、`rag_index_status` | ❌（默认） | `include_rag_index=true` 时保留四张表；默认删除并在恢复后重建 / 对账 |
| `cloud_backup_runs`、`cloud_backup_snapshots`、`cloud_backup_status` | ❌ | 设备本地运行历史 / 缓存 / 调度状态，任何情况下都从快照删除 |
| `knowledge_graph.db-wal` / `-shm` | ❌ | `VACUUM INTO` 生成干净副本 |
| WebDAV 密码、加密口令、API Key | ❌ | 只存系统凭据，永不进入数据库、快照、meta 或 manifest |

**元数据字段：** meta 与 manifest 含 `schema_version`（4）、`app_version`（取应用版本）、`device_id`、`device_label`、`created_at`（UTC ISO 8601）、`counts`（五类业务计数）。快照内 `cloud_backup_configs.enabled` 强制为 0。

### 5.5 公共快照 / 恢复管线抽取

- 将 `commands/backup.rs` 中可复用的文件校验、安全副本、替换数据库、回滚与 IO 重试逻辑抽取到独立模块（建议 `src-tauri/src/backup/mod.rs`），保持 `commands/backup.rs` 是薄命令层并保持现有错误文案与行为不变；
- 抽取或封装一个可复用的恢复编排函数，覆盖「校验 → 安全副本 → 替换 → `initialize_database` → 索引对账 → 失败回滚」，由本地 `restore_database` 与云端 `restore_from_cloud_backup` 共用；
- 在 `db/mod.rs` 新增 `current_schema_version()`（返回 `MIGRATIONS.len() as i64`），并保持 `REQUIRED_TABLES` 为六张业务表不变；
- 现有备份 / 恢复测试全部迁移或保留通过；云端恢复测试不得绕过共享管线直接替换文件。

---

## 六、后端接口契约

命令名在实现时可按现有风格微调，行为以本文与说明书为准。错误统一为 `"错误码: 中文提示"` 开头，前端解析后只展示中文提示。

### 6.1 Tauri 命令

| 命令 | 入参 | 行为与返回 | 主要错误 |
| --- | --- | --- | --- |
| `get_cloud_backup_config` | 无 | 返回唯一配置对象或 `null`；含 `has_password` / `has_passphrase` 与设备 `device_id` / `device_label`；不返回凭据引用名与明文 | — |
| `save_cloud_backup_config` | `config`（`id?`、`provider`、`label`、`endpoint`、`remotePath`、`username?`、`deviceLabel?`、`intervalMinutes`、`retentionCount`、`retentionDays`、`includeRagIndex`、`timeoutMs`、`enabled`、`allowInsecureHttp`） | 新建或更新非敏感配置；校验 4.1 规则；`deviceLabel` 传入时更新 `cloud_backup.device_label`；返回更新后的配置视图；不接收密码 / 口令 | `VALIDATION_FAILED`、`UNSUPPORTED_PROVIDER`、`CREDENTIAL_NOT_FOUND`、`PASSPHRASE_REQUIRED` |
| `delete_cloud_backup_config` | `configId` | 删除配置并级联清理状态 / 历史 / 快照缓存，同步删除两条系统凭据；运行 / 恢复中拒绝 | `CLOUD_BUSY`、`CLOUD_BACKUP_NOT_CONFIGURED` |
| `set_cloud_backup_secret` | `configId`、`kind`（`password \| passphrase`）、`value` | 写入系统凭据并更新对应 `*_ref`；口令至少 12 位；`value` 不写日志、不回显 | `VALIDATION_FAILED`、`CREDENTIAL_STORE_FAILED`、`CLOUD_BACKUP_NOT_CONFIGURED` |
| `clear_cloud_backup_secret` | `configId`、`kind` | 删除系统凭据、清空引用；清除口令 / WebDAV 密码同步 `enabled=0` | `VALIDATION_FAILED`、`CREDENTIAL_STORE_FAILED` |
| `test_cloud_backup_connection` | `draft`（非敏感草稿配置）、`password?`（临时密码） | 按 §8.1 六步测试（Folder 为目录读写 / 临时文件往返）；不自动保存配置或凭据；返回 `{ ok, latencyMs, message }` | `VALIDATION_FAILED`、`CLOUD_AUTH_FAILED`、`CLOUD_UNREACHABLE`、`CLOUD_TIMEOUT`、`CLOUD_PATH_INVALID`、`CLOUD_CONFLICT` |
| `run_cloud_backup_now` | `configId`、`force?=false`、`passphrase?` | 单飞启动备份任务，立即返回 `{ runId }`；进度通过事件推送；未记住口令且未传口令返回 `PASSPHRASE_REQUIRED` | `CLOUD_BACKUP_NOT_CONFIGURED`、`CLOUD_BUSY`、`CREDENTIAL_NOT_FOUND`、`PASSPHRASE_REQUIRED`、`VALIDATION_FAILED` |
| `cancel_cloud_backup` | `runId?` | 给当前任务设置取消标记；在阶段边界生效；返回取消请求后的任务状态；无运行任务返回校验错误 | `VALIDATION_FAILED` |
| `list_remote_cloud_backups` | `configId` | 读取远端设备目录与 manifest（缺失时从 meta 重建），返回按设备分组的快照数组与设备信息 | `CLOUD_BACKUP_NOT_CONFIGURED`、`CREDENTIAL_NOT_FOUND`、`CLOUD_AUTH_FAILED`、`CLOUD_UNREACHABLE`、`CLOUD_PATH_INVALID` |
| `restore_from_cloud_backup` | `configId`、`snapshotId`、`passphrase?` | 下载、校验 SHA-256、解密、校验并复用共享恢复管线恢复；返回 `CloudRestoreResult`（源快照、来源设备、安全副本路径、恢复时间、数据库信息）；运行中任务互斥 | `CLOUD_BUSY`、`PASSPHRASE_REQUIRED`、`PASSPHRASE_INVALID`、`SNAPSHOT_NOT_FOUND`、`SNAPSHOT_CORRUPTED`、`SNAPSHOT_INCOMPATIBLE`、`RESTORE_FAILED`、`CREDENTIAL_NOT_FOUND` |
| `delete_remote_cloud_backup` | `configId`、`snapshotId` | 删除远端 `.db.age` 与 `.meta.json`，更新 manifest 与本地缓存；远端文件缺失按幂等处理；不直接删除本地数据库 | `SNAPSHOT_NOT_FOUND`、`CLOUD_BUSY`（恢复 / 备份中）、`CLOUD_AUTH_FAILED`、`CLOUD_QUOTA_EXCEEDED` 等远端错误 |
| `get_cloud_backup_status` | `configId?` | 返回状态、下次运行时间、凭据状态、最近错误、当前活动任务与最近 50 条运行历史；未配置时返回空状态 | `CLOUD_BACKUP_NOT_CONFIGURED`（可选） |
| `export_cloud_backup_recovery_key` | — | 第一期不注册、不显示入口；后续版本实现 | — |

**参数与安全约定：**

- `save_cloud_backup_config` 只接收非敏感配置，不接受密码 / 口令；`set_cloud_backup_secret` 的 `value` 不写入日志、不回显；
- `run_cloud_backup_now(configId, force, passphrase?)` 与 `restore_from_cloud_backup(configId, snapshotId, passphrase?)` 的临时口令仅在本次调用内存中使用，不持久化；
- `test_cloud_backup_connection` 可接收尚未保存的草稿与临时密码，测试通过后不自动保存；
- 所有返回配置对象的命令只返回 `has_password` / `has_passphrase` 布尔值，不返回凭据引用名或明文；
- 前端调用采用 camelCase 参数，Rust 命令内部做 snake_case 映射；所有核心逻辑应可在无 `AppHandle` 的测试中调用（命令层仅做参数拆分、状态获取与事件转发）。

### 6.2 事件

| 事件 | 触发 | 负载（camelCase） |
| --- | --- | --- |
| `cloud-backup://progress` | 快照、加密、上传、清单、清理、下载、解密、恢复阶段，节流发送 | `configId`、`runId`、`phase`（`snapshot \| encrypt \| upload \| manifest \| prune \| download \| decrypt \| restore`）、`processedBytes`、`totalBytes`、`message` |
| `cloud-backup://finished` | 备份成功 / 失败 / 跳过 / 取消 | `configId`、`runId`、`status`（`succeeded \| failed \| skipped \| cancelled`）、`snapshot`（`CloudBackupSnapshotMeta \| null`）、`error`（脱敏字符串或 `null`） |
| `cloud-backup://status` | 配置启用 / 暂停、凭据缺失、下次计划变化 | `configId`、`enabled`、`credentialState`（`ok \| password_missing \| passphrase_missing`）、`nextRunAt`、`message` |

事件不携带笔记正文、密码、口令、Authorization 或完整 URL 查询参数；前端只在设置页挂载期间监听，卸载时取消监听。

### 6.3 错误码

沿用说明书 §21；统一 `"错误码: 中文提示"` 格式：

| 错误码 | 用户提示 | 触发 / 建议操作 |
| --- | --- | --- |
| `CLOUD_BACKUP_NOT_CONFIGURED` | 尚未配置云端备份 | 打开设置完成配置 |
| `CLOUD_BACKUP_DISABLED` | 云端备份已暂停 | 启用自动备份或手动备份 |
| `UNSUPPORTED_PROVIDER` | 当前版本不支持该云服务 | 选择 WebDAV 或同步文件夹 |
| `CREDENTIAL_NOT_FOUND` | 未找到云端凭据 | 重新填写密码或口令 |
| `CREDENTIAL_STORE_FAILED` | 系统凭据库不可用 | 检查系统凭据服务或稍后重试 |
| `CLOUD_AUTH_FAILED` | 云端认证失败 | 检查用户名、应用专用密码或权限 |
| `CLOUD_UNREACHABLE` | 无法连接云端服务 | 检查地址、网络与证书 |
| `CLOUD_TIMEOUT` | 云端请求超时 | 稍后重试或检查网络 |
| `CLOUD_RATE_LIMITED` | 请求过于频繁 | 稍后重试，降低备份频率 |
| `CLOUD_QUOTA_EXCEEDED` | 云端空间不足 | 清理旧快照或扩容 |
| `CLOUD_PATH_INVALID` | 远端路径无效或不可写 | 检查目录与权限 |
| `CLOUD_CONFLICT` | 远端目录冲突 | 更换远程目录或清理冲突文件 |
| `CLOUD_LOCKED` | 远端文件被锁定 | 稍后重试，检查同步客户端 |
| `CLOUD_BUSY` | 已有备份或恢复任务运行 | 等待完成后再试 |
| `PASSPHRASE_REQUIRED` | 需要输入加密口令 | 输入口令或启用「记住口令」 |
| `PASSPHRASE_INVALID` | 口令错误或快照已损坏 | 重新输入；仍失败则检查快照 |
| `SNAPSHOT_NOT_FOUND` | 找不到该云端快照 | 刷新列表 |
| `SNAPSHOT_CORRUPTED` | 快照校验失败 | 选择其他快照，检查上传完整性 |
| `SNAPSHOT_INCOMPATIBLE` | 快照来自更高版本应用 | 升级应用后再恢复 |
| `RESTORE_FAILED` | 恢复失败，已尝试回滚 | 查看安全副本与错误详情 |
| `VALIDATION_FAILED` | 参数不合法 | 检查地址、路径、份数与间隔 |
| `NETWORK_UNAVAILABLE` | 当前网络不可用 | 恢复网络后重试 |
| `ENCRYPTION_FAILED` | 快照加密失败 | 检查磁盘空间与口令后重试 |

补充错误码仅允许在保持 `"CODE: 中文提示"` 约定下追加，并需在 T12 差异记录中登记。

### 6.4 后端模块与托管状态（建议）

```text
src-tauri/src/
  cloud_backup/
    mod.rs
    config.rs        # 配置 CRUD、校验、设备身份、凭据管理与 enabled 规则
    snapshot.rs      # VACUUM INTO、数据裁剪、校验、内容指纹、元数据
    crypto.rs        # gzip + age 加密 / 解密、SHA-256、流式进度
    manifest.rs      # manifest / meta 结构、原子更新、重建、保留策略
    remote/
      mod.rs         # RemoteStorage trait 与统一错误映射
      folder.rs      # 本地同步文件夹适配器
      webdav.rs      # WebDAV 适配器、PROPFIND 解析、状态码映射
      mock.rs        # MemoryRemoteStorage / ScriptedRemoteHttpTransport（测试）
    service.rs       # CloudBackupService：单飞、编排、运行历史、事件、取消
    scheduler.rs     # 后台调度、时钟注入、重试、启动恢复
    restore.rs       # 下载、校验、解密、共享恢复管线、回滚、恢复后状态
    errors.rs        # 错误码格式化与脱敏辅助
  backup/mod.rs      # 从 commands/backup.rs 抽取的共享校验 / 恢复管线
  models/cloud_backup.rs
  commands/cloud_backup.rs
```

- `CloudBackupService` 通过 `.manage(...)` 注入 Tauri 状态；持有数据库路径、应用缓存目录、`Arc<dyn CredentialStore>`、传输 / 适配器工厂、可注入时钟与事件 sink；单飞锁与调度线程由服务管理；
- `lib.rs` 的 `setup` 在 `initialize_database` 与索引服务初始化后创建并托管 `CloudBackupService`，执行启动恢复并启动调度线程；注册 6.1 全部命令；
- 命令层为薄封装：取连接 / 服务、拆分 camelCase 参数、调用核心逻辑、格式化错误；不把 `AppHandle` 传入核心业务测试；
- 不新增 Tauri 插件或 capabilities 权限；现有 `core:event:allow-listen` / `allow-unlisten` 与 `dialog:default` 足够。

---

## 七、前端界面要求

### 7.1 入口与组件拆分

在 `SettingsView.vue` 的「数据与备份」pane 中、现有本地数据库卡片下方新增「云端备份」卡片（不新增顶级设置分区）。建议拆分：

- `src/components/settings/CloudBackupPanel.vue`：状态卡片、摘要、按钮、进度区、启动加载与事件订阅；
- `src/components/settings/CloudBackupConfigDialog.vue`：新建 / 编辑配置、凭据输入、连接测试、启用确认；
- `src/components/settings/CloudBackupSnapshotDialog.vue`：快照列表（按设备分组）、刷新、恢复 / 删除入口；
- 恢复确认与口令输入可复用 `ConfirmDialog` / `BaseModal` 或独立 `CloudBackupRestoreDialog.vue`；
- 复用 `BaseModal`、`ConfirmDialog`、`AppIcon`、`PageHeader`、现有按钮 / 卡片 / 状态色与主题令牌，不新增 UI 依赖。

### 7.2 设置页状态

| 状态 | 显示 | 可用操作 |
| --- | --- | --- |
| 未配置 | 「添加云端备份」入口与隐私说明（快照式备份、默认不含索引、密钥只存本机凭据） | 添加配置、测试连接 |
| 已配置未启用 | 配置摘要（提供方、地址 / 目录、远端路径、保留策略）、凭据状态、最近成功时间 | 编辑、测试连接、立即备份、启用、删除 |
| 已启用 | 下次计划、最近成功、远端快照数 | 立即备份、暂停、编辑、查看快照、删除 |
| 运行中 | 阶段、进度条、已处理 / 总字节、取消（阶段间） | 查看进度、取消 |
| 失败 | 脱敏错误摘要与建议操作 | 重试、编辑、查看日志 / 最近运行 |
| 凭据缺失 | 「需要重新输入密码 / 口令」提示与补录入口 | 补录凭据、编辑 |
| 恢复中 | 下载 / 解密 / 恢复阶段进度 | 禁止编辑、禁止重复恢复 |

### 7.3 配置表单要求

- 提供方选择：WebDAV / 本地同步文件夹；S3 置灰并说明「后续版本开放」；
- 字段：名称、WebDAV 地址或 Folder 目录（带系统目录选择按钮）、远端应用目录、用户名（WebDAV）、密码（WebDAV）、加密口令与确认、记住口令（默认关闭）、自动备份间隔、保留份数、保护天数、高级折叠区（超时、`include_rag_index`、局域网 HTTP 风险确认）；
- 密码与口令输入框不回显已保存值，只显示「已设置」与「更换 / 清除」；保存时只提交非敏感配置，新增配置按「保存配置 → 写入凭据 → 如启用再保存 enabled」顺序调用命令；自动备份要求已记住口令，未记住时界面明确说明只能手动输入口令备份；
- `include_rag_index` 放在默认折叠的「高级」区，开启时二次确认并提示体积、隐私与恢复后仍需重建索引；
- 局域网 HTTP 仅当用户勾选风险确认后可保存，设置页持续显示风险提示；
- 「测试连接」使用草稿配置与临时密码调用 `test_cloud_backup_connection`，不自动保存配置或凭据，显示延迟与失败原因；
- 启用前显示说明书 §16.3 的启用确认文案；保存 / 测试 / 删除期间按钮显示忙碌态并防重复提交；表单错误定位到对应字段并显示中文提示。

### 7.4 快照列表

弹窗列：

- 备份时间（本地时区展示，存储为 UTC）；
- 大小；
- 设备名（其他设备带标记与警告）；
- 应用版本；
- 数据量摘要（课程 / 知识点 / 笔记数）；
- 操作：恢复、删除。

空状态：「还没有云端快照，先执行一次立即备份」。刷新按钮重新读取 manifest；读取失败时显示脱敏错误与重试，不清空已有列表；删除确认文案采用说明书 §16.3；恢复其他设备快照前显示「该快照来自设备 X，恢复会覆盖本机数据」；删除最新一份时提示建议至少保留最近一份（仍允许用户确认删除）。

### 7.5 恢复流程

1. 点击恢复前调用 `notes.flushSave()` 保存当前笔记草稿；
2. 若口令未记住，弹出输入框（不回显、不持久化），作为本次 `passphrase` 参数传入；
3. 显示恢复确认（见说明书 §16.3）；其他设备快照追加设备名警告；若快照 `schema_version` 高于当前应用，直接提示升级并禁用恢复；
4. 恢复期间显示阶段进度「下载 → 校验 → 解密 → 恢复 → 重建索引」，禁止编辑与重复恢复；恢复中不关闭弹窗、不响应 Esc 关闭进度；
5. 成功后显示安全副本路径与恢复结果，按现有本地恢复模式延时重新加载应用（`window.location.reload()`），确保所有页面读取恢复后的数据；提示云端备份已暂停、设备 ID 已重新生成、需重新确认配置后启用；
6. 失败时展示脱敏错误与建议操作（重试 / 检查凭据 / 选择其他快照），所有临时文件已由后端清理；不清空当前数据库。

### 7.6 进度、错误与确认文案

- 备份进度文案：「生成快照 → 加密 → 上传 → 更新清单 → 清理旧快照」；
- 恢复进度文案：「下载 → 校验 → 解密 → 恢复 → 重建索引」；
- 错误按错误码映射为中文提示，并提供「重试 / 检查凭据 / 打开设置 / 清理旧快照」等操作；不显示完整 Authorization 头、密码、口令或带凭据 URL；错误详情可展开复制，复制内容同样脱敏。

确认文案沿用说明书 §16.3：

启用云端备份：

> 云端备份会把加密后的数据库快照上传到你配置的远端存储。默认不包含检索索引；WebDAV 密码与加密口令只保存在本机系统凭据库。你可以随时暂停自动备份。

设置口令：

> 该口令用于加密云端快照。忘记口令将无法恢复云端备份。口令不会上传到云端，也不会写入数据库。

恢复：

> 将使用所选云端快照覆盖本机数据库。恢复前会自动创建本地安全副本；恢复后检索索引会重建，云端备份会保持暂停，需重新确认配置后启用。

删除快照：

> 删除后该远端快照不可恢复。建议至少保留最近一份。

暂停自动备份：

> 暂停后不再自动上传；已有快照仍保留，并继续按保留策略管理。

### 7.7 交互与可访问性约定

- 复用 `BaseModal`、`ConfirmDialog`、`AppIcon` 与主题变量；所有按钮有禁用态与加载态，避免重复提交；
- 键盘可操作，Esc 关闭普通弹窗，焦点回到触发按钮；恢复进行中的进度弹窗不响应 Esc；
- 窄窗口下表单纵向排列，快照表格可横向滚动；深浅色主题使用现有令牌，不写死颜色；
- 不新增全局 Pinia store 依赖、不修改路由；不引入模拟数据；不使用 emoji；
- 前端不持有云端密码或加密口令的持久化副本，不写入 `localStorage` / `sessionStorage`。

---

## 八、工作分解（WBS）

> 以下复选框为实施清单；完成一项勾选一项。模块划分可按实际调整，但文件职责、行为规约与验收标准不得缺失。

### 阶段 P0 · 方案确认与依赖验证（0.5 人日）

#### T0 方案确认与依赖验证

- [x] 确认并记录 A1–A9 默认约定（提供方、单配置、口令策略、保留策略、数据范围、HTTP 策略、重试策略、`include_rag_index`、本地恢复不变）；
- [x] 验证 `age` 口令加密（或备选 Argon2id + AES-256-GCM）在 Windows MSVC、Rust 2024 下编译，流式加密 / 解密、错误口令与篡改检测通过；
- [x] 验证 gzip 流式压缩（`flate2`）与 SHA-256 流式计算，大文件不整文件读入内存；
- [x] 验证 `ureq 3.6` + native-tls 支持 WebDAV 所需自定义方法（MKCOL / PROPFIND / MOVE / DELETE）、Basic Auth、207 XML 响应读取、流式 PUT / GET、超时与禁止跨主机重定向；确定扩展现有 `CloudHttpTransport` 或新增独立 `RemoteHttpTransport`；
- [x] 验证 `keyring 4.2` 在 Windows 凭据管理器写入 / 读取 / 删除 `kgn:cloud-backup:<configId>:password` / `:passphrase` 测试键；
- [x] 评估并锁定新增依赖（建议 `age`、`flate2`、`quick-xml` 或 `roxmltree`、`tempfile`（dev）），记录编译时间、二进制体积与许可证；
- [x] 产出 `docs/T0-云端备份依赖与方案验证记录.md`，记录结论、版本、备选方案与未决风险。

**完成标准：** 本机可离线完成一次 gzip + age 加解密回环与一次 Mock WebDAV 方法 / 流式读写探测；依赖版本锁定；transport 方案确定。

---

### 阶段 P1 · 数据模型、公共管线与配置凭据（2.0 人日）

#### T1 迁移 004 与模型（0.5 人日）

- [x] 新建 `src-tauri/migrations/004_cloud_backup.sql`，按第五章落地表、约束与索引；不修改 `001`–`003`；
- [x] 在 `db/mod.rs` 的 `MIGRATIONS` 追加 `004_cloud_backup`；新增 `current_schema_version()`（返回 `MIGRATIONS.len()`）；
- [x] 新增 `src-tauri/src/models/cloud_backup.rs`：配置、配置视图、状态、运行历史、快照缓存、远端设备分组、恢复结果、进度 / 完成 / 状态事件负载等 serde 结构；字段风格与现有 models 一致；
- [x] 测试：新库迁移幂等、仅 `001`–`003` 的旧库升级后表齐全且业务数据不丢、外键级联（配置 → 状态 / 运行 / 快照）、CHECK 约束、重复初始化不重复数据、`current_schema_version() == 4`。

**完成标准：** `cargo test` 覆盖迁移与模型序列化；旧库升级无报错、重复重放不重复数据。

#### T2 公共快照 / 恢复管线抽取（0.5 人日）

- [x] 将 `commands/backup.rs` 中可复用的 `validate_database_file`、`create_safety_backup`、`replace_database`、`restore_from`、IO 重试 / 路径工具抽到 `src-tauri/src/backup/mod.rs`（名称可按实现调整），保持 `pub(crate)` 可见；
- [x] 保持 `commands/backup.rs` 的 `get_database_info` / `backup_database` / `restore_database` 对外行为、错误文案与现有测试不变；命令层只做参数与 `AppHandle` 适配；
- [x] 将「校验 → 安全副本 → 替换 → 重放迁移 → 索引对账 → 恢复索引」封装为可复用函数，供本地恢复与云端恢复共用；
- [x] 测试：原有备份 / 恢复测试全部迁移或保持通过；新增共享函数测试覆盖无效文件、回滚与旧库迁移补齐。

**完成标准：** 本地备份恢复回归测试全绿；云端恢复无需复制一套替换逻辑。

#### T3 配置、凭据、设备身份与基础状态（1.0 人日）

- [x] 实现 `cloud_backup/config.rs`：单配置读取 / 新建 / 更新 / 删除；字段校验（`provider`、`label`、`endpoint`、`remote_path`、`interval_minutes`、`retention_count`、`retention_days`、`timeout_ms`、`include_rag_index`、`allow_insecure_http`）；S3 返回 `UNSUPPORTED_PROVIDER`；`encryption_mode` 固定 `age_passphrase`；
- [x] 实现地址与路径校验：WebDAV 仅接受 `http(s)`、禁止 URL 内嵌账号密码；Folder 必须为已存在目录且不得为数据库文件 / 数据库所在目录；`remote_path` 去空白、折叠多余斜杠、拒绝 `..`、反斜杠、绝对路径与控制字符；
- [x] 复用 `CredentialStore` 实现密码 / 口令读写；键名 `kgn:cloud-backup:<configId>:password` / `:passphrase`；口令至少 12 位；错误映射为 `CREDENTIAL_*` / `PASSPHRASE_*` 文案，避免沿用 API Key 提示；
- [x] 实现设备身份：首次启用生成 `cloud_backup.device_id`（UUID），`cloud_backup.device_label` 默认主机名、可修改；删除配置保留设备身份；
- [x] 实现启用规则：WebDAV `enabled=1` 要求 `password_ref`；自动备份要求 `passphrase_ref`；Folder 不要求远端密码；清除口令 / 密码同步关闭自动备份；`save_cloud_backup_config` 不接收密码 / 口令；
- [x] 实现基础状态读取：配置 + `has_password` / `has_passphrase`、状态行、下次运行时间、最近错误与凭据缺失状态；不返回凭据引用名或明文；
- [x] 测试：校验边界、单配置限制、S3 拒绝、路径穿越、数据库目录拒绝、凭据读写 / 清除 / 故障注入、删除配置级联与凭据清理、数据库与错误信息不含测试密码与口令。

**完成标准：** 无网络即可完成配置保存、凭据设置、启用 / 暂停、删除；所有敏感值只存在于系统凭据与内存；测试覆盖说明书的配置约束。

**阶段验收（P1）：** 迁移 `004` 可重复重放，旧库升级成功；配置 / 凭据 / 设备身份命令可用；本地备份恢复测试无回归；无明文密钥进入数据库、快照或错误信息。

---

### 阶段 P2 · 快照、加密与远端存储（2.75 人日）

#### T4 快照生成、数据范围与内容指纹（0.75 人日）

- [x] 实现 `cloud_backup/snapshot.rs`：单飞锁内用 `VACUUM INTO` 在应用缓存目录生成临时快照；打开副本执行 `PRAGMA quick_check` 与必要业务表校验；
- [x] 按 5.4 裁剪：默认删除 `rag_chunks` / `rag_index_builds` / `rag_dirty_sources` / `rag_index_status` 并清空 `embedding.active_profile_id`；始终删除 `cloud_backup_runs` / `cloud_backup_snapshots` / `cloud_backup_status`；`cloud_backup_configs.enabled=0`；清除 `cloud_backup.device_id` / `device_label`；
- [x] `include_rag_index=true` 时保留四张 RAG 表，仍排除云端本地运行表与设备设置；`VACUUM` 回收空间后再次校验文件头、`quick_check` 与必要业务表；
- [x] 计算业务内容指纹：对 4.2 / 5.4 指定表按主键升序逐行哈希（表名、列名、类型标记、NULL 标记、带长度前缀的值），不依赖文件字节；测试同内容稳定、任一业务 / 配置变化敏感；
- [x] 生成快照元数据：id、file、size、sha256（密文，加密后写入）、content_fingerprint、created_at、app_version、schema_version、device_id / device_label、counts、encryption；空库允许并提示；>100 MB 返回体积提示字段；
- [x] 所有失败 / 取消路径清理临时文件；指纹未变化且非强制时记录 `skipped`，不上传；
- [x] 测试：快照可打开、`quick_check`、业务表数量一致；默认无 RAG 表与本地运行表；设备字段与 `enabled` 被清理；`embedding.active_profile_id` 清空；指纹稳定性与敏感性；空库；临时文件清理；`include_rag_index` 两个分支。

**完成标准：** 快照内容与数据范围完全符合 5.4；指纹相同跳过、变化上传；失败不留临时文件。

#### T5 压缩与 age 口令加密 / 解密（0.5 人日）

- [x] 实现 `cloud_backup/crypto.rs`：gzip 流式压缩 → `age` 口令加密 → `.db.age`；加密完成后计算密文 SHA-256 并写入 meta；
- [x] 实现流式解密：先校验密文 SHA-256，再解密到临时 `.db`；错误口令 / 认证失败映射 `PASSPHRASE_INVALID`，哈希不一致映射 `SNAPSHOT_CORRUPTED`；不触碰当前数据库；
- [x] 进度回调按读写字节节流；大文件不整文件读入内存；成功 / 失败 / 取消后清理全部临时文件；
- [x] 测试：正确口令回环、错误口令、篡改密文、截断文件、哈希不一致、空文件 / 大文件（可用阈值模拟）、临时文件清理；数据库与日志不出现测试口令。

**完成标准：** 加密快照只能被正确口令解密；任何校验失败都不产生可恢复的临时明文残留。

#### T6 manifest、保留策略与 Folder 适配器（0.75 人日）

- [x] 定义 `RemoteStorage` trait（目录创建、原子写入、流式读取、列表、删除、重命名能力探测、连接测试）与统一错误映射；新增 `MemoryRemoteStorage` 供测试；
- [x] 实现远端布局：`<remote_path>/devices/<device-id>/manifest.json`、`snapshots/kgn-<UTC 时间戳>-<短随机>.db.age` 与 `.meta.json`；文件名校验与路径段安全编码；
- [x] 实现 manifest / meta 序列化与反序列化：format、app、device、updated_at、snapshots 精简索引；meta 完整字段；缺失 / 损坏 manifest 时从 `snapshots/*.meta.json` 重建；损坏条目跳过并提示；
- [x] 实现原子更新：先写 `.tmp`，再重命名 / MOVE 覆盖；不支持原子移动时退化为直接写入并保留上一版 manifest；提供清理超过 24 小时孤立 `.tmp` 的辅助能力（由 T9 启动恢复调用）；
- [x] 实现保留策略纯函数：按 `created_at` 倒序、最新一份永不删除、`retention_days` 内不删、超过保护期且超过份数才删；删除 `.db.age` + `.meta.json`；删除失败不阻断备份；上传失败不执行清理；只作用于当前设备命名空间；
- [x] 实现 Folder 适配器：临时文件 + 重命名 + IO 重试；目录不存在时逐级创建；文件锁重试；测试中文路径、特殊字符、覆盖、目录缺失、锁冲突模拟；
- [x] 测试：manifest 往返 / 重建 / 损坏降级、保留策略边界、Folder 写入 / 读取 / 删除 / 列表、孤立 `.tmp` 清理。

**完成标准：** Folder 适配器可在临时目录完成完整远端生命周期；manifest 损坏可重建；保留策略不误删最新快照。

#### T7 WebDAV 适配器与连接测试（0.75 人日）

- [x] 实现 `cloud_backup/remote/webdav.rs`：`MKCOL`（405 视为已存在）、`PUT`（先 `.tmp` 再 `MOVE`，不支持时直接 PUT）、`GET` 流式下载、`PROPFIND Depth:1` 解析 207、`DELETE`；路径段 percent-encoding；
- [x] 实现 Basic Auth over HTTPS；HTTP 仅 localhost；局域网 HTTP 需 `allow_insecure_http=true` 且界面持续提示；不忽略证书错误；不跟随跨主机重定向；错误信息脱敏（URL、Authorization、密码）；
- [x] 状态码映射：401/403 → `CLOUD_AUTH_FAILED`；404/409 → `CLOUD_PATH_INVALID` / `CLOUD_CONFLICT`；423 → `CLOUD_LOCKED`；429 → `CLOUD_RATE_LIMITED`；5xx → 可重试网络错误；507 → `CLOUD_QUOTA_EXCEEDED`；超时 / DNS / TLS → `CLOUD_TIMEOUT` / `CLOUD_UNREACHABLE`；
- [x] 实现连接测试六步：地址 / 凭据校验 → `PROPFIND` 根 → `MKCOL` 应用 / 设备目录 → 上传随机小文件 → 下载比对 → 删除；返回延迟、可用状态、失败原因；不自动保存草稿；
- [x] 使用 `ScriptedRemoteHttpTransport` / Mock 响应覆盖方法、路径编码、207 XML、401/403/409/423/429/507、超时、重定向拒绝与中文路径；T0 若 `ureq` 无法满足流式 / 自定义方法，按备选方案实现但保持 trait 不变；
- [x] 可选：已用坚果云真实账号手工验证连接与读写（2026-12-18，不作为 CI 依赖）；真实冒烟通过，并修复坚果云 `MOVE` 覆盖返回 409 的兼容性问题；记录见 `docs/T7-坚果云WebDAV手工验收记录-20261218.md`；

**完成标准：** Mock WebDAV 全链路测试通过；真实 WebDAV 手工连接测试成功或记录环境限制。

**阶段验收（P2）：** 手动备份可生成加密快照、meta 与 manifest；Folder E2E 可用；WebDAV Mock 覆盖主要错误与状态码；保留策略与 manifest 重建正确。

---

### 阶段 P3 · 编排、调度与恢复（2.0 人日）

#### T8 备份编排、单飞、事件与运行历史（0.75 人日）

- [x] 实现 `cloud_backup/service.rs`：`run_backup(trigger, force, passphrase?)` 编排「快照 → 加密 → 上传 → manifest → prune」；单飞锁；备份与恢复互斥；重复触发返回 `CLOUD_BUSY`；
- [x] 实现运行记录：开始插入 `cloud_backup_runs(status=running)`，结束更新 `succeeded / failed / skipped / cancelled`；更新 `cloud_backup_status`（`last_attempt_at`、`last_success_at`、`last_fingerprint`、`last_error`、`next_run_at`、`retry_count`）；运行历史保留最近 50 条；
- [x] 实现 `cloud-backup://progress` / `finished` / `status` 事件，按阶段与字节进度节流；事件不携带笔记正文、口令或密码；
- [x] 实现取消：阶段边界检查取消标记，当前 HTTP 请求完成后停止；取消返回 `cancelled` 并清理临时文件；已上传成功的快照不因后续清理取消而回滚；
- [x] 实现跳过：指纹未变化且 `force=false` 记录 `skipped`，不加密不上传；强制备份绕过；
- [x] 实现失败语义：上传失败保留旧 manifest；清理失败只记录错误；成功后才执行保留策略；失败不改变 `last_success_at`；
- [x] 测试：成功 / 跳过 / 强制 / 失败 / 取消；重复触发 `CLOUD_BUSY`；运行历史与状态字段；事件负载字段；临时文件清理；不泄露测试密钥。

**完成标准：** 手动备份命令可完整跑通 Folder；状态、历史与事件与说明书一致。

#### T9 调度器、重试与启动恢复（0.5 人日）

- [x] 实现 `cloud_backup/scheduler.rs`：独立后台线程；启动后延迟 60 秒首次检查，运行期间每 60 秒检查；`next_run_at = last_success_at + interval_minutes`，从未成功取当前时间 + 启动延迟；应用退出停止线程；
- [x] 自动备份条件：`enabled=1`、WebDAV `password_ref` 可用、`passphrase_ref` 非空；缺少口令时暂停自动备份并发出 `status` 事件，绝不静默失败；
- [x] 实现重试：423 / 429 / 5xx / 超时 / DNS / TLS 可重试，按 1 / 5 / 15 分钟退避最多 3 次；401 / 403 / 404 / 409 / 507 / 加密失败不自动重试；成功重置 `retry_count`；手动备份不阻塞等待退避；
- [x] 实现启动恢复：把 `running` 运行记录标记为失败 / 中断并写入脱敏原因；清理本地临时文件；清理远端超过 24 小时的孤立 `.tmp`；重新计算 `next_run_at`；不自动开始备份或恢复；本地恢复后若云端配置启用但凭据缺失则暂停并提示；
- [x] 实现时钟注入（`Clock` trait）与纯函数 `compute_next_run_at` / `retry_delay`，测试不依赖真实等待；
- [x] 测试：启动延迟、到期检查、无变化跳过、重试计数与下次时间、凭据缺失暂停、应用重启后状态、时钟边界。

**完成标准：** 自动备份在 Mock 时钟下按计划触发；重启后调度恢复；无口令时不自动上传。

#### T10 云端恢复编排与回滚（0.75 人日）

- [x] 实现 `cloud_backup/restore.rs`：预检查（快照存在、`schema_version` 不高于当前 `MIGRATIONS.len()`、其他设备警告标记、备份 / 恢复互斥、口令可用）；前端保存草稿由 T11 负责；
- [x] 下载 `.db.age` 到临时文件，边写边算 SHA-256；与 `meta.sha256` 比对；不一致返回 `SNAPSHOT_CORRUPTED`，不触碰当前数据库；
- [x] 校验 SHA-256 后解密到临时 `.db`；校验 SQLite 文件头、`quick_check`、必要业务表；复用 T2 的共享恢复管线创建安全副本、暂停 `IndexService`、替换数据库、重放迁移、索引对账、恢复索引服务；失败按 §13.3 回滚并恢复索引服务；
- [x] 恢复成功后处理状态：`cloud_backup_configs.enabled=0`；清除并重新生成 `cloud_backup.device_id`、重置 `device_label`；保留配置元数据；凭据按本机 keyring 重新判定 `has_password` / `has_passphrase`；返回源快照、来源设备、安全副本、恢复时间与数据库信息；
- [x] 恢复其他设备快照返回设备警告信息；恢复更高 schema 拒绝；旧 schema（001–003）恢复后由迁移补齐 `004` 表；恢复后 RAG 索引由现有服务重建 / 对账；
- [x] 所有临时文件清理；前端可重新加载；本地 `restore_database` 行为不变；
- [x] 测试：成功恢复（含旧库）、哈希不一致、错误口令、损坏文件、迁移失败、索引对账失败、回滚、其他设备、schema 过新、备份中恢复 / 恢复中备份返回 `CLOUD_BUSY`、恢复后配置暂停与设备 ID 重新生成。

**完成标准：** 云端恢复的每个失败分支都不破坏当前数据库；成功恢复后业务数据完整、索引可对账、云端备份保持暂停。

**阶段验收（P3）：** 手动 / 自动备份、跳过、重试、取消、恢复、回滚全链路可用；事件与历史可追踪；索引暂停 / 恢复无竞态。

---

### 阶段 P4 · 前端设置与交互（1.75 人日）

#### T11 云端备份设置面板与交互（1.75 人日）

- [x] 新增 `src/types/cloudBackup.ts`、`src/services/cloudBackup.ts`：全部命令封装（camelCase）、`parseCloudBackupError`、事件订阅 / 取消监听、Folder 目录选择对话框；
- [x] 新增 `src/utils/cloudBackup.ts` 纯函数：状态推导、表单校验（与后端规则一致）、错误码 → 文案 / 操作、字节 / 时间 / 耗时格式化、阶段文案、确认文案；对应 Vitest 测试；
- [x] 新增 `CloudBackupPanel.vue` 并接入 `SettingsView.vue`「数据与备份」：未配置 / 已配置未启用 / 已启用 / 运行中 / 失败 / 凭据缺失 / 恢复中全部状态；摘要、下次计划、最近成功 / 错误、快照数、操作按钮；事件订阅仅在挂载期间生效，卸载取消；
- [x] 新增配置弹窗：WebDAV / Folder 字段切换、Folder 目录选择、密码「已设置 / 更换 / 清除」、口令二次确认与记住开关（默认关闭）、间隔 / 保留 / 超时、`include_rag_index` 高级开关与风险提示、局域网 HTTP 风险确认；测试连接（草稿 + 临时密码，不保存）；保存 / 启用确认；
- [x] 新增快照列表弹窗：按设备分组、时间 / 大小 / 版本 / 数据量、空状态、刷新、删除确认、其他设备警告、恢复入口；
- [x] 新增恢复流程：确认文案、口令输入（未记住时）、恢复前 `notes.flushSave()`、进度（下载 → 校验 → 解密 → 恢复 → 重建索引）、禁止重复恢复与编辑、成功提示并重新加载；失败显示脱敏错误与重试；
- [x] `finished` 后重新拉取状态与配置；按钮忙碌态与禁用态；深浅色 / 窄窗口 / 键盘 / Esc 关闭；复用 `BaseModal` / `ConfirmDialog` / `AppIcon` / 主题令牌；
- [x] 文案采用说明书 §16.3；不显示完整 Authorization、密码、口令或带凭据 URL；不引入全局 store 或路由变更；
- [x] 测试：纯函数（状态、校验、错误映射、格式化、确认文案）与服务参数映射；可选组件测试沿用 `web-node` 渲染器；`npm run build` 通过。

**完成标准：** 设置页可完成「配置 → 测试 → 立即备份 → 查看快照 → 恢复 → 暂停 / 删除」完整操作；所有状态与错误有中文提示；深色 / 窄窗口无布局破坏；无密钥回显。

**阶段验收（P4）：** 前端与后端联调完成；Folder E2E 从 UI 可操作；无密钥回显。

---

### 阶段 P5 · 测试、文档与交付（0.75 人日）

#### T12 集成测试、文档与验收（0.75 人日）

- [x] 跑通 `cd src-tauri && cargo test`、`npm run test:unit`、`npm run build`，确保原有测试全部通过；
- [x] 按 9.2 手工验收清单逐项执行；Folder 必测，WebDAV 可选真实账号；记录截图 / 结果 / 环境；
- [x] 编写 `docs/云端备份使用说明.md`（或在 `docs/用户手册.md` 增加章节）：配置、口令、备份、恢复、保留、隐私与限制；更新 `README.md` 与 `task.md` 进度（或按仓库约定归档）；
- [x] 产出 `docs/T12-云端备份验收记录.md`：测试矩阵结果、与说明书差异（A4 补充、错误码、命令微调）、已知限制（WebDAV 各家差异、无托盘、恢复后需重新启用）；
- [x] 打包冒烟：`npm run tauri build` 或至少 `cargo build --release` + 前端构建；检查新增依赖对安装包体积 / 启动时间 / keyring 权限的影响；确认未配置时无网络请求；
- [x] 扫描数据库、快照、manifest、meta、日志与测试输出，确认无测试密码 / 口令 / API Key；检查错误详情复制内容已脱敏；
- [x] 整理未完成项与后续版本建议（S3、恢复密钥、托盘、OAuth、manifest 加密）。

**完成标准：** 所有自动化与手工验收通过；无高优先级缺陷；文档与交付物齐备；云端备份默认关闭且不影响本地功能。

**阶段验收（P5）：** 全量验证通过；验收记录与差异记录归档；后续版本建议明确。

---

## 九、测试与验收

### 9.1 自动化测试清单

| 层级 | 测试点 | 关键断言 |
| --- | --- | --- |
| 迁移 | 新库初始化、重复重放、旧库升级、约束 | `004` 表 / 索引存在且不重复；旧数据不丢；孤儿引用被拒；删除配置级联清理状态 / 运行 / 快照；`current_schema_version() == 4` |
| 配置校验 | 单配置、字段边界、地址 / 路径 | 第二个新建被拒；S3 返回 `UNSUPPORTED_PROVIDER`；`..` / 反斜杠 / 控制字符 / 数据库目录被拒；间隔、份数、天数、超时边界 |
| 凭据 | 设置 / 清除 / 删除 / 故障注入 | 仅系统凭据存储；清除口令关闭自动备份；错误信息不含密码 / 口令；数据库与快照文件扫描不到测试密钥 |
| 快照 | 一致性、数据范围、指纹 | `VACUUM INTO` 后可打开、`quick_check` 通过；默认无 RAG 表与 `cloud_backup_*` 本地表；设备字段与 `enabled` 被清理；空库可备份；指纹同内容稳定、业务变化敏感；临时文件清理 |
| 加密 | 回环、错误口令、篡改、哈希 | 正确口令可解密；错误口令失败；篡改密文失败；SHA-256 不一致拒绝；不残留临时明文 |
| manifest | 序列化 / 反序列化、重建、损坏降级 | manifest / meta 字段完整；缺失从 meta 重建；损坏条目跳过；旧字段缺失不崩溃 |
| 保留策略 | 份数、保护天数、失败处理 | 最新一份永不删除；保护期内不删；超限删除 `.db.age` + `.meta.json`；删除失败不阻断备份；上传失败不清理；只作用于当前设备 |
| Folder | 原子写入、目录、锁重试 | 临时文件 + 重命名；目录不存在时创建；中文路径 / 特殊字符；锁冲突重试；列表 / 删除 / 连接测试 |
| WebDAV | 方法、路径编码、状态映射 | `MKCOL` 405 视为成功；PUT → MOVE 与退化直接 PUT；`PROPFIND` 207 解析；401/403/409/423/429/507 映射；超时；禁止跨主机重定向；Basic Auth 脱敏 |
| 编排 | 单飞、跳过、强制、取消、失败 | 重复触发 `CLOUD_BUSY`；指纹不变记录 `skipped`；强制备份上传；取消在阶段边界生效；上传失败保留旧 manifest；事件负载完整且无正文 / 密钥 |
| 调度 | 启动延迟、到期、重试、重启 | Mock 时钟下 60 秒延迟与 tick；退避 1 / 5 / 15 分钟最多 3 次；成功后重置；凭据缺失暂停；重启后 `running` 记录与调度状态恢复 |
| 恢复 | 成功、失败、回滚、并发 | 成功恢复后业务数据与计数一致；哈希错误 / 口令错误 / 损坏 / 迁移失败 / 对账失败均不破坏当前数据库；回滚后索引服务恢复；备份与恢复互斥返回 `CLOUD_BUSY`；旧 schema 升级补齐 `004`；更高 schema 拒绝 |
| 安全 | 密钥扫描、脱敏、权限 | 数据库、备份、manifest、meta、运行历史、日志与错误字符串不出现测试密码 / 口令；Authorization 与 URL 凭据脱敏；未配置时零云端请求 |
| 前端 | `cloudBackup.ts` 纯函数与服务 | 状态推导、表单校验、错误码映射、格式化、阶段文案、确认文案；命令参数 camelCase 映射；事件订阅取消 |
| 可选真实 WebDAV | 坚果云 / Nextcloud 手工冒烟 | 连接测试成功、上传 / 下载 / 删除与中文路径正常；不作为 CI 依赖 |

**测试替身约定：** 自动化测试统一使用 `MemoryCredentialStore`（已有）、`MemoryRemoteStorage`、`ScriptedRemoteHttpTransport`、临时目录（`TempDir`）与可注入 `MockClock`；不依赖真实网络、真实云服务或固定耗时等待。所有 HTTP 请求记录需可断言方法、路径、头与脱敏后的 Debug 输出。

### 9.2 手工验收清单

| 序号 | 操作 | 预期 |
| --- | --- | --- |
| 1 | 配置坚果云或 Nextcloud WebDAV，测试连接成功 | 返回延迟与可用状态；密码不回显；草稿不自动保存；错误时提示脱敏 |
| 2 | 执行手动备份 | 远端出现 `.db.age`、`.meta.json` 与 `manifest.json`；界面显示进度与成功结果 |
| 3 | 检查默认快照内容与体积 | 不包含 RAG 派生表、云端运行表与设备设置；`enabled=0`；体积明显小于完整数据库（含索引时） |
| 4 | 修改笔记后等待自动备份；不修改时再次触发 | 修改后上传新快照；无变化时记录 `skipped`，远端无新文件 |
| 5 | 在另一台机器或全新安装上恢复快照 | 课程、知识点、笔记、标签与关联数量一致；恢复前生成安全副本；前端重新加载 |
| 6 | 恢复后检查索引与云端备份状态 | RAG 索引可重建 / 对账；云端备份保持暂停；设备 ID 已重新生成；需重新确认配置后启用 |
| 7 | 错误口令、损坏文件、401、超时、507 配额不足 | 均不修改本地数据；显示对应中文错误与建议操作；临时文件已清理 |
| 8 | 删除旧快照 | manifest 与远端文件一致；最新快照仍可恢复；删除最新一份有明确确认 |
| 9 | 应用重启后检查调度 | 调度恢复；不重复上传未变化数据；运行中的旧任务被标记为中断 / 失败 |
| 10 | 扫描数据库、备份文件、manifest、日志与错误详情 | 不出现密码、口令或 API Key；错误详情复制内容同样脱敏 |
| 11 | 中文路径、特殊字符、空库与较大数据库 | 快照 / 上传 / 列表 / 删除 / 恢复均正常；>100 MB 有体积提示；空库有提示但仍可备份 |
| 12 | 备份期间编辑笔记、构建索引 | 不出现数据库损坏、索引状态错乱或界面卡死；`VACUUM INTO` 短时等待后可完成 |

> 注：序号 1–2、7 的 WebDAV 部分可用 Folder 适配器替代完成离线闭环，真实 WebDAV 作为可选在线冒烟；其余条目在 Folder 与 Mock WebDAV 下必须全部通过。

### 9.3 验证命令

```bash
cd src-tauri && cargo test
cargo check --all-targets
npm run test:unit
npm run build
```

打包验证按 T12 执行（`npm run tauri build` 或等价 release 构建）；真实 WebDAV 冒烟需准备测试账号后单独执行，不作为默认 CI 依赖。

### 9.4 安全与性能观测

- 快照、压缩、加密、下载与解密全程流式，内存占用不随数据库体积线性增长；上传 / 下载 / 加密进度按节流发送；
- 快照生成与替换沿用现有 `busy_timeout = 5000` 与 IO 重试；`VACUUM INTO` 不持有长事务，不阻塞正常编辑；
- 单次备份 / 恢复任务运行历史保留 50 条；事件不携带正文；错误与日志脱敏；
- 记录本机首次启用、一次 10 MB 级数据库快照 / 加密 / Folder 上传耗时与数据库锁等待表现，供后续优化参考（不作为脆弱 CI 阈值）；
- 安全扫描测试作为默认 `cargo test` 的一部分：构造带测试密码 / 口令的配置，完成备份与恢复后扫描数据库字节、快照字节、meta / manifest JSON 与错误字符串，确认无敏感明文。

### 9.5 与说明书草案差异记录

T12 需在验收记录中登记实际落地与说明书草案的差异，至少包括：

- A4 的数据结构补充（`allow_insecure_http`、`retry_count`、`trigger='retry'`、`schema_version` 定义、`embedding_profiles` 纳入与 `embedding.active_profile_id` 清空）；
- 新增 `delete_cloud_backup_config` 命令与命令参数的具体命名；
- 单配置命令层约束；
- 重试由调度器按 `next_run_at` 执行、手动备份不阻塞等待的语义；
- 实际采用的依赖（`age` / `flate2` / XML 解析器）与传输抽象；
- 如确认，更新 `docs/云端备份说明书.md` 的版本与变更记录，或由后续任务归档。

---

## 十、交付物清单

| 类型 | 路径（建议） | 说明 |
| --- | --- | --- |
| 迁移 | `src-tauri/migrations/004_cloud_backup.sql` | 四张表、约束、索引；加入 `MIGRATIONS` |
| 后端核心 | `src-tauri/src/cloud_backup/`（`mod.rs`、`config.rs`、`snapshot.rs`、`crypto.rs`、`manifest.rs`、`remote/`、`service.rs`、`scheduler.rs`、`restore.rs`、`errors.rs`） | 核心逻辑与测试；可按实现调整拆分 |
| 后端模型 | `src-tauri/src/models/cloud_backup.rs` | serde 结构 |
| 后端命令 | `src-tauri/src/commands/cloud_backup.rs` | 薄命令层、参数映射、错误格式化 |
| 公共管线 | `src-tauri/src/backup/mod.rs`（或等价模块） | 从 `commands/backup.rs` 抽取的共享校验 / 恢复管线 |
| 现有后端修改 | `db/mod.rs`、`lib.rs`、`commands/backup.rs`、`commands/mod.rs`、`rag/credentials.rs`（如需通用化错误文案） | 迁移注册、托管状态、命令注册、共享管线接线 |
| 依赖 | `src-tauri/Cargo.toml`、`src-tauri/Cargo.lock` | `age`、`flate2`、XML 解析器、测试临时目录等，T0 锁定 |
| 前端类型 / 服务 | `src/types/cloudBackup.ts`、`src/services/cloudBackup.ts` | 命令封装、错误解析、事件监听、目录选择 |
| 前端界面 | `src/components/settings/CloudBackupPanel.vue`、`CloudBackupConfigDialog.vue`、`CloudBackupSnapshotDialog.vue`（及必要恢复弹窗）、`src/views/SettingsView.vue` | 「数据与备份」中的云端备份卡片与弹窗 |
| 前端工具与测试 | `src/utils/cloudBackup.ts`、`src/utils/__tests__/cloudBackup.test.ts`、`src/services/__tests__/cloudBackup.test.ts`（可选组件测试） | 纯函数与命令映射测试 |
| 文档 | `docs/T0-云端备份依赖与方案验证记录.md`、`docs/云端备份使用说明.md`、`docs/T12-云端备份验收记录.md`、`README.md`、`task.md`（进度归档） | T0 / T12 产出与用户说明 |
| 验收物 | 手工验收截图 / 结果、测试矩阵记录、与说明书差异说明 | 按 T12 归档 |

---

## 十一、排期参考

| 天 | 任务 | 里程碑产出 |
| --- | --- | --- |
| 第 1 天 | T0 + T1 | 依赖与方案验证完成；迁移 `004` 与模型测试通过 |
| 第 2 天 | T2 + T3 | 公共恢复管线抽取完成；配置 / 凭据 / 设备身份命令可用 |
| 第 3 天 | T4 + T5 | 快照裁剪 / 指纹与 gzip + age 加解密测试通过 |
| 第 4 天 | T6 + T7 | Folder 适配器、manifest / 保留策略与 WebDAV Mock 测试通过 |
| 第 5 天 | T8 | 手动备份编排、单飞、事件与运行历史通过 |
| 第 6 天 | T9 + T10 | 调度 / 重试 / 启动恢复与云端恢复 / 回滚通过 |
| 第 7–8 天 | T11 | 设置页面板、配置弹窗、快照列表、恢复流程完成并通过构建 |
| 第 9–10 天 | T12 + 缓冲 | 全量验收、文档、打包冒烟与差异归档；缓冲依赖 / 平台问题 |

**关键依赖：** T0 完成后 T4–T7 的加密 / 传输实现才能定稿；T1 完成后 T3–T10 可推进；T2 完成后 T10 才能复用恢复管线；T4 / T5 / T6 / T7 完成后 T8 才能闭环；T8–T10 完成后 T11 才能完整联调（前端类型 / 纯函数可在 T3 契约定稿后先行）；T12 依赖全部任务。

---

## 十二、风险与待确认事项

| 风险 / 事项 | 影响 | 对策 |
| --- | --- | --- |
| WebDAV 各家实现差异（Digest-only、`MOVE` 不支持、PROPFIND XML 命名空间差异） | 连接 / 上传 / 列表失败 | `RemoteStorage` 抽象 + 能力降级 + Mock 响应测试；优先验证坚果云与 Nextcloud；Digest-only 提示改用 Folder |
| `age` / `flate2` 在 Windows MSVC + Rust 2024 下的编译或流式兼容性 | 阻塞 T5 | T0 时间盒验证；备选 Argon2id + AES-256-GCM，保持 `SnapshotCipher` 接口不变 |
| `ureq 3.6` 自定义方法 / 流式读写 / 重定向限制 | 阻塞 T7 | T0 验证；扩展现有传输或新增独立 `RemoteHttpTransport`；不修改现有云端嵌入行为 |
| keyring 在 Windows 凭据管理器的权限、清理与迁移 | 凭据缺失或残留 | 复用现有 `SystemCredentialStore` 与故障注入；删除配置同步清理；验收扫描凭据服务 |
| 大数据库快照 / 加密内存占用与耗时 | 卡顿或内存峰值 | 全流程流式；临时文件放缓存目录；>100 MB 界面提示；进度节流；记录实测 |
| `VACUUM INTO` 与自动保存 / 索引构建抢 SQLite 锁 | 写入等待或失败 | 沿用 `busy_timeout` 与重试；不持有长事务；备份期间允许编辑；测试并发保存 |
| Folder 同步客户端锁定文件 | 写入 / 重命名失败 | 临时文件 + 重命名 + 重试；记录 IOException 映射；文档说明依赖同步客户端 |
| 恢复与索引构建 / 云端备份并发 | 数据错乱或文件占用 | 单飞互斥；复用 `quiesce_for_restore` / `resume_after_restore`；测试并发与回滚 |
| 密钥进入数据库、快照、日志或错误信息 | 隐私泄露 | 系统凭据 + 错误脱敏 + 测试密钥扫描；前端不持久化口令 |
| 说明书开放问题与实现偏差 | 返工或验收争议 | A1–A9 固化默认值；T12 登记差异并按需更新说明书 |
| 范围蔓延到 S3 / OAuth / 同步 / 恢复密钥 | 工期失控 | 严格按 2.2 不包含项执行；作为后续版本独立任务 |
| 测试依赖真实时钟 / 网络 / 云账号导致不稳定 | CI 不稳定 | Mock 时钟、Mock 传输、临时目录；真实 WebDAV 仅作可选冒烟 |
| 抽取公共恢复管线破坏本地备份恢复 | 回归缺陷 | T2 保持命令行为与测试不变；云端恢复与本地恢复共用测试覆盖 |

**开工前建议确认（未确认按默认执行）：**

1. A1 提供方范围是否接受「WebDAV + Folder；S3 仅预留」？（推荐）
2. A2 是否接受第一期单配置 + 只读多设备发现 / 恢复？（推荐）
3. A3 是否接受「口令默认不记住；自动备份必须记住口令」？（推荐，更安全）
4. A4 的结构补充（`allow_insecure_http`、`retry_count`、`trigger='retry'`、`schema_version` 定义、`embedding_profiles` 纳入）是否接受？（推荐）
5. A6 重试语义（调度器按 1 / 5 / 15 分钟退避，手动备份不阻塞）是否接受？（推荐）
6. A7 `include_rag_index` 放在高级区并提供二次确认，还是第一期完全隐藏？（推荐前者，需保留用户显式选择能力）
7. 是否需要在第一期提供真实 WebDAV 在线验收（需要测试账号 / 应用专用密码）？未提供时按 Folder + Mock 完成验收并在记录中注明。

---

## 附录 A：说明书章节与任务映射

| 说明书章节 | 主要内容 | 对应任务 |
| --- | --- | --- |
| §5 总体架构、§6.1 形态 A | 分层架构、单设备快照范围 | T0、T8、T11、T12 |
| §7 设置项定义 | 配置字段、设备身份、凭据字段 | T1、T3、T11 |
| §8.1 WebDAV、§8.2 Folder | 适配器、安全与连接测试 | T6、T7 |
| §9 快照与数据范围 | 快照流程、裁剪、元数据、指纹、空库 / 超大库 | T4 |
| §10 加密与凭据 | 威胁模型、age、口令规则、凭据、传输安全、元数据暴露 | T0、T3、T5、T7 |
| §11 远端目录与 manifest | 目录结构、manifest、原子更新、多设备列表、保留 | T6、T7 |
| §12 调度与可靠性 | 触发、调度规则、单飞、失败重试、事件、运行历史 | T8、T9 |
| §13 恢复流程 | 恢复前检查、步骤、失败回滚、恢复后状态、与本地恢复关系 | T2、T10 |
| §14 数据模型 | 迁移 `004` 四张表与索引 | T1 |
| §15 后端接口契约 | 命令、参数、事件、前端类型 | T1、T3、T8、T10 |
| §16 前端交互与文案 | 设置页状态、快照列表、确认文案、进度错误、界面约定 | T11 |
| §17 默认配置与推荐组合 | 首次 / 日常 / 隐私 / 演示默认值 | T3、T11 |
| §18 测试与验收 | 自动化测试、手工清单、测试矩阵 | T12 及所有任务测试项 |
| §19 实施阶段 | P0–P5 阶段划分 | 本任务书阶段总览与 WBS |
| §20 风险与开放问题 | 风险对策、开放问题 | 2.3 默认假设、第十二章 |
| §21 错误码 | 错误码与用户提示 | 6.3、9.1 |
