import type { AdvisorMessage, AnalyzeDirectoryResult, ChatMessage, ChatSession } from './types';

export type ChatState = Record<string, ChatSession>;

export function chatSessionKey(path: string): string {
  return path.replace(/\//g, '\\').toLocaleLowerCase();
}

function uniquePaths(paths: string[]): string[] {
  const unique = new Map<string, string>();
  for (const path of paths) {
    const key = chatSessionKey(path);
    if (!unique.has(key)) unique.set(key, path);
  }
  return [...unique.values()];
}

function sessionContext(path: string, paths: string[]): string[] {
  return uniquePaths([path, ...paths]).slice(0, 21);
}

function emptySession(path: string, now: number): ChatSession {
  return {
    path,
    context_paths: [path],
    messages: [],
    draft: '',
    loading: false,
    error: null,
    active_request_id: null,
    last_evidence_hash: null,
    updated_at: now,
  };
}

export function createChatState(sessions: ChatSession[]): ChatState {
  const state: ChatState = {};
  for (const session of sessions) {
    state[chatSessionKey(session.path)] = {
      ...session,
      context_paths: sessionContext(session.path, session.context_paths ?? []),
      messages: session.messages.slice(-50),
      loading: false,
      active_request_id: null,
    };
  }
  return state;
}

export function chatSession(state: ChatState, path: string): ChatSession {
  return state[chatSessionKey(path)] ?? emptySession(path, Date.now());
}

export function setChatDraft(state: ChatState, path: string, draft: string, now: number): ChatState {
  const key = chatSessionKey(path);
  const current = state[key] ?? emptySession(path, now);
  return { ...state, [key]: { ...current, draft, updated_at: now } };
}

export function setChatContext(state: ChatState, path: string, contextPaths: string[], now: number): ChatState {
  const key = chatSessionKey(path);
  const current = state[key] ?? emptySession(path, now);
  return {
    ...state,
    [key]: {
      ...current,
      context_paths: sessionContext(path, contextPaths),
      updated_at: now,
    },
  };
}

export function startChatRequest(
  state: ChatState,
  path: string,
  requestId: string,
  evidenceHash: string,
  question: string,
  now: number,
  contextPaths: string[] = [path],
): ChatState {
  const key = chatSessionKey(path);
  const current = state[key] ?? emptySession(path, now);
  const userMessage: ChatMessage = {
    id: `${requestId}-user`,
    role: 'user',
    content: question,
    created_at: now,
    request_id: requestId,
    evidence_hash: evidenceHash,
  };
  return {
    ...state,
    [key]: {
      ...current,
      path,
      context_paths: sessionContext(path, contextPaths),
      messages: [...current.messages, userMessage].slice(-50),
      draft: '',
      loading: true,
      error: null,
      active_request_id: requestId,
      last_evidence_hash: evidenceHash,
      updated_at: now,
    },
  };
}

export function completeChatRequest(state: ChatState, result: AnalyzeDirectoryResult, now: number): ChatState {
  const key = chatSessionKey(result.path);
  const current = state[key];
  if (!current || current.active_request_id !== result.request_id || current.last_evidence_hash !== result.evidence_hash) {
    return state;
  }
  const assistantMessage: ChatMessage = {
    id: `${result.request_id}-assistant`,
    role: 'assistant',
    content: result.response.summary,
    created_at: now,
    request_id: result.request_id,
    evidence_hash: result.evidence_hash,
    structured_output: result.response.structured_output,
    advisor_response: result.response,
  };
  return {
    ...state,
    [key]: {
      ...current,
      messages: [...current.messages, assistantMessage].slice(-50),
      loading: false,
      error: null,
      active_request_id: null,
      last_evidence_hash: result.evidence_hash,
      updated_at: now,
    },
  };
}

export function acceptChatRequestResult(
  state: ChatState,
  result: AnalyzeDirectoryResult,
  now: number,
): ChatState | null {
  const completed = completeChatRequest(state, result, now);
  return completed === state ? null : completed;
}

export function failChatRequest(
  state: ChatState,
  path: string,
  requestId: string,
  message: string,
  now: number,
): ChatState {
  const key = chatSessionKey(path);
  const current = state[key];
  if (!current || current.active_request_id !== requestId) return state;
  return {
    ...state,
    [key]: {
      ...current,
      loading: false,
      error: message,
      active_request_id: null,
      updated_at: now,
    },
  };
}

export function advisorHistory(session: ChatSession): AdvisorMessage[] {
  return session.messages
    .filter((message): message is typeof message & { role: 'user' | 'assistant' } => message.role === 'user' || message.role === 'assistant')
    .slice(-8)
    .map((message) => ({ role: message.role, content: message.content }));
}
