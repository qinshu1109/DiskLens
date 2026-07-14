import assert from 'node:assert/strict';
import test from 'node:test';
import type { AdvisorConnectionTestResult } from './types.ts';
import { advisorConnectionStatus } from './advisorConnection.ts';

const failed = (error_kind: NonNullable<AdvisorConnectionTestResult['error_kind']>): AdvisorConnectionTestResult => ({
  transport_ok: error_kind !== 'network' && error_kind !== 'timeout',
  auth_ok: error_kind !== 'auth',
  endpoint_ok: error_kind !== 'endpoint',
  model_ok: error_kind !== 'model',
  response_received: error_kind === 'json_parse',
  structured_output_ok: false,
  latency_ms: 12,
  sanitized_error: 'sanitized',
  error_kind,
  response_mode: error_kind === 'json_parse' ? 'text_fallback' : null,
});

test('connection test failure categories stay distinct in the settings UI', () => {
  const expected = new Map([
    ['network', '网络不可达'], ['timeout', '请求超时'], ['auth', 'API Key 无效'],
    ['endpoint', 'endpoint 不存在'], ['model', '模型不存在'], ['rate_limit', '请求过于频繁'],
    ['http', 'HTTP 错误'], ['invalid_response', '响应格式无效'], ['json_parse', '非结构化 JSON'],
  ]);
  for (const [kind, label] of expected) {
    const status = advisorConnectionStatus(failed(kind as NonNullable<AdvisorConnectionTestResult['error_kind']>));
    assert.equal(status.tone, 'error');
    assert(status.message.startsWith(`${label}：`));
  }
});

test('only a structured schema-valid response is reported as success', () => {
  const status = advisorConnectionStatus({
    transport_ok: true, auth_ok: true, endpoint_ok: true, model_ok: true,
    response_received: true, structured_output_ok: true, latency_ms: 18,
    sanitized_error: null, error_kind: null, response_mode: 'structured_json',
  });
  assert.deepEqual(status, { tone: 'success', message: '连接成功，结构化响应已验证（18 ms）。' });
});
