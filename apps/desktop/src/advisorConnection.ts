import type { AdvisorConnectionTestResult } from './types';

export type AdvisorConnectionStatus = { tone: 'success' | 'error'; message: string };

const labels = {
  network: '网络不可达',
  timeout: '请求超时',
  auth: 'API Key 无效',
  endpoint: 'endpoint 不存在',
  model: '模型不存在',
  rate_limit: '请求过于频繁',
  http: 'HTTP 错误',
  invalid_response: '响应格式无效',
  json_parse: '非结构化 JSON',
} as const;

export function advisorConnectionStatus(result: AdvisorConnectionTestResult): AdvisorConnectionStatus {
  if (result.transport_ok && result.auth_ok && result.endpoint_ok && result.model_ok
    && result.response_received && result.structured_output_ok) {
    return { tone: 'success', message: `连接成功，结构化响应已验证（${result.latency_ms} ms）。` };
  }
  const kind = result.error_kind ? labels[result.error_kind] : '连接验证失败';
  return { tone: 'error', message: `${kind}：${result.sanitized_error ?? '未收到可用的结构化响应'}` };
}
