import assert from 'node:assert/strict';
import test from 'node:test';
import type { AdvisorResponse } from './types.ts';
import {
  acceptChatRequestResult,
  completeChatRequest,
  createChatState,
  setChatContext,
  setChatDraft,
  startChatRequest,
} from './chatSessions.ts';

const response = (summary: string): AdvisorResponse => ({
  summary,
  category: 'app_cache',
  risk_level: 'low',
  confidence: 'high',
  can_delete_whole_directory: false,
  safe_items: ['a.tmp'],
  keep_items: [],
  possible_effects: [],
  recommended_actions: ['先预览'],
  estimated_reclaimable_bytes: 10,
  requires_manual_review: false,
  evidence_notes: [],
  warnings: [],
  suggested_scaffold: null,
  response_language: 'zh-CN',
  structured_output: true,
  response_mode: 'structured_json',
});

test('draft stays separate until a request starts', () => {
  const drafted = setChatDraft(createChatState([]), 'C:\\cache', '这个能删吗？', 1);
  assert.equal(drafted['c:\\cache'].draft, '这个能删吗？');
  assert.equal(drafted['c:\\cache'].messages.length, 0);

  const started = startChatRequest(drafted, 'C:\\cache', 'r1', 'h1', '这个能删吗？', 2);
  assert.equal(started['c:\\cache'].draft, '');
  assert.deepEqual(started['c:\\cache'].messages.map((message) => message.role), ['user']);
});

test('three turns append instead of overwriting', () => {
  let state = createChatState([]);
  for (let turn = 1; turn <= 3; turn += 1) {
    state = startChatRequest(state, 'C:\\cache', `r${turn}`, 'h1', `q${turn}`, turn * 2);
    state = completeChatRequest(state, {
      request_id: `r${turn}`,
      path: 'C:\\cache',
      evidence_hash: 'h1',
      response: response(`a${turn}`),
    }, turn * 2 + 1);
  }

  assert.deepEqual(state['c:\\cache'].messages.map((message) => message.content), ['q1', 'a1', 'q2', 'a2', 'q3', 'a3']);
});

test('sessions are isolated and stale responses are ignored', () => {
  let state = startChatRequest(createChatState([]), 'C:\\cache', 'old', 'h1', 'old question', 1);
  state = startChatRequest(state, 'C:\\cache', 'new', 'h2', 'new question', 2);
  state = startChatRequest(state, 'C:\\documents', 'docs', 'd1', 'docs question', 3);

  const stale = completeChatRequest(state, {
    request_id: 'old',
    path: 'C:\\cache',
    evidence_hash: 'h1',
    response: response('stale answer'),
  }, 4);
  assert.equal(stale['c:\\cache'].messages.some((message) => message.content === 'stale answer'), false);
  assert.deepEqual(stale['c:\\documents'].messages.map((message) => message.content), ['docs question']);
});

test('only an active matching response is accepted for follow-up side effects', () => {
  const path = 'C:\\cache';
  const state = startChatRequest(createChatState([]), path, 'current', 'h1', 'question', 1);
  const result = {
    request_id: 'stale',
    path,
    evidence_hash: 'h1',
    response: response('answer'),
  };

  assert.equal(acceptChatRequestResult(state, result, 2), null);

  result.request_id = 'current';
  const accepted = acceptChatRequestResult(state, result, 3);
  assert.ok(accepted);
  assert.equal(accepted['c:\\cache'].loading, false);
});

test('a chat session keeps the chosen directory context', () => {
  const state = startChatRequest(
    createChatState([]),
    'C:\\cache',
    'request',
    'hash',
    '分析这些目录。',
    1,
    ['C:\\cache', 'C:\\logs', 'c:\\CACHE'],
  );

  assert.deepEqual(state['c:\\cache'].context_paths, ['C:\\cache', 'C:\\logs']);
});

test('chosen files and folders accumulate as one session context', () => {
  let state = setChatContext(createChatState([]), 'C:\\cache', ['C:\\cache', 'C:\\logs'], 1);
  state = setChatContext(state, 'C:\\cache', [...state['c:\\cache'].context_paths, 'C:\\a.tmp', 'c:\\LOGS'], 2);

  assert.deepEqual(state['c:\\cache'].context_paths, ['C:\\cache', 'C:\\logs', 'C:\\a.tmp']);
});

test('the primary path stays first and additional context is capped at twenty paths', () => {
  const additions = Array.from({ length: 25 }, (_, index) => `D:\\item-${index}`);
  const state = setChatContext(createChatState([]), 'C:\\', additions, 1);

  assert.equal(state['c:\\'].context_paths[0], 'C:\\');
  assert.equal(state['c:\\'].context_paths.length, 21);
});
