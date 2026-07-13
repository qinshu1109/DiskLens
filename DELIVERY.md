# Pinkbin V2 交付说明

Pinkbin V2 已在 `codex/v2-ui-performance` 分支完成。本交付保留现有 Rust/Tauri/React 架构，以单次目录聚合、后端分页索引和虚拟列表缩短首屏路径，并加入可取消扫描、结构化 AI 建议、Windows Credential Manager 密钥边界、保护路径与回收站优先清理结果。

## 交付物

- MSI：`artifacts/installer/Pinkbin_0.1.2_x64_en-US.msi`
- NSIS：`artifacts/installer/Pinkbin_0.1.2_x64-setup.exe`
- 主界面：`artifacts/ui-main-ai.png`
- 设置弹窗：`artifacts/ui-settings-modal.png`
- 完整测试：`artifacts/test-report.md`
- 性能对比：`artifacts/performance-before-after.md`

安装包 SHA-256：

- MSI：`5D72853D8E24A8010B8B61236DD1EAED64D9634A6203AD0BC5A7DE44D5B98CE9`
- NSIS：`870B264C4F23BA5231C8D44124417BE9D1D9F61222BB19E15D06E27B57746BC3`

## 使用

Windows 用户可运行 MSI 或 `Pinkbin_0.1.2_x64-setup.exe`。安装包未签名，系统可能显示未知发布者提示；本次未申请或使用签名证书。

本地开发：

```powershell
pnpm -C apps/desktop tauri dev
```

仅用于视觉回归的确定性演示：

```text
http://localhost:1420/?demo=1
```

演示状态受 `import.meta.env.DEV` 保护，不进入生产构建。AI 设置中的 API Key 只写入 Windows Credential Manager；应用数据 JSON 只保存 Base URL、模型、风格和超时等非敏感字段。

## 设计与安全决策

- 单个 `PROJECT_NAME` 常量控制产品名，主界面采用 Windows 浅色系统字体、蓝色主色、65/35 目录表与检查器布局。
- 扫描时每个文件只记到直接父目录，完成后后序汇总；后端仅保留目录索引，IPC 首屏限制 200 行。
- AI 只接收目录级证据，不接收文件内容；纯文本降级保持保守，保护路径建议强制钳制为 `blocked`。
- 永久删除在后端被拒绝；实际 UI 默认进入 Windows 回收站。每项结果包含实际释放量、失败原因和操作 ID，恢复入口明确打开回收站。
- 保护策略覆盖驱动器根、Windows、Program Files、ProgramData、Users 根、当前用户根、回收站/系统元数据、应用安装目录和仓库根，并允许安全临时子目录。

## 验证摘要

- Rust：62 个 workspace 测试通过；fmt 与 `clippy -D warnings` 通过。
- 前端：6 个单元测试、typecheck、lint（退出码 0）与生产构建通过；lint 仍有旧版未挂载组件的 5 条 warning。
- 性能：固定夹具首屏命令中位数 6691 ms → 1795 ms（-73.2%），IPC 7,500,049 → 37,616 bytes（-99.5%）。
- 安装包：MSI 管理提取成功，包内应用产生标题为 `Pinkbin` 的窗口；未改动系统安装注册状态。
- Git：阶段提交 `075356c`、`088f9c5`、`054871c`、`c15fab1`；最终交付提交为本文件所在 HEAD，精确哈希在最终交付回复中给出。没有推送或部署。

## 未验证与已知风险

- 当前机器的 MFT 快速路径不可用；兼容遍历、回退原因和无 panic stderr 已验证，MFT 成功路径未验证。
- 没有真实 API Key，真实第三方 AI 服务连通性未执行；本地 HTTP mock 已覆盖成功、HTTP 错误和超时。
- Windows Credential Manager 的真实用户凭据写入未执行；密钥边界通过内存凭据实现测试验证。
- 安装包未签名。Tauri 构建期间曾提示 MSI 更新器类型写入时二进制被短暂占用；本版本未交付自动更新功能，两个安装包仍成功生成。
