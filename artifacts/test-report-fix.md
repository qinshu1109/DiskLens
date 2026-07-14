# DiskLens 0.1.3 修复测试报告

日期：2026-07-15

起始 commit：`a4564bbcdb16c4a725b4afec8cd48c4d45963b7d`

分支：`codex/fix-functional-gaps`
状态：代码与非系统变更测试已通过；窗口按钮权限具备失败/修复回归测试。完整 DoD 仍被人工 GUI、安装生命周期和临时 Recycle 阻塞。

## 自动化结果

| 命令 | 结果 |
|---|---|
| `cargo fmt --all -- --check` | 退出码 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 退出码 0 |
| `cargo test --workspace` | 100 passed，0 failed |
| `pnpm -C apps/desktop test` | 26 passed，0 failed |
| `pnpm -C apps/desktop typecheck` | 退出码 0 |
| `pnpm -C apps/desktop lint` | 退出码 0 |
| `pnpm -C apps/desktop build` | 退出码 0 |
| `pnpm -C apps/desktop tauri build --no-bundle` | 退出码 0，生成 DiskLens release EXE |

Rust 测试分布：desktop 33、advisor 11、executor 6、scaffold 8、scanner 18、steam-inspector 24，共 100。

## 真实 Tauri IPC

### 固定夹具

- 根层 4 个 entry。
- 三级目录可枚举，`cache/browser` 返回 2 个真实文件。
- 文件 `modified_time` 非空，当前目录搜索 total 正确。
- DirectoryEvidence 样本和 neighbors 非空。
- 聊天 3 条消息和草稿跨进程重启保留。
- Quarantine 操作和历史跨进程保留，按 operation/item 恢复后源文件重新出现。

证据：`artifacts/tauri-contract-e2e.json`、`artifacts/tauri-contract-runtime.json`。

### AI 兼容

- 10 类响应/错误场景全部符合预期。
- 纯文本没有被标为结构化成功。
- response_format 不支持后只重试一次。

证据：`artifacts/ai-compatibility-runtime.json`、`artifacts/ai-compatibility.md`。

### F 盘 MFT

- 3 次：9595 ms、6770 ms、6828 ms。
- 每次结果一致：11,413,886,122 bytes、211,741 files、66 direct entries。

证据：`artifacts/mft-readcheck.json`。

## release

- release smoke：绝对路径 `C:\Users\Administrator\Documents\磁盘清理\target\disklens-brand\release\DiskLens.exe`。
- SHA-256：`11E550010479E7C104945714108A6561CA6AB4CE7C60AC7016B39359B6E604CB`。
- PID `29052`，窗口标题 `DiskLens · 盘鉴`，5 秒 smoke 通过后仅停止该测试 PID。
- `target\release\DiskLens.exe` 的用户运行实例 PID `13936` 未被构建或 smoke 结束。

当前品牌和窗口权限修复后尚未重新生成 MSI/NSIS；旧 Pinkbin 安装包不作为 DiskLens 发布产物，也不上传到新仓库。

## BUG-12：自绘标题栏三个窗口按钮无效

- 修复前失败测试：capability 缺少 `core:window:allow-minimize`，测试以退出码 1 失败。
- 根因：`core:default` 不授权自绘标题栏调用公开的 minimize、toggleMaximize 和 close 命令；前端又丢弃了 Promise 错误。
- 最小修复：加入 `core:window:allow-minimize`、`core:window:allow-toggle-maximize`、`core:window:allow-close`。
- 回归：`windowPermissions.test.ts` 通过，并包含在前端 26/26 测试中；release 构建退出码 0。
- 尚未验证：真实鼠标逐个点击三个按钮，需用户使用新 EXE 手工确认。

## 未通过 / 未执行

| 项目 | 状态 | 原因 |
|---|---|---|
| 原生目录选择 | 失败 | Computer Use `0x80004002`；人工等待 180 秒超时 |
| Explorer 真实拖入 | 未执行 | 被原生选择前置步骤阻塞 |
| 1536×960 / 1280×720 完整 GUI | 未执行 | 同上 |
| 四张指定截图 | 未生成 | 不用演示状态冒充真实 GUI |
| MSI 生命周期 | 未执行 | 当前品牌安装包尚未生成；等待系统安装/卸载授权 |
| NSIS 生命周期 | 未执行 | 当前品牌安装包尚未生成；等待系统安装/卸载授权 |
| 临时 Recycle | 未执行 | 等待单独授权 |
| 窗口按钮真实点击 | 未执行 | 新 EXE 已启动 smoke，但未用自动化冒充鼠标点击 |

GUI 失败证据：`artifacts/windows-e2e-blocker.json`。安装脚本已经完成语法和未授权硬闸验证：`scripts/verify-installer-lifecycle.ps1`。
