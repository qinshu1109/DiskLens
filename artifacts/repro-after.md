# DiskLens 0.1.3 修复后验证证据

> 本文区分“自动化通过”“真实 Tauri IPC 通过”“真实 GUI 未通过”和“未授权未执行”。静态源码检查不替代 GUI 验收。

## 运行身份

- 当前 release smoke：`C:\Users\Administrator\Documents\磁盘清理\target\disklens-brand\release\DiskLens.exe`
- SHA-256：`11E550010479E7C104945714108A6561CA6AB4CE7C60AC7016B39359B6E604CB`
- smoke PID：`29052`，窗口标题 `DiskLens · 盘鉴`，运行 5 秒后按路径核对并停止。
- 最新 GUI E2E 尝试：`target\debug\pinkbin.exe`，SHA-256 `C3A6CE0C15B11ED58EC75A7639DCDCC4ADCC8B17F8D39479832AB4E404F231FE`，PID `61540`。

## 固定夹具

`C:\Users\Administrator\AppData\Local\Temp\Pinkbin-E2E-Functional-Gaps`

- 根层：`app/`、`cache/`、`documents/`、`loose-file.txt`
- 三级：`cache/browser/a.cache`、`cache/browser/b.tmp`
- 共 5 个目录、8 个文件、427 bytes。

## BUG-01～03：导航、文件、分页、搜索和 modified time

状态：真实 Tauri IPC 通过；真实 GUI 截图待人工 Gate。

- `scan_path` 返回根层 4 个目录/文件条目。
- `list_entries(cache)` 返回 `browser/` 和 `logs/`。
- `list_entries(cache/browser)` 返回两个真实文件，均有 `modified_time`。
- `query=a.cache, limit=1` 返回 `total=1`，证明 total 与当前页独立。
- Rust 测试覆盖多层索引、当前目录范围、文件分页、排序、路径消失和单项元数据错误。
- 证据：`artifacts/tauri-contract-e2e.json`。

## BUG-04～06：持久多轮聊天、真实证据和严格连接测试

状态：存储与真实 Tauri 连接测试通过；三轮可见 GUI 气泡待人工 Gate。

- 前端 reducer 测试通过草稿分离、三轮追加、目录会话隔离和 stale response 丢弃。
- Tauri 跨进程重启后读取到 3 条持久消息和草稿，随后测试会话已清除。
- `DirectoryEvidence` 返回非空样本、同级 `documents` 和 64 位 hash。
- 真实 Tauri IPC 通过 structured、前置文本、code fence、纯文本、401、404 endpoint、model missing、429、timeout 和 response_format 重试共 10 类。
- 纯文本结果为 `text_fallback/json_parse`，不能产生清理范围。
- 证据：`artifacts/tauri-contract-e2e.json`、`artifacts/ai-compatibility-runtime.json`。

## BUG-07～09：风险回写、真实容量和安全清理范围

状态：Rust/前端自动化通过；风险标签 GUI 截图待人工 Gate。

- Rust 测试验证保护策略 > scaffold > 本地规则 > AI；protected 不可被 AI 降级。
- 前端测试验证结构化 AI 只更新目标 unknown 行，protected 行保持原对象。
- 前端测试验证 AI 候选只接受用户逐项选中的后代相对路径。
- 后端拒绝未知根目录整体计划，允许明确的后代项目；计划变化后被判定 stale。
- `estimated_reclaimable_bytes` 只由已验证 safe item 实测，未使用 70%/28%。
- 真实 Tauri IPC 对 64-byte 临时文件建立预览并执行 Quarantine，处理容量为 64 bytes。

## BUG-10：独立历史与真实恢复

状态：真实 Tauri IPC 跨进程通过；独立历史页面截图待人工 Gate。

- Quarantine 操作写入 version 2 历史。
- 关闭并重新启动 Tauri 后，历史仍存在并标记 `can_auto_restore=true`。
- 通过 operation id/item id 恢复后，`a.cache` 重新出现，历史项目更新为 restored。
- executor 自动化验证旧 Recycle 记录永不标为应用内可恢复。
- 证据：`artifacts/tauri-contract-e2e.json`。

## BUG-11：内部和 Explorer 拖拽

状态：实现及纯逻辑测试通过；真实 GUI 未通过。

- 内部拖拽测试验证 path/name/size 使用既有 Pinkbin MIME。
- Explorer 事件测试验证 DPR 坐标、AI 面板命中和单路径限制。
- 最新真实 GUI 脚本没有绕过原生选择，等待 180 秒后失败；没有进入拖拽步骤。
- 失败证据：`artifacts/windows-e2e-blocker.json`。

## MFT 实盘

- F 盘通过真实 Tauri IPC 扫描三次：9595 ms、6770 ms、6828 ms。
- 三次均为 11,413,886,122 bytes、211,741 files、66 个根层条目。
- 单元测试覆盖跨 run、稀疏 run、512/4096 USA、损坏 trailer、父链、目录环和硬链接确定性归属。
- 证据：`artifacts/mft-readcheck.json`。

## 未通过或未执行

- 原生文件夹对话框：未通过，人工 Gate 超时。
- Explorer 真实拖入：未执行，因为前一步阻塞。
- 1536×960 与 1280×720 完整结果页截图：未执行。
- MSI/NSIS 当前品牌安装、启动、卸载：未执行；独立项目不把 Pinkbin 0.1.2 冒充同产品升级基线。
- 临时 Recycle：未授权未执行。
- 四张指定 UI 截图：未生成。
- GitHub 发布：已获用户授权，提交与推送结果以最终交付回复为准。

## BUG-12：窗口按钮权限

状态：配置契约与 release 构建通过；真实鼠标点击待用户确认。

- 增加关闭、最小化、切换最大化三个 Tauri capability 权限。
- 修复前回归测试按预期失败，修复后纳入前端 26/26 通过。
- 新产物：`C:\Users\Administrator\Documents\磁盘清理\target\disklens-brand\release\DiskLens.exe`。
- SHA-256：`11E550010479E7C104945714108A6561CA6AB4CE7C60AC7016B39359B6E604CB`；启动 smoke PID `29052`，窗口标题 `DiskLens · 盘鉴`。
