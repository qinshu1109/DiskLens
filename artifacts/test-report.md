# Pinkbin V2 验证报告

验证日期：2026-07-14
环境：Windows，Rust 1.97.0，Node 24，pnpm，Tauri 2
分支：`codex/v2-ui-performance`

## 自动化验证

| 范围 | 命令 | 结果 |
|---|---|---|
| Rust 格式 | `cargo fmt --all -- --check` | 通过；仅输出仓库既有 nightly rustfmt 配置提示 |
| Rust 单元/集成 | `cargo test --workspace` | 通过，62 个测试，0 失败 |
| Rust 静态检查 | `cargo clippy --workspace --all-targets -- -D warnings` | 通过 |
| 前端单元 | `pnpm test`（`apps/desktop`） | 通过，6/6 |
| TypeScript | `pnpm typecheck`（`apps/desktop`） | 通过 |
| ESLint | `pnpm lint`（`apps/desktop`） | 退出码 0；旧版未挂载组件仍有 5 条 warning |
| 前端生产构建 | `pnpm build`（`apps/desktop`） | 通过；JS 220.20 kB（gzip 69.24 kB），CSS 21.82 kB（gzip 4.75 kB） |
| Windows 安装包 | `pnpm tauri build`（`apps/desktop`） | 通过，生成 MSI 与 NSIS |

`cargo test --workspace` 覆盖扫描汇总/取消/Top-K、目录分页、保护路径、回收站执行报告、隔离恢复、AI 结构化成功/纯文本降级/HTTP 失败/超时，以及凭据存储边界。测试没有写入真实 Windows Credential Manager，也没有使用真实 API Key。

## 性能证据

固定夹具：30,000 个文件、1,201 个目录、7,680,000 bytes；release；当前机器 MFT 路径不可用，均验证兼容遍历。

| 指标（3 次中位数） | 修改前 | 修改后 | 变化 |
|---|---:|---:|---:|
| scanner total | 6687 ms | 1560 ms | -76.7% |
| command to initial result | 6691 ms | 1795 ms | -73.2% |
| IPC payload | 7,500,049 bytes | 37,616 bytes | -99.5% |
| wall time | 6817 ms | 1884 ms | -72.4% |
| peak working set | 22,130,688 bytes | 9,584,640 bytes | -56.7% |

三次修改后运行的 `stderr` 均未出现已捕获 MFT panic；完整原始数据见 `artifacts/performance-before-after.md`。这些数据只代表固定夹具与当前机器，不代表任意真实磁盘的绝对耗时。

## 功能与视觉 smoke

- 开发态演示仅在 `import.meta.env.DEV && ?demo=1` 启用；生产构建不注入演示数据。
- 1536×960 主界面与设置弹窗已截图；两张图片均经文件尺寸复核。
- 1280×720 下文档宽度等于视口宽度，目录表视口 `scrollWidth == clientWidth`，未发现水平溢出。
- 搜索 `WECHAT` 后表格缩至 1 行，跨筛选选择仍保持 2 项 / 30.2 GB；大小排序可在升序/降序之间切换。
- 不安全 AI 建议不会加入清理计划；安全建议可加入选择并进入预览。
- 清理预览、确认与结果弹窗已走通；结果展示实际释放、成功/失败数量、逐项原因、操作 ID 与回收站恢复入口。该 UI smoke 使用确定性 mock，未触碰真实文件。

## 安装包与启动 smoke

| 交付物 | 大小 | SHA-256 |
|---|---:|---|
| `Pinkbin_0.1.2_x64_en-US.msi` | 7,270,400 bytes | `5D72853D8E24A8010B8B61236DD1EAED64D9634A6203AD0BC5A7DE44D5B98CE9` |
| `Pinkbin_0.1.2_x64-setup.exe` | 4,894,716 bytes | `870B264C4F23BA5231C8D44124417BE9D1D9F61222BB19E15D06E27B57746BC3` |

MSI 以管理提取模式展开到仓库忽略的 `target/installer-smoke-20260714`，未写入系统安装注册状态。提取出的 `PFiles/Pinkbin/pinkbin.exe` 成功启动，应用列表返回独立进程与标题为 `Pinkbin` 的窗口，随后仅终止该测试实例。Windows 截图接口对该无边框窗口返回 `SetIsBorderRequired failed: 不支持此接口 (0x80004002)`，因此安装包 smoke 的“窗口存在”已验证，但该实例的桌面捕获未验证；最终视觉证据来自同一代码的浏览器渲染。

打包命令退出码为 0。日志曾在 MSI 类型写入阶段提示 `pinkbin.exe` 被另一进程短暂占用，说明更新器类型标记可能未写入该二进制；本版本未交付自动更新功能，MSI/NSIS 仍均成功生成。安装包未签名。

## 已知边界

- 当前环境无法验证 MFT 快速路径，只验证了结构化失败原因与兼容遍历。
- 未提供真实 API Key；HTTP 成功/错误/超时由本地 mock 验证，真实第三方服务连通性未执行。
- 未执行代码签名、推送或部署。

## 失败与修复记录

- 首次最终组合命令中，`cargo fmt --check` 报出格式差异，但后续测试命令覆盖了脚本退出码；已执行 `cargo fmt --all`，并改为每一步非零即停止的验证脚本，最终格式、测试和 clippy 全部通过。
- 第一次 Tauri 构建的工具会话丢失，无法取得可靠退出结果；确认没有可用安装包后，以同一命令重跑并取得退出码 0 与两个安装包。
- 安装包启动后的桌面截图接口不支持该无边框窗口；没有据此宣称截图通过，改用应用/窗口枚举确认独立进程与 `Pinkbin` 窗口存在，视觉截图仍使用已经过两轮比对的浏览器渲染。
- 首次暂存检查发现本报告两处 Markdown 行尾空格；提交被阻止，移除空格后 `git diff --cached --check` 通过。
