# DiskLens 0.1.3 修复交付说明

## 当前状态

核心功能修复、自动化、真实 Tauri IPC 和 F 盘 MFT 读取已有阶段证据；产品身份现已统一为 DiskLens（盘鉴），并新增应用图标和三张空状态资产。品牌变更后的真实 GUI、MSI/NSIS 打包与完整安装生命周期仍未执行，因此当前不能标记 Definition of Done 全部通过；代码也尚未提交。

## 修复内容

- 用单一 `list_entries` 契约完成当前目录分页、文件行、面包屑、进入/返回、当前目录搜索、名称/大小/类型排序、真实 `modified_time` 和单项错误行。
- 后端按需构建 `DirectoryEvidence`，包含真实样本、同级目录、父目录、扩展名、保护和确定性风险，并以 hash 标识证据版本。
- 风险优先级固定为保护策略、已验证 scaffold、本地规则、AI、unknown；AI 不能降低确定性风险，证据变化会使旧结果过期。
- AI 连接测试与正式分析共用 OpenAI-compatible URL、请求、超时、错误清理和解析路径；纯文本不再算完全成功，`response_format` 不支持时只重试一次。
- 每个目录独立保存聊天、草稿、错误和证据 hash；后端原子写入版本化 JSON，最多 50 个目录、每目录 50 条，发给模型仅取最近 8 条。
- 请求使用 request id、目录和 evidence hash 三重校验；取消、迟到和请求期间证据变化的结果均不能污染会话或风险缓存。
- AI 上下文支持通过文件夹/文件选择器累计多个真实路径；附加项不会自动进入清理范围。
- 产品名、窗口标题、EXE/安装包名、应用数据标识和 Windows Credential Manager 目标统一为 DiskLens；应用图标来自同一 SVG 主源。
- AI `safe_items` 只进入逐项勾选的候选范围；AI 不是清理依据，未知根目录不能整体进入计划。
- 清理预览保存实测大小、风险、来源、依据和路径快照；执行时重新验证。永久删除命令没有注册。
- 新增独立清理历史页面。Recycle 只声明在 Windows 回收站恢复；Quarantine 按 operation id/item id 跨重启恢复并追加恢复事件。
- MFT 解析加固 data run 顺序、稀疏 run、扇区对齐、512/4096 USA fixup、损坏 trailer、父目录缺失/环、非标准 record size 和硬链接确定性归属；失败时显式回退。

## 架构变化

- 浏览仍复用 `ScanIndex`；只对当前页和当前目录执行文件系统读取，不把整盘文件通过 IPC 发送给前端。
- 风险、证据、AI 响应收敛到 Rust 后端；前端只渲染后端契约并管理按目录的会话交互状态。
- 会话文件：Tauri `app_data_dir()/chat-sessions.json`。
- 历史文件：Tauri `app_data_dir()/undo.jsonl`，读取器兼容旧 `UndoEntry` 和新 version 2 operation/restore 事件。
- 隔离目录：Tauri `app_data_dir()/quarantine/`。
- API Key：只使用 Windows Credential Manager 目标 `DiskLens/AI/OpenAICompatible`，绝不读取或迁移旧目标中的密钥。
- 旧版兼容：仅按白名单复制非密钥设置、聊天和历史，且不覆盖新数据；旧隔离区不自动移动。

## 安全边界

- 不读取文件内容；AI 证据只含目录元数据和最多 20 条样本路径。
- 默认将当前用户根路径替换为 `%USERPROFILE%`。
- 系统路径、用户内容、安装目录和源码仓库不能由 AI 解锁。
- 不使用固定比例估算容量；底栏只在后端预览后显示实测计划容量。
- Recycle/Quarantine 的处理容量与实际磁盘可用空间变化分开显示。
- 本次自动化清理只操作 `%TEMP%` 中的固定 E2E 夹具；没有执行真实 Recycle。

## 运行、测试和构建

```powershell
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

完整 Windows GUI 脚本：

```powershell
node scripts/windows-e2e.mjs
```

该脚本会明确等待用户完成原生目录选择和 Explorer 目录拖入，不使用 React 状态注入。安装生命周期脚本带硬性授权开关；未取得用户明确授权不得运行：

```powershell
scripts/verify-installer-lifecycle.ps1 -InstallerType Msi -ConfirmSystemChanges
scripts/verify-installer-lifecycle.ps1 -InstallerType Nsis -ConfirmSystemChanges
```

## 已知限制与未关闭 Gate

- Windows 桌面捕获/自动化在当前环境返回 `0x80004002`；真实 GUI E2E 的原生选择、Explorer 拖入、两种分辨率截图仍需用户人工操作。
- Tauri MSI bundle 虽成功生成且命令退出码为 0，但重复出现“写 bundle 类型时文件短暂被占用”警告；必须通过真实 MSI 生命周期判断安装包是否受影响。
- 当前品牌 MSI、NSIS 的安装、启动和卸载尚未执行；DiskLens 作为独立产品，不把 Pinkbin 0.1.2 冒充同产品升级基线。
- 临时 Recycle 尚未执行。
- 四张指定截图尚未生成。
- GitHub 提交与推送已获本轮用户授权；实际结果以最终交付回复为准。没有部署或系统安装操作。
