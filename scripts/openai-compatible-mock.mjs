import http from 'node:http';

const port = Number(process.env.PINKBIN_MOCK_PORT || 8789);
const mode = process.env.PINKBIN_MOCK_MODE || 'structured';

function structured(turn) {
  return JSON.stringify({
    summary: `第 ${turn} 轮中文回答：已基于当前目录证据分析。`,
    category: 'unknown',
    risk_level: 'low',
    confidence: 'medium',
    can_delete_whole_directory: false,
    safe_items: [],
    keep_items: ['config.json'],
    possible_effects: ['删除配置可能导致应用设置丢失'],
    recommended_actions: ['仅检查明确的缓存文件'],
    estimated_reclaimable_bytes: null,
    requires_manual_review: true,
    evidence_notes: ['响应来自 DiskLens 本地 E2E mock'],
    warnings: ['不要整体删除未知目录'],
    suggested_scaffold: null,
    response_language: 'zh-CN',
  });
}

const server = http.createServer((request, response) => {
  const finish = (status, body) => {
    response.writeHead(status, { 'content-type': 'application/json; charset=utf-8' });
    response.end(typeof body === 'string' ? body : JSON.stringify(body));
  };
  if (request.method !== 'POST' || !request.url?.endsWith('/chat/completions')) {
    finish(404, { error: { message: 'endpoint not found' } });
    return;
  }

  const chunks = [];
  request.on('data', (chunk) => chunks.push(chunk));
  request.on('end', () => {
    let payload = {};
    try { payload = JSON.parse(Buffer.concat(chunks).toString('utf8')); } catch { /* classified by the client */ }
    if (mode === 'unauthorized') return finish(401, { error: { message: 'invalid credential' } });
    if (mode === 'notfound') return finish(404, { error: { message: 'endpoint not found' } });
    if (mode === 'model_missing') return finish(404, { error: { message: 'model not found' } });
    if (mode === 'rate_limit') return finish(429, { error: { message: 'rate limit' } });
    if (mode === 'timeout') return setTimeout(() => finish(200, {}), 130_000);
    if (mode === 'unsupported_response_format' && payload.response_format) {
      return finish(400, { error: { message: 'response_format json_object is not supported' } });
    }

    const turns = Array.isArray(payload.messages)
      ? Math.max(1, payload.messages.filter((message) => message?.role === 'user').length)
      : 1;
    const json = structured(turns);
    const content = mode === 'preamble' ? `分析完成。\n${json}`
      : mode === 'fence' ? `\`\`\`json\n${json}\n\`\`\``
        : mode === 'plain' ? `第 ${turns} 轮中文文字建议：请人工检查，不要整体删除。`
          : json;
    finish(200, {
      id: `disklens-e2e-${turns}`,
      object: 'chat.completion',
      choices: [{ index: 0, message: { role: 'assistant', content }, finish_reason: 'stop' }],
    });
  });
});

server.listen(port, '127.0.0.1', () => {
  process.stdout.write(`PINKBIN_MOCK_READY ${port} ${mode}\n`);
});

for (const signal of ['SIGINT', 'SIGTERM']) {
  process.on(signal, () => server.close(() => process.exit(0)));
}
