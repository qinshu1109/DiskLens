//! AI advisor: provider-agnostic metadata analysis with strict OpenAI-compatible validation.
//! File contents and credentials never enter prompts or error messages.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtShare {
    pub ext: String,
    pub share: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdvisorContext {
    pub path: String,
    pub kind: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub child_count: usize,
    pub modified_time: Option<u64>,
    #[serde(default)]
    pub top_extensions: Vec<ExtShare>,
    #[serde(default)]
    pub sample_paths: Vec<String>,
    pub related_application: Option<String>,
    pub protected: bool,
    pub deterministic_risk: String,
    pub evidence_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AdvisorMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdvisorRequest {
    pub question: String,
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    #[serde(default)]
    pub child_count: usize,
    #[serde(default)]
    pub modified_time: Option<u64>,
    #[serde(default)]
    pub top_extensions: Vec<ExtShare>,
    #[serde(default)]
    pub sample_paths: Vec<String>,
    #[serde(default)]
    pub neighbors: Vec<String>,
    #[serde(default)]
    pub parent_directory: Option<String>,
    #[serde(default)]
    pub related_application: Option<String>,
    #[serde(default)]
    pub scaffold_hint: Option<String>,
    #[serde(default)]
    pub protected: bool,
    #[serde(default)]
    pub deterministic_risk: String,
    #[serde(default)]
    pub evidence_hash: String,
    #[serde(default)]
    pub context: Vec<AdvisorContext>,
    #[serde(default)]
    pub history: Vec<AdvisorMessage>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AdvisorRiskLevel {
    Safe,
    Low,
    Medium,
    High,
    Protected,
    Unknown,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ResponseMode {
    StructuredJson,
    StructuredJsonWithoutResponseFormat,
    TextFallback,
}

fn default_language() -> String {
    "zh-CN".into()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AdvisorResponse {
    pub summary: String,
    pub category: String,
    pub risk_level: AdvisorRiskLevel,
    pub confidence: Confidence,
    pub can_delete_whole_directory: bool,
    #[serde(default)]
    pub safe_items: Vec<String>,
    #[serde(default)]
    pub keep_items: Vec<String>,
    #[serde(default)]
    pub possible_effects: Vec<String>,
    #[serde(default)]
    pub recommended_actions: Vec<String>,
    #[serde(default)]
    pub estimated_reclaimable_bytes: Option<u64>,
    pub requires_manual_review: bool,
    #[serde(default)]
    pub evidence_notes: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub suggested_scaffold: Option<String>,
    #[serde(default = "default_language")]
    pub response_language: String,
    #[serde(default)]
    pub structured_output: bool,
    #[serde(default = "default_response_mode")]
    pub response_mode: ResponseMode,
}

fn default_response_mode() -> ResponseMode {
    ResponseMode::TextFallback
}

#[derive(Clone, Debug)]
pub enum Provider {
    OpenAI {
        api_key: String,
        model: String,
        base_url: String,
    },
    Anthropic {
        api_key: String,
        model: String,
        base_url: String,
    },
    Ollama {
        base_url: String,
        model: String,
    },
    Gemini {
        api_key: String,
        model: String,
        base_url: String,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AdviceStyle {
    Conservative,
    Balanced,
    Aggressive,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionErrorKind {
    Network,
    Timeout,
    Auth,
    Endpoint,
    Model,
    RateLimit,
    Http,
    InvalidResponse,
    JsonParse,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdvisorConnectionTestResult {
    pub transport_ok: bool,
    pub auth_ok: bool,
    pub endpoint_ok: bool,
    pub model_ok: bool,
    pub response_received: bool,
    pub structured_output_ok: bool,
    pub latency_ms: u64,
    pub sanitized_error: Option<String>,
    pub error_kind: Option<ConnectionErrorKind>,
    pub response_mode: Option<ResponseMode>,
}

const SYSTEM: &str = "只依据所给元数据回答，不猜测；默认简体中文。仅返回 JSON，字段：summary,category,risk_level(safe|low|medium|high|protected|unknown),confidence(low|medium|high),can_delete_whole_directory,safe_items,keep_items,possible_effects,recommended_actions,estimated_reclaimable_bytes,requires_manual_review,evidence_notes,warnings,suggested_scaffold,response_language。保护路径和用户内容不可整体删除；safe_items 仅限主目录内相对路径；附加上下文只供分析；无证据时容量为 null。";

#[derive(Debug)]
struct AdvisorCallError {
    kind: ConnectionErrorKind,
    message: String,
}

impl fmt::Display for AdvisorCallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for AdvisorCallError {}

struct RawCompletion {
    content: String,
    mode: ResponseMode,
}

pub async fn advise(provider: &Provider, req: &AdvisorRequest) -> anyhow::Result<AdvisorResponse> {
    advise_with_options(
        provider,
        req,
        AdviceStyle::Conservative,
        Duration::from_secs(60),
    )
    .await
}

pub async fn advise_with_options(
    provider: &Provider,
    req: &AdvisorRequest,
    style: AdviceStyle,
    timeout: Duration,
) -> anyhow::Result<AdvisorResponse> {
    let client = reqwest::Client::builder().timeout(timeout).build()?;
    let completion = request_completion(&client, provider, req, style).await?;
    Ok(parse_response_with_mode(
        &completion.content,
        req,
        completion.mode,
    ))
}

pub async fn test_connection_with_options(
    provider: &Provider,
    req: &AdvisorRequest,
    style: AdviceStyle,
    timeout: Duration,
) -> AdvisorConnectionTestResult {
    let started = Instant::now();
    let client = match reqwest::Client::builder().timeout(timeout).build() {
        Ok(client) => client,
        Err(error) => {
            return failed_connection(
                ConnectionErrorKind::Network,
                sanitize_error(&error.to_string(), provider),
                started.elapsed(),
            )
        }
    };
    match request_completion(&client, provider, req, style).await {
        Ok(completion) => {
            let response = parse_response_with_mode(&completion.content, req, completion.mode);
            AdvisorConnectionTestResult {
                transport_ok: true,
                auth_ok: true,
                endpoint_ok: true,
                model_ok: true,
                response_received: true,
                structured_output_ok: response.structured_output,
                latency_ms: elapsed_ms(started.elapsed()),
                sanitized_error: (!response.structured_output)
                    .then(|| "服务已返回文本，但未通过结构化 JSON Schema 验证".into()),
                error_kind: (!response.structured_output).then_some(ConnectionErrorKind::JsonParse),
                response_mode: Some(response.response_mode),
            }
        }
        Err(error) => connection_from_error(error, started.elapsed()),
    }
}

fn failed_connection(
    kind: ConnectionErrorKind,
    message: String,
    elapsed: Duration,
) -> AdvisorConnectionTestResult {
    let transport_ok = !matches!(
        kind,
        ConnectionErrorKind::Network | ConnectionErrorKind::Timeout
    );
    AdvisorConnectionTestResult {
        transport_ok,
        auth_ok: transport_ok && kind != ConnectionErrorKind::Auth,
        endpoint_ok: transport_ok && kind != ConnectionErrorKind::Endpoint,
        model_ok: transport_ok && kind != ConnectionErrorKind::Model,
        response_received: false,
        structured_output_ok: false,
        latency_ms: elapsed_ms(elapsed),
        sanitized_error: Some(message),
        error_kind: Some(kind),
        response_mode: None,
    }
}

fn connection_from_error(
    error: AdvisorCallError,
    elapsed: Duration,
) -> AdvisorConnectionTestResult {
    failed_connection(error.kind, error.message, elapsed)
}

fn elapsed_ms(duration: Duration) -> u64 {
    duration.as_millis().min(u64::MAX as u128) as u64
}

async fn request_completion(
    client: &reqwest::Client,
    provider: &Provider,
    req: &AdvisorRequest,
    style: AdviceStyle,
) -> Result<RawCompletion, AdvisorCallError> {
    match provider {
        Provider::OpenAI {
            api_key,
            model,
            base_url,
        } => match request_openai(client, api_key, model, base_url, req, style, true).await {
            Err(error) if response_format_is_unsupported(&error) => {
                request_openai(client, api_key, model, base_url, req, style, false).await
            }
            result => result,
        },
        Provider::Anthropic {
            api_key,
            model,
            base_url,
        } => {
            let system = system_prompt(style);
            let prompt = user_prompt(req).map_err(invalid_response)?;
            let response = client
                .post(format!("{}/v1/messages", base_url.trim_end_matches('/')))
                .header("x-api-key", api_key)
                .header("anthropic-version", "2023-06-01")
                .json(&serde_json::json!({
                    "model": model,
                    "max_tokens": 2048,
                    "system": system,
                    "messages": [{"role":"user","content":prompt}]
                }))
                .send()
                .await
                .map_err(|error| request_error(error, provider))?;
            let body = response_body(response, provider).await?;
            let value: serde_json::Value = serde_json::from_str(&body).map_err(invalid_response)?;
            let content = value["content"]
                .as_array()
                .map(|blocks| {
                    blocks
                        .iter()
                        .filter(|block| block["type"] == "text")
                        .filter_map(|block| block["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("")
                })
                .filter(|content| !content.trim().is_empty())
                .ok_or_else(|| invalid_response("anthropic: missing text content"))?;
            Ok(RawCompletion {
                content,
                mode: ResponseMode::StructuredJson,
            })
        }
        Provider::Gemini {
            api_key,
            model,
            base_url,
        } => {
            let prompt = user_prompt(req).map_err(invalid_response)?;
            let response = client
                .post(format!(
                    "{}/v1beta/models/{}:generateContent?key={}",
                    base_url.trim_end_matches('/'),
                    model,
                    api_key
                ))
                .json(&serde_json::json!({
                    "systemInstruction":{"parts":[{"text":system_prompt(style)}]},
                    "contents":[{"role":"user","parts":[{"text":prompt}]}],
                    "generationConfig":{"responseMimeType":"application/json","temperature":0.2}
                }))
                .send()
                .await
                .map_err(|error| request_error(error, provider))?;
            let body = response_body(response, provider).await?;
            let value: serde_json::Value = serde_json::from_str(&body).map_err(invalid_response)?;
            let content = value["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .ok_or_else(|| invalid_response("gemini: missing response text"))?
                .to_string();
            Ok(RawCompletion {
                content,
                mode: ResponseMode::StructuredJson,
            })
        }
        Provider::Ollama { base_url, model } => {
            let prompt = user_prompt(req).map_err(invalid_response)?;
            let response = client
                .post(format!("{}/api/chat", base_url.trim_end_matches('/')))
                .json(&serde_json::json!({
                    "model":model,
                    "format":"json",
                    "stream":false,
                    "messages":[
                        {"role":"system","content":system_prompt(style)},
                        {"role":"user","content":prompt}
                    ]
                }))
                .send()
                .await
                .map_err(|error| request_error(error, provider))?;
            let body = response_body(response, provider).await?;
            let value: serde_json::Value = serde_json::from_str(&body).map_err(invalid_response)?;
            let content = value["message"]["content"]
                .as_str()
                .ok_or_else(|| invalid_response("ollama: missing message.content"))?
                .to_string();
            Ok(RawCompletion {
                content,
                mode: ResponseMode::StructuredJson,
            })
        }
    }
}

async fn request_openai(
    client: &reqwest::Client,
    api_key: &str,
    model: &str,
    base_url: &str,
    req: &AdvisorRequest,
    style: AdviceStyle,
    response_format: bool,
) -> Result<RawCompletion, AdvisorCallError> {
    let mut messages = vec![serde_json::json!({
        "role":"system",
        "content":system_prompt(style)
    })];
    let history = req
        .history
        .iter()
        .filter(|message| matches!(message.role.as_str(), "user" | "assistant"))
        .collect::<Vec<_>>();
    for message in history.iter().skip(history.len().saturating_sub(8)) {
        messages.push(serde_json::json!({"role":message.role,"content":message.content}));
    }
    messages.push(serde_json::json!({
        "role":"user",
        "content":user_prompt(req).map_err(invalid_response)?
    }));

    let mut body = serde_json::json!({
        "model":model,
        "messages":messages
    });
    if response_format {
        body["response_format"] = serde_json::json!({"type":"json_object"});
    }
    let response = client
        .post(openai_chat_completions_url(base_url).map_err(invalid_response)?)
        .bearer_auth(api_key)
        .json(&body)
        .send()
        .await
        .map_err(|error| {
            request_error(
                error,
                &Provider::OpenAI {
                    api_key: api_key.into(),
                    model: model.into(),
                    base_url: base_url.into(),
                },
            )
        })?;
    let body = response_body(
        response,
        &Provider::OpenAI {
            api_key: api_key.into(),
            model: model.into(),
            base_url: base_url.into(),
        },
    )
    .await?;
    let value: serde_json::Value = serde_json::from_str(&body).map_err(invalid_response)?;
    let content = value["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| invalid_response("openai: missing choices[0].message.content"))?
        .to_string();
    Ok(RawCompletion {
        content,
        mode: if response_format {
            ResponseMode::StructuredJson
        } else {
            ResponseMode::StructuredJsonWithoutResponseFormat
        },
    })
}

fn system_prompt(style: AdviceStyle) -> String {
    let style = match style {
        AdviceStyle::Conservative => "保守",
        AdviceStyle::Balanced => "平衡",
        AdviceStyle::Aggressive => "积极",
    };
    format!("{SYSTEM} 风格：{style}。")
}

fn user_prompt(req: &AdvisorRequest) -> Result<String, serde_json::Error> {
    let evidence = serde_json::json!({
        "primary":{
            "path":req.path,
            "size_bytes":req.size_bytes,
            "file_count":req.file_count,
            "child_count":req.child_count,
            "modified_time":req.modified_time,
            "top_extensions_by_bytes":req.top_extensions,
            "sample_paths":req.sample_paths,
            "neighbors":req.neighbors,
            "parent_directory":req.parent_directory,
            "related_application":req.related_application,
            "scaffold_hint":req.scaffold_hint,
            "protected":req.protected,
            "deterministic_risk":req.deterministic_risk,
            "evidence_hash":req.evidence_hash,
        },
        "context":req.context,
    });
    Ok(format!(
        "问题：{}\n证据：{}",
        req.question,
        serde_json::to_string(&evidence)?
    ))
}

async fn response_body(
    response: reqwest::Response,
    provider: &Provider,
) -> Result<String, AdvisorCallError> {
    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|error| request_error(error, provider))?;
    if status.is_success() {
        return Ok(body);
    }
    let sanitized = sanitize_error(&body, provider);
    let lower = sanitized.to_lowercase();
    let kind = match status.as_u16() {
        401 | 403 => ConnectionErrorKind::Auth,
        404 if lower.contains("model") => ConnectionErrorKind::Model,
        404 => ConnectionErrorKind::Endpoint,
        429 => ConnectionErrorKind::RateLimit,
        400 | 422 if lower.contains("model") && !lower.contains("response_format") => {
            ConnectionErrorKind::Model
        }
        _ => ConnectionErrorKind::Http,
    };
    Err(AdvisorCallError {
        kind,
        message: format!("HTTP {}: {}", status.as_u16(), sanitized),
    })
}

fn request_error(error: reqwest::Error, provider: &Provider) -> AdvisorCallError {
    AdvisorCallError {
        kind: if error.is_timeout() {
            ConnectionErrorKind::Timeout
        } else {
            ConnectionErrorKind::Network
        },
        message: sanitize_error(
            if error.is_timeout() {
                "AI 请求超时"
            } else {
                "无法连接 AI 服务"
            },
            provider,
        ),
    }
}

fn invalid_response(error: impl fmt::Display) -> AdvisorCallError {
    AdvisorCallError {
        kind: ConnectionErrorKind::InvalidResponse,
        message: format!("服务响应无效：{error}"),
    }
}

fn sanitize_error(message: &str, provider: &Provider) -> String {
    let secret = match provider {
        Provider::OpenAI { api_key, .. }
        | Provider::Anthropic { api_key, .. }
        | Provider::Gemini { api_key, .. } => Some(api_key.as_str()),
        Provider::Ollama { .. } => None,
    };
    let mut sanitized = message.replace(['\r', '\n', '\t'], " ");
    if let Some(secret) = secret.filter(|secret| !secret.is_empty()) {
        sanitized = sanitized.replace(secret, "[REDACTED]");
    }
    sanitized
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(320)
        .collect()
}

fn response_format_is_unsupported(error: &AdvisorCallError) -> bool {
    if error.kind != ConnectionErrorKind::Http {
        return false;
    }
    let message = error.message.to_lowercase();
    (message.contains("http 400") || message.contains("http 422"))
        && (message.contains("response_format") || message.contains("json_object"))
        && (message.contains("unsupported")
            || message.contains("not support")
            || message.contains("不支持"))
}

pub fn openai_chat_completions_url(base_url: &str) -> anyhow::Result<reqwest::Url> {
    let mut url = reqwest::Url::parse(base_url.trim())?;
    let path = url.path().trim_end_matches('/');
    let endpoint = if path.ends_with("/chat/completions") {
        path.to_string()
    } else if path.is_empty() {
        "/v1/chat/completions".to_string()
    } else {
        format!("{path}/chat/completions")
    };
    url.set_path(&endpoint);
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

pub fn parse_response(raw: &str, req: &AdvisorRequest) -> AdvisorResponse {
    parse_response_with_mode(raw, req, ResponseMode::StructuredJson)
}

fn parse_response_with_mode(
    raw: &str,
    req: &AdvisorRequest,
    successful_mode: ResponseMode,
) -> AdvisorResponse {
    let parsed = serde_json::from_str(raw)
        .or_else(|_| serde_json::from_str(strip_codefence(raw)))
        .or_else(|_| parse_embedded_response(raw));
    let response = match parsed {
        Ok(mut response) => {
            response.structured_output = true;
            response.response_mode = successful_mode;
            response
        }
        Err(_) => AdvisorResponse {
            summary: raw.trim().chars().take(500).collect(),
            category: "unknown".into(),
            risk_level: AdvisorRiskLevel::Unknown,
            confidence: Confidence::Low,
            can_delete_whole_directory: false,
            safe_items: Vec::new(),
            keep_items: Vec::new(),
            possible_effects: Vec::new(),
            recommended_actions: Vec::new(),
            estimated_reclaimable_bytes: None,
            requires_manual_review: true,
            evidence_notes: vec!["服务未返回可验证的结构化 JSON".into()],
            warnings: vec!["本次结果仅作为文字参考".into()],
            suggested_scaffold: None,
            response_language: "zh-CN".into(),
            structured_output: false,
            response_mode: ResponseMode::TextFallback,
        },
    };
    clamp_response(response, req)
}

fn parse_embedded_response(raw: &str) -> Result<AdvisorResponse, serde_json::Error> {
    for (offset, character) in raw.char_indices() {
        if character != '{' {
            continue;
        }
        if let Some(Ok(response)) = serde_json::Deserializer::from_str(&raw[offset..])
            .into_iter::<AdvisorResponse>()
            .next()
        {
            return Ok(response);
        }
    }
    serde_json::from_str(raw)
}

fn clamp_response(mut response: AdvisorResponse, req: &AdvisorRequest) -> AdvisorResponse {
    if let Some(bytes) = response.estimated_reclaimable_bytes {
        response.estimated_reclaimable_bytes = Some(bytes.min(req.size_bytes));
    }
    if !response.structured_output {
        response.risk_level = AdvisorRiskLevel::Unknown;
        response.can_delete_whole_directory = false;
        response.safe_items.clear();
        response.estimated_reclaimable_bytes = None;
        response.requires_manual_review = true;
    }

    let path = req.path.replace('/', "\\").to_lowercase();
    let user_content = response.category == "user_content"
        || [
            "\\documents",
            "\\pictures",
            "\\desktop",
            "\\music",
            "\\videos",
            "\\downloads",
        ]
        .iter()
        .any(|segment| path.contains(segment));
    if req.protected || req.deterministic_risk == "protected" {
        response.risk_level = AdvisorRiskLevel::Protected;
        response.can_delete_whole_directory = false;
        response.safe_items.clear();
        response.estimated_reclaimable_bytes = None;
        response.requires_manual_review = true;
    } else if user_content {
        response.risk_level = AdvisorRiskLevel::High;
        response.can_delete_whole_directory = false;
        response.requires_manual_review = true;
    }
    response
}

fn strip_codefence(value: &str) -> &str {
    let value = value.trim();
    let value = value.strip_prefix("```json").unwrap_or(value);
    let value = value.strip_prefix("```").unwrap_or(value);
    value.strip_suffix("```").unwrap_or(value).trim()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn request(path: &str) -> AdvisorRequest {
        AdvisorRequest {
            question: "这个文件夹能删吗？".into(),
            path: path.into(),
            size_bytes: 42,
            file_count: 3,
            child_count: 1,
            modified_time: None,
            top_extensions: Vec::new(),
            sample_paths: vec![format!("{path}\\a.tmp")],
            neighbors: vec!["sibling".into()],
            parent_directory: None,
            related_application: None,
            scaffold_hint: None,
            protected: false,
            deterministic_risk: "unknown".into(),
            evidence_hash: "hash".into(),
            context: Vec::new(),
            history: Vec::new(),
        }
    }

    fn structured_content() -> String {
        serde_json::json!({
            "summary":"可再生缓存",
            "category":"app_cache",
            "risk_level":"low",
            "confidence":"high",
            "can_delete_whole_directory":false,
            "safe_items":["a.tmp"],
            "keep_items":[],
            "possible_effects":["首次启动变慢"],
            "recommended_actions":["先预览"],
            "estimated_reclaimable_bytes":40,
            "requires_manual_review":false,
            "evidence_notes":["样本为 tmp"],
            "warnings":[],
            "suggested_scaffold":null,
            "response_language":"zh-CN"
        })
        .to_string()
    }

    struct ScriptedResponse {
        status: &'static str,
        body: String,
        delay: Duration,
    }

    async fn scripted_server(
        responses: Vec<ScriptedResponse>,
    ) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let captured = requests.clone();
        let server = tokio::spawn(async move {
            for response in responses {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request_bytes = vec![0_u8; 65_536];
                let size = socket.read(&mut request_bytes).await.unwrap();
                captured
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&request_bytes[..size]).into_owned());
                if !response.delay.is_zero() {
                    tokio::time::sleep(response.delay).await;
                }
                let wire = format!(
                    "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response.status,
                    response.body.len(),
                    response.body
                );
                socket.write_all(wire.as_bytes()).await.unwrap();
            }
        });
        (format!("http://{address}"), requests, server)
    }

    fn openai(base_url: String) -> Provider {
        Provider::OpenAI {
            api_key: "test-only-secret".into(),
            model: "test-model".into(),
            base_url,
        }
    }

    fn openai_envelope(content: impl Into<String>) -> String {
        serde_json::json!({"choices":[{"message":{"content":content.into()}}]}).to_string()
    }

    #[test]
    fn openai_urls_are_normalized_without_duplicate_paths() {
        assert_eq!(
            openai_chat_completions_url("https://example.test")
                .unwrap()
                .as_str(),
            "https://example.test/v1/chat/completions"
        );
        assert_eq!(
            openai_chat_completions_url("https://example.test/v1/")
                .unwrap()
                .as_str(),
            "https://example.test/v1/chat/completions"
        );
        assert_eq!(
            openai_chat_completions_url("https://example.test/v1/chat/completions")
                .unwrap()
                .as_str(),
            "https://example.test/v1/chat/completions"
        );
    }

    #[test]
    fn advisor_prompts_stay_compact() {
        let system = system_prompt(AdviceStyle::Conservative);
        let user = user_prompt(&request("C:\\Cache")).unwrap();

        assert!(
            system.chars().count() <= 600,
            "system prompt grew to {} chars",
            system.chars().count()
        );
        assert!(
            !user.contains("\n  \""),
            "directory evidence must use compact JSON"
        );
    }

    #[test]
    fn advisor_prompt_includes_selected_file_and_directory_context() {
        let mut req = request("C:\\Cache");
        req.context = vec![
            AdvisorContext {
                path: "C:\\Logs".into(),
                kind: "directory".into(),
                size_bytes: 12,
                file_count: 2,
                child_count: 0,
                modified_time: None,
                top_extensions: Vec::new(),
                sample_paths: vec!["C:\\Logs\\app.log".into()],
                related_application: None,
                protected: false,
                deterministic_risk: "low".into(),
                evidence_hash: "logs-hash".into(),
            },
            AdvisorContext {
                path: "C:\\readme.txt".into(),
                kind: "file".into(),
                size_bytes: 5,
                file_count: 1,
                child_count: 0,
                modified_time: None,
                top_extensions: Vec::new(),
                sample_paths: Vec::new(),
                related_application: None,
                protected: false,
                deterministic_risk: "unknown".into(),
                evidence_hash: "file-hash".into(),
            },
        ];

        let prompt = user_prompt(&req).unwrap();
        assert!(prompt.contains("C:\\\\Logs"));
        assert!(prompt.contains("C:\\\\readme.txt"));
        assert!(prompt.chars().count() < 2_000);
    }

    #[test]
    fn plain_text_is_reference_only_and_never_creates_cleanup_scope() {
        let response = parse_response("用途暂时不明确，请先人工确认。", &request("C:\\Mystery"));

        assert!(!response.structured_output);
        assert_eq!(response.risk_level, AdvisorRiskLevel::Unknown);
        assert!(!response.can_delete_whole_directory);
        assert!(response.requires_manual_review);
        assert!(response.safe_items.is_empty());
        assert!(response.estimated_reclaimable_bytes.is_none());
    }

    #[test]
    fn structured_json_is_extracted_from_preamble_and_code_fence() {
        for raw in [
            format!("分析如下\n{}\n完成", structured_content()),
            format!("```json\n{}\n```", structured_content()),
        ] {
            let response = parse_response(&raw, &request("C:\\Cache"));
            assert!(response.structured_output);
            assert_eq!(response.summary, "可再生缓存");
            assert_eq!(response.risk_level, AdvisorRiskLevel::Low);
        }
    }

    #[test]
    fn estimates_are_clamped_and_user_content_cannot_be_whole_directory() {
        let raw = structured_content()
            .replace(
                "\"estimated_reclaimable_bytes\":40",
                "\"estimated_reclaimable_bytes\":9999",
            )
            .replace(
                "\"can_delete_whole_directory\":false",
                "\"can_delete_whole_directory\":true",
            );
        let response = parse_response(&raw, &request("C:\\Users\\alex\\Documents"));

        assert_eq!(response.estimated_reclaimable_bytes, Some(42));
        assert!(!response.can_delete_whole_directory);
        assert_eq!(response.risk_level, AdvisorRiskLevel::High);
    }

    #[tokio::test]
    async fn strict_connection_test_rejects_plain_text_success() {
        let (base_url, _, server) = scripted_server(vec![ScriptedResponse {
            status: "200 OK",
            body: openai_envelope("这是纯文本回复"),
            delay: Duration::ZERO,
        }])
        .await;
        let result = test_connection_with_options(
            &openai(base_url),
            &request("C:\\Cache"),
            AdviceStyle::Conservative,
            Duration::from_secs(2),
        )
        .await;

        assert!(result.transport_ok);
        assert!(result.response_received);
        assert!(!result.structured_output_ok);
        assert_eq!(result.error_kind, Some(ConnectionErrorKind::JsonParse));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn unsupported_response_format_retries_once_without_the_parameter() {
        let (base_url, requests, server) = scripted_server(vec![
            ScriptedResponse {
                status: "400 Bad Request",
                body: r#"{"error":{"message":"response_format json_object is not supported"}}"#
                    .into(),
                delay: Duration::ZERO,
            },
            ScriptedResponse {
                status: "200 OK",
                body: openai_envelope(structured_content()),
                delay: Duration::ZERO,
            },
        ])
        .await;
        let response = advise_with_options(
            &openai(base_url),
            &request("C:\\Cache"),
            AdviceStyle::Conservative,
            Duration::from_secs(2),
        )
        .await
        .unwrap();

        assert!(response.structured_output);
        assert_eq!(
            response.response_mode,
            ResponseMode::StructuredJsonWithoutResponseFormat
        );
        server.await.unwrap();
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[0].contains("response_format"));
        assert!(!requests[1].contains("response_format"));
    }

    #[tokio::test]
    async fn connection_errors_are_classified() {
        for (status, body, expected) in [
            ("401 Unauthorized", "{}", ConnectionErrorKind::Auth),
            ("404 Not Found", "{}", ConnectionErrorKind::Endpoint),
            (
                "404 Not Found",
                "{\"error\":\"model missing\"}",
                ConnectionErrorKind::Model,
            ),
            (
                "429 Too Many Requests",
                "{}",
                ConnectionErrorKind::RateLimit,
            ),
        ] {
            let (base_url, _, server) = scripted_server(vec![ScriptedResponse {
                status,
                body: body.into(),
                delay: Duration::ZERO,
            }])
            .await;
            let result = test_connection_with_options(
                &openai(base_url),
                &request("C:\\Cache"),
                AdviceStyle::Conservative,
                Duration::from_secs(2),
            )
            .await;
            assert_eq!(result.error_kind, Some(expected));
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn timeout_is_classified_without_leaking_the_api_key() {
        let (base_url, _, server) = scripted_server(vec![ScriptedResponse {
            status: "200 OK",
            body: openai_envelope(structured_content()),
            delay: Duration::from_millis(200),
        }])
        .await;
        let result = test_connection_with_options(
            &openai(base_url),
            &request("C:\\Cache"),
            AdviceStyle::Conservative,
            Duration::from_millis(30),
        )
        .await;

        assert_eq!(result.error_kind, Some(ConnectionErrorKind::Timeout));
        assert!(!result.transport_ok);
        assert!(!result
            .sanitized_error
            .as_deref()
            .unwrap_or_default()
            .contains("test-only-secret"));
        server.abort();
    }

    #[tokio::test]
    async fn only_the_latest_eight_history_messages_are_sent() {
        let (base_url, requests, server) = scripted_server(vec![ScriptedResponse {
            status: "200 OK",
            body: openai_envelope(structured_content()),
            delay: Duration::ZERO,
        }])
        .await;
        let mut req = request("C:\\Cache");
        req.history = (0..12)
            .map(|index| AdvisorMessage {
                role: if index % 2 == 0 { "user" } else { "assistant" }.into(),
                content: format!("history-{index}"),
            })
            .collect();
        advise_with_options(
            &openai(base_url),
            &req,
            AdviceStyle::Balanced,
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        server.await.unwrap();
        let request = &requests.lock().unwrap()[0];
        assert!(!request.contains("history-3"));
        assert!(request.contains("history-4"));
        assert!(request.contains("history-11"));
    }
}
