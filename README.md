# DiskLens（盘鉴）

DiskLens 是面向 Windows 10/11 的本地磁盘分析与安全清理工具：看清占用，安心清理。项目采用 Rust/Tauri/React 架构和蓝白双栏界面，重点提供按目录浏览、文件分页、确定性风险标记、目录级 AI 对话、清理范围复核、操作历史与 Quarantine 恢复。

当前仓库：[qinshu1109/DiskLens](https://github.com/qinshu1109/DiskLens)

## 当前能力

- Windows NTFS 优先使用 MFT 扫描；权限不足、非 NTFS 或解析失败时安全回退到文件系统遍历，并显示回退原因。
- 当前目录按页加载直接子目录和文件，支持面包屑、返回上级、名称/大小/类型排序与当前目录搜索。
- 风险来源按“保护策略 > 已验证 scaffold > 本地规则 > AI > 未知”排序；AI 不能覆盖系统保护或用户内容规则。
- AI 证据由 Rust 后端重新构建，只发送目录元数据和最多 20 条样本路径，不读取文件内容。
- 每个目录具有独立多轮聊天；会话、草稿和错误原子写入应用数据目录，重启后恢复，最多保留 50 个目录、每目录 50 条消息。
- OpenAI-compatible 连接测试会严格区分认证、endpoint、模型、限流、超时和 JSON 解析错误；不支持 `response_format` 时仅安全重试一次。
- AI 建议只能生成候选范围。未知目录不能被 AI 整体加入计划，执行前后端会重新测量并复核保护策略。
- Recycle 只能在 Windows 回收站恢复；Quarantine 支持在 DiskLens 的独立清理历史页面中按操作和项目恢复。

## 安全边界

- 永久删除未注册到桌面应用命令中。
- API Key 只存储在 Windows Credential Manager 的 `DiskLens/AI/OpenAICompatible`，设置文件、聊天文件、日志和前端持久化均不保存 Key。
- 默认隐藏用户名路径；可在 AI 设置中关闭。
- 清理容量来自后端实际测量的计划项目，不使用目录大小乘固定比例。
- 系统目录、用户内容、应用安装目录和源码仓库不能由 AI 解锁。

## 构建与测试

需要 Node.js 20+、pnpm 9、Rust stable、Visual Studio Build Tools 2022 和 WebView2。

```powershell
pnpm install
pnpm -C apps/desktop test
pnpm -C apps/desktop typecheck
pnpm -C apps/desktop lint
pnpm -C apps/desktop build
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm tauri dev
pnpm tauri build
```

`pnpm tauri build` 同时生成：

- `target/release/bundle/msi/DiskLens_<version>_x64_en-US.msi`
- `target/release/bundle/nsis/DiskLens_<version>_x64-setup.exe`

安装包当前没有代码签名。SmartScreen 提示应如实处理，不应绕过 Windows 安全机制。

## 本地数据

Tauri 应用数据目录包含：

- `advisor-settings.json`：Base URL、模型、超时、风格和路径脱敏开关；不含 API Key。
- `chat-sessions.json`：按目录保存的聊天会话。
- `undo.jsonl`：兼容旧记录的版本化清理与恢复事件。
- `quarantine/`：仅用于可在应用内恢复的隔离项目。

从旧版首次启动时，DiskLens 仅在新目录尚无对应文件时复制 AI 非密钥设置、聊天和清理历史；不读取旧凭据、不移动旧隔离区，也不删除旧数据。升级后需要在 AI 设置中重新输入 API Key。

## 验收证据

修复前后复现、AI 兼容性、自动化结果、运行身份、MFT 实盘读取和安装包哈希保存在 [`artifacts/`](artifacts/)。需要原生 Windows 交互的截图由 `scripts/windows-e2e.mjs` 在真实目录选择与 Explorer 拖入流程通过后生成，不使用 React 状态注入或演示数据替代。

## License

DiskLens 遵循 [MIT License](LICENSE)，保留所基于代码的原始版权声明。
