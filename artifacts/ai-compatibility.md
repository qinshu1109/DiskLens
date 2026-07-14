# OpenAI-compatible 兼容性验证

测试通过真实 Tauri IPC 调用 `test_advisor`，服务端为 Node 标准库本地 mock。API Key 只从 Windows Credential Manager 的 `Pinkbin/AI/OpenAICompatible` 读取；脚本、命令行和证据文件均不包含 Key。

| 场景 | 结果 | 分类 / 模式 |
|---|---|---|
| 标准 JSON | 通过 | `structured_json` |
| JSON 前有推理文本 | 通过 | `structured_json` |
| Markdown code fence JSON | 通过 | `structured_json` |
| 完全非 JSON | 不完全成功 | `json_parse` / `text_fallback` |
| HTTP 401 | 拒绝 | `auth` |
| HTTP 404 endpoint | 拒绝 | `endpoint` |
| model 不存在 | 拒绝 | `model` |
| HTTP 429 | 拒绝 | `rate_limit` |
| 5 秒超时 | 拒绝 | `timeout` |
| `response_format` 400 不支持 | 去掉参数重试一次后通过 | `structured_json_without_response_format` |

## 共享路径

连接测试与正式目录分析共用：

- Base URL 归一化和 `/chat/completions` endpoint。
- OpenAI-compatible Authorization、模型、超时和错误正文清理。
- `response_format: json_object` 请求和明确 400/422 后的一次降级重试。
- 前置文本、code fence、嵌入 JSON 解析器。
- `AdvisorResponse` 最小结构校验和安全 clamp。

## 安全降级

- 非结构化内容仍可显示为文字参考，但强制 `risk_level=unknown`、`requires_manual_review=true`、无 safe items、无预计容量。
- protected 强制 `risk_level=protected`，清空 safe items，禁止整目录删除。
- 用户内容和确定性高风险禁止整目录删除；真正的清理预览还会再次执行本地风险与保护检查。
- `estimated_reclaimable_bytes` 只统计后端确认存在、位于目标目录内且不受保护的 safe items，并受真实目录大小约束。
- 错误最多保留清理后的短摘要，Key 会替换为 `[REDACTED]`。

机器可读证据：`artifacts/ai-compatibility-runtime.json`。
