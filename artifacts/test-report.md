# Pinkbin 全面验证报告

验证日期：2026-07-14
模式：本地开发 / 本地真实 Windows UI；未连接生产
分支：`codex/v2-ui-performance`

## 自动化回归

| 范围 | 命令 | 最终结果 |
|---|---|---|
| Rust 格式 | `cargo fmt --all -- --check` | 通过；只输出仓库既有 nightly 配置提示 |
| Rust 单元/集成/文档 | `cargo test --workspace` | 74 个测试通过，0 失败 |
| Rust 静态检查 | `cargo clippy --workspace --all-targets -- -D warnings` | 通过，0 warning |
| 前端单元 | `pnpm test` | 6/6 通过 |
| TypeScript | `pnpm typecheck` | 通过 |
| ESLint | `pnpm lint` | 0 error；5 条 warning 来自未修改的旧组件 |
| 前端生产构建 | `pnpm build` | 通过；JS 221.14 kB（gzip 69.58 kB），CSS 22.47 kB（gzip 4.91 kB） |
| Windows 正式打包 | `pnpm tauri build` | 最终命令会话被中断，退出码未保留；MSI/NSIS 均更新，后续提取与启动 smoke 通过 |

测试覆盖新增的扇区对齐读取、MFT data-run 顺序读取、FILE record 解析、目录汇总、MFT/兼容扫描取消、OpenAI-compatible URL 归一化、兼容服务前置文本中的 JSON 提取、目录页按需安全标记、凭据不写配置文件，以及隔离目录的 quarantine/restore 往返。

## 真实 Tauri Windows E2E

### 扫描、进度、取消、搜索、选择

