# Pinkbin V2 修复前复现证据

> 状态：持续补充。本文只记录已经实际取得的证据，未执行或当前无法捕获的 GUI 步骤不标记为已复现。

## 基线身份

- 起始 commit：`a4564bbcdb16c4a725b4afec8cd48c4d45963b7d`
- 当前修复分支：`codex/fix-functional-gaps`
- 基线可执行文件：`C:\Users\Administrator\Documents\磁盘清理\target\release\pinkbin.exe`
- 基线 SHA-256：`F7FC34C93404C68CDBF741E97F9ED3F6FF6B525CD3AD7DC40554DA41190A7F45`
- 基线 PID：`77584`
- 已安装 0.1.2：`C:\Users\Administrator\AppData\Local\Pinkbin\pinkbin.exe`
- 已安装版 SHA-256：`F336595ADECD960F7F411ACF5663E7C8292DF9411F63D2AE43FCF13DD1E91238`
- 结论：两个 exe 不同，后续每次 Windows E2E 必须重新记录绝对路径、SHA-256 和 PID。

## 当前复现环境限制

- 对基线 Tauri 窗口连续两次请求 Windows Graphics Capture，均失败：`SetIsBorderRequired failed: 不支持此接口 (0x80004002)`。
- 因此本文当前不声称已获得新的 GUI 截图。现有 `artifacts/test-report.md` 中的历史 E2E 只证明当时已测路径，不代表本轮验收。

## BUG-01：只有根目录列表，无子目录导航和文件行

- 期望：扫描固定三级夹具后，可双击目录进入、面包屑返回，并在当前目录分页查看文件。
- 实际（源码证据）：`App.tsx` 只调用 `listDirectories`；`DirectoryTable.tsx` 只渲染目录且没有双击进入、返回上级或面包屑行为。
- 根因候选：V2 后端 `ScanIndex` 仅索引目录，扫描时 `keep_files_per_dir: Some(0)`；前端没有 `current_path` 和统一 entry 数据契约。
- 修复前失败测试：待阶段 1 TDD 补入。

## BUG-02：搜索总数被 500 条页限制截断

- 期望：`total` 是当前目录匹配项总数，与页大小无关。
- 实际：历史真实 `F:\` 搜索返回 500 行；`App.tsx` 在搜索时把 `rows.length` 当作总数，后端又将 limit 硬限制为 500。
- 根因：页结果与总数契约被前端规避，搜索还丢失当前父路径。

## BUG-03：目录修改时间恒为未知

- 期望：当前页中可读项返回真实 `modified_time`。
- 实际：`DirectorySummary::from_node` 固定设置 `modified_time: None`，UI 因此显示“未知”。

## BUG-04：AI 不是按目录隔离的多轮对话

- 期望：每个目录独立历史，追问追加，请求携带最近上下文，切换目录和迟到请求不串线，应用重启后保留。
- 实际（源码证据）：`App.tsx` 只保留一个 `advice`；`Inspector.tsx` 的输入草稿直接渲染成 user 气泡，新回复覆盖旧回复；没有 request id/path/evidence hash 校验和持久化。

## BUG-05：发给 AI 的目录证据是空壳

- 期望：后端基于真实文件系统重建、脱敏和校验 `DirectoryEvidence`。
- 实际：`App.tsx` 硬编码发送 `sample_paths: []` 和 `neighbors: []`，大小等字段由前端组装。

## BUG-06：连接测试把非结构化文本当作成功

- 期望：连接测试必须校验最小 Schema，区分 transport/auth/endpoint/model/timeout/rate-limit/parse；纯文本只是不完全成功。
- 实际：Tauri `test_advisor` 对 `advise_with_options(...).map(|_| ())`；advisor 解析器把无法解析的任意文本降级成 `AdvisorResponse`，导致假阳性。

## BUG-07：风险几乎全部“待确认”，AI 结果不回写

- 期望：保护策略 > 已验证 scaffold > 本地规则 > AI > unknown，列表显示来源并按 evidence hash 失效。
- 实际：`DirectoryTable.tsx` 只根据 `is_protected` 和 `scaffold_id` 生成三态标签；AI 回复没有按 path 缓存或更新列表。

## BUG-08：预计释放容量由硬编码比例猜测

- 期望：无证据时为 null；底栏只统计实际预览路径的重新测量值。
- 实际：`Inspector.tsx` 使用 `selected.size * 0.7` 或 `selected.size * 0.28`。

## BUG-09：AI 可把未知整目录送入清理预览

- 期望：AI 仅能给候选，不能成为 `CleanupBasis`；未知整目录不可一键加入。
- 实际：`App.tsx` 在 `safe_to_delete` 为 true 时直接选中 `selected.path` 并生成整目录预览。

## BUG-10：清理历史与恢复能力未接入产品

- 期望：独立历史页显示 operation；quarantine 可跨重启通过 operation/item 恢复；recycle 只声明“去回收站恢复”。
- 实际：executor 虽有 `restore_quarantine`，Tauri 没有注册历史/恢复命令，UI 只在结果弹窗打开回收站。

## BUG-11：内外部目录拖拽未实现

- 期望：内部目录行可拖入 AI；Explorer 单目录 drop 可建立轻量证据，错误输入明确拒绝。
- 实际：V2 `DirectoryTable` 没有 draggable/drag handlers，`tauri.conf.json` 设置 `dragDropEnabled: false`。

## 安全边界

- 本轮所有清理测试只允许作用于解析后位于 `%TEMP%\Pinkbin-E2E-*` 下的固定夹具。
- 未执行真实 Recycle，未安装或卸载 MSI/NSIS，未读取或输出 API Key。
- 当前没有 commit、push、PR 或部署。

## BUG-12：右上角窗口按钮点击无效

- 期望：自绘标题栏的最小化、最大化/还原、关闭按钮分别调用对应的 Tauri 窗口命令。
- 实际：三个按钮点击后均无效果。
- 真实证据：用户在运行中的 DiskLens 窗口逐项点击并提供截图；三个动作共用 `windowAction` 路径。
- 最小失败测试：读取 `src-tauri/capabilities/default.json`，断言三个公开窗口命令权限。修复前首先失败于 `core:window:allow-minimize` 缺失。
- 根因：capability 只有 `allow-start-dragging`，没有授权 minimize、toggle-maximize 和 close。