- 1536×960 测试窗口：Win32 外框 1552×968，WebView 实测 1536×960、DPR 1，页面为真实 `tauri.localhost` 应用，不是浏览器 mock。
- 真实 `F:\` 扫描显示 211.7k 项、21 个根目录、约 10.6 GB；UI 完成提示分别记录到 9.83 秒和 6.46 秒。
- MFT 读取阶段实际采样到 0%、10%、21%、31%、41%、52%、62%、72%、83%、93%，随后进入“MFT 关联”“MFT 汇总”；进度条有确定总量时为 determinate，兼容遍历时为 indeterminate。
- 取消测试在重新扫描后 100ms 发起，334ms 内由“正在取消…”变为“扫描已取消。”；状态回到等待扫描，旧结果保留，没有错误横幅。
- 搜索 `flowise-local` 返回 500 行分页结果；选择 `F:\flowise-local` 后检查器显示 610 MB、110.9k 项及 `.js/.map/.ts/.cjs` 聚合。
- 1280×720 测试窗口：Win32 外框 1296×728，WebView 实测 1280×720；`body.scrollWidth == 1280`、`body.scrollHeight == 720`。同一真实卷 6.52 秒完成，表格和检查器均可见，无页面级水平/垂直溢出。

原生文件夹对话框曾实际打开，但当前桌面截图/输入运行时无法定位该 Tauri 窗口；E2E 仅用 React 状态注入 `F:\`，绕过的是“选择目录”这一步，不是扫描、IPC、索引或渲染。

### AI 真实兼容端点

- 使用用户指定的 Base URL、模型和 Windows Credential Manager 中的会话密钥，通过应用 UI 发起真实 OpenAI-compatible 请求。
- 第一次 8.65 秒得到 HTTP 成功，但服务在 JSON 前附带推理文本，旧解析退回保守的“非结构化说明”；补回归测试和嵌入 JSON 提取后重新构建。
- 第二次真实 UI 调用 7.98 秒进入 `ready`，得到结构化“中风险”结论，不再显示非结构化降级。
- 请求只包含目录汇总元数据，不读取或上传文件内容。
- Git 跟踪文本中的长 `sk-...` 模式命中数为 0；`advisor-settings.json` 只有 `base_url/model/style/timeout_seconds`，不含 `api_key`；凭据目标存在于 Windows Credential Manager。报告和日志未回显密钥。

### 清理替身与恢复

- 对源码仓库内夹具的 dry-run 被保护策略以“Pinkbin 源码仓库”拒绝，证明保护规则在 dry-run 前生效。
- 改用系统临时目录的 2 文件夹具后，`execute_plan(dry_run=true)` 成功，返回 operation ID、1 个成功结果和 60 bytes；随后两个文件仍存在且长度未变。
- 对 11 万项目目录启动大目录 dry-run 后，382ms 内仍能打开设置，进程 `Responding=true`；验证了 `execute_plan` 已从 Tauri 主线程移到 `spawn_blocking`。该长任务随后随测试进程终止，没有真实删除。
- `quarantine_can_be_undone_in_an_isolated_directory` 在独立临时目录中真实执行 quarantine 并恢复原路径，通过；完整 executor 测试 4/4。
- 未执行任何用户文件的真实删除、回收站移动或生产数据恢复。

### 窗口拖动

- 根因复核确认项目原本已有 Tauri 原生 `data-tauri-drag-region`，缺失的是 `core:window:allow-start-dragging` 权限；最终实现只补权限并复用原生拖动区域，没有保留第二套 React 鼠标处理。
- 旧的自定义处理版本曾通过 CDP 触发 WebView 事件且无前端/IPC 错误，但 CDP 不移动 Windows 系统光标；最终原生区域实现只完成了类型、生产构建和权限检查。
- 受支持的 Windows 自动化运行时对无边框和带边框 Tauri 测试窗口均报 `SetIsBorderRequired failed: 不支持此接口 (0x80004002)`，因此自动系统鼠标注入未执行。
- 人工最终 Gate 已通过：正式 release 窗口从 `(130,170)` 移到 `(100,204)`，Win32 坐标实测发生变化。结论：原生拖动已验证通过。

## 性能结果

固定 30,000 文件夹具的三次中位数：

| 指标 | 修改前 | 修改后 | 变化 |
|---|---:|---:|---:|
| 命令总耗时 | 1931 ms | 926 ms | -52.0% |
| scanner 总耗时 | 1682 ms | 921 ms | -45.2% |
| 峰值 working set | 9,637,888 bytes | 9,093,120 bytes | -5.7% |

真实 `F:\` 旧版超过 120 秒未完成；修改后三次外部总耗时中位数 3287ms、MFT 阶段中位数 3229ms、峰值 working set 中位数 50,266,112 bytes，因此真实卷至少快 36 倍。完整方法和原始三次数据见 `artifacts/performance-before-after.md`。

## 正式安装包与启动 smoke

| 交付物 | 大小 | SHA-256 |
|---|---:|---|
| `Pinkbin_0.1.2_x64_en-US.msi` | 7,770,112 bytes | `EA2749AD1443662075FD548020D449B5AA90F063DEE891D22C6628BDB738D199` |
| `Pinkbin_0.1.2_x64-setup.exe` | 5,074,896 bytes | `C67855EC31665AF7F564B1050AFD81BC7283EBB86C6A34CA90C353AE88CA1209` |

最终打包命令的工具会话在链接等待阶段被中断，无法取得该次可靠退出码；后台进程随后结束，MSI/NSIS 和 release executable 均在 15:54 更新。MSI 以管理提取模式展开到 Git 忽略的唯一 `target/installer-smoke-interrupted-*` 目录，`msiexec` 退出码 0；提取出的 19,909,632-byte `pinkbin.exe` 独立启动，窗口标题 `Pinkbin`、`Responding=true`，随后仅终止测试实例。正式默认 executable 另行验证未监听 9223 调试端口。未写入系统安装注册状态。

## 已知警告与未执行项

- `binrw 0.11.3` 有 Rust future-incompatibility 提示；当前构建、测试和 clippy 均通过。
- Tauri 提示 bundle identifier 以 `.app` 结尾；只影响建议规范，未阻塞本次 Windows 包。
- 安装包未签名。
- 人工拖动 Gate 已通过；本报告更新时尚未提交、推送或部署。

## 本轮实际失败与处理

- MFT 原始卷小读触发 Windows error 87：增加扇区对齐适配器并改为 data-run 顺序流式读取。
- AI 真实服务在 JSON 前输出推理文本：先记录非结构化降级，再补测试和嵌入 JSON 提取，真实 UI 复测通过。
- 大目录 dry-run 让 Tauri 进程未响应：终止无写入测试实例，将 `execute_plan` 移到后台阻塞线程，真实窗口复测响应正常。
- 自动化等待文本两次超时导致连接重置：应用扫描结果未丢失，重新连接并改用状态类/路径定位完成验证。
- Rust 格式检查首次发现一处换行差异；clippy 前两次分别发现 `manual_is_multiple_of` 和 `let_and_return`，均修正后从全工作区重新运行并最终通过。
- Windows Graphics Capture 对 Tauri 窗口不支持：未切换到未授权的 PowerShell `SendInput`，拖动保留为人工 Gate。
