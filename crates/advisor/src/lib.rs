//! AI advisor: provider-agnostic, JSON-mode structured output.
//!
//! Sends only directory metadata and sample paths — never file contents.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtShare {
    pub ext: String,
    pub share: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdvisorRequest {
    #[serde(default)]
    pub question: Option<String>,
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub top_extensions: Vec<ExtShare>,
    pub sample_paths: Vec<String>,
    pub neighbors: Vec<String>,
    pub scaffold_hint: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AdvisorResponse {
    pub what: String,
    pub category: String,
    pub safe_to_delete: bool,
    pub risk: String,
    pub action: String,
    pub reasoning: String,
    #[serde(default)]
    pub needs_inspection: bool,
    #[serde(default)]
    pub suggested_scaffold: Option<String>,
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

const SYSTEM: &str = r#"You are Pinkbin's local file advisor. Given a folder's metadata, decide what it is and whether it can be cleaned. Reply in strict JSON ONLY, matching this schema exactly:

{
  "what": "string",
  "category": "browser_cache|app_cache|package_cache|build_artifact|game_data|user_content|system|model_weights|unknown",
  "safe_to_delete": true|false,
  "risk": "low|medium|high",
  "action": "keep|recycle|custom",
  "reasoning": "short string, one sentence",
  "needs_inspection": true|false,
  "suggested_scaffold": "string or null"
}

Rules:
- Be conservative. If uncertain, set needs_inspection=true and action="keep".
- "user_content" (Documents/Pictures/Music/Source code) is never safe_to_delete.
- "model_weights" (HuggingFace, Ollama models) is medium risk: deletable but expensive to redownload.
- Do not include any prose outside the JSON object."#;

pub async fn advise(provider: &Provider, req: &AdvisorRequest) -> anyhow::Result<AdvisorResponse> {
    advise_with_options(
        provider,
        req,
        AdviceStyle::Conservative,
        std::time::Duration::from_secs(60),
    )
    .await
}

pub async fn advise_with_options(
    provider: &Provider,
    req: &AdvisorRequest,
    style: AdviceStyle,
    timeout: std::time::Duration,
) -> anyhow::Result<AdvisorResponse> {
    let client = reqwest::Client::builder().timeout(timeout).build()?;
    let user_prompt = serde_json::to_string_pretty(req)?;
    let style_prompt = match style {
        AdviceStyle::Conservative => "Style: conservative. Prefer keeping data when uncertain.",
        AdviceStyle::Balanced => "Style: balanced. Separate renewable cache from user data.",
        AdviceStyle::Aggressive => {
            "Style: aggressive about renewable cache, but never relax system or user-data safety."
        }
    };
    let system_prompt = format!("{SYSTEM}\n\n{style_prompt}");

    let raw = match provider {
        Provider::OpenAI {
            api_key,
            model,
            base_url,
        } => {
            let body = serde_json::json!({
                "model": model,
                "response_format": { "type": "json_object" },
                "messages": [
                    { "role": "system", "content": system_prompt },
                    { "role": "user",   "content": user_prompt }
                ]
            });
            let r = client
                .post(openai_chat_completions_url(base_url)?)
                .bearer_auth(api_key)
                .json(&body)
                .send()
                .await
                .map_err(request_error)?
                .error_for_status()?;
            let v: serde_json::Value = r.json().await?;
            v["choices"][0]["message"]["content"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("openai: missing message.content"))?
                .to_string()
        }
        Provider::Anthropic {
            api_key,
            model,
            base_url,
        } => {
            let body = serde_json::json!({
                "model": model,
                "max_tokens": 2048,
                "system": system_prompt,
                "messages": [{ "role": "user", "content": user_prompt }]
            });
            let r = client
                .post(format!("{}/v1/messages", base_url.trim_end_matches('/')))
                .header("x-api-key", api_key)
                .header("anthropic-version", "2023-06-01")
                .json(&body)
                .send()
                .await
                .map_err(request_error)?
                .error_for_status()?;
            let v: serde_json::Value = r.json().await?;
            // extended-thinking 模型先返 {type:"thinking",...} 再返 {type:"text",...},
            // 不能假设 content[0] 是 text；遍历 content 数组拼所有 text block。
            let text = v["content"]
                .as_array()
                .map(|blocks| {
                    blocks
                        .iter()
                        .filter(|b| b["type"] == "text")
                        .filter_map(|b| b["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("")
                })
                .unwrap_or_default();
            if text.trim().is_empty() {
                let stop = v["stop_reason"].as_str().unwrap_or("unknown");
                if stop == "max_tokens" {
                    anyhow::bail!(
                        "anthropic: 没拿到 text block (stop_reason=max_tokens) — 模型在 thinking 阶段被截断, 把 max_tokens 调大重试"
                    );
                }
                anyhow::bail!("anthropic: 没拿到 text block (stop_reason={stop})");
            }
            text
        }
        Provider::Gemini {
            api_key,
            model,
            base_url,
        } => {
            let body = serde_json::json!({
                "systemInstruction": { "parts": [{ "text": system_prompt }] },
                "contents": [{ "role": "user", "parts": [{ "text": user_prompt }] }],
                "generationConfig": {
                    "responseMimeType": "application/json",
                    "temperature": 0.2
                }
            });
            let url = format!(
                "{}/v1beta/models/{}:generateContent?key={}",
                base_url.trim_end_matches('/'),
                model,
                api_key
            );
            let r = client
                .post(url)
                .json(&body)
                .send()
                .await
                .map_err(request_error)?
                .error_for_status()?;
            let v: serde_json::Value = r.json().await?;
            v["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .ok_or_else(|| {
                    anyhow::anyhow!("gemini: missing candidates[0].content.parts[0].text")
                })?
                .to_string()
        }
        Provider::Ollama { base_url, model } => {
            let body = serde_json::json!({
                "model": model,
                "format": "json",
                "stream": false,
                "messages": [
                    { "role": "system", "content": system_prompt },
                    { "role": "user",   "content": user_prompt }
                ]
            });
            let r = client
                .post(format!("{}/api/chat", base_url.trim_end_matches('/')))
                .json(&body)
                .send()
                .await
                .map_err(request_error)?
                .error_for_status()?;
            let v: serde_json::Value = r.json().await?;
            v["message"]["content"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("ollama: missing message.content"))?
                .to_string()
        }
    };

    Ok(parse_response(&raw, req))
}

fn openai_chat_completions_url(base_url: &str) -> anyhow::Result<reqwest::Url> {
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

fn request_error(error: reqwest::Error) -> anyhow::Error {
    if error.is_timeout() {
        anyhow::anyhow!("AI request timed out")
    } else {
        error.into()
    }
}

pub fn parse_response(raw: &str, req: &AdvisorRequest) -> AdvisorResponse {
    let parsed = serde_json::from_str(raw)
        .or_else(|_| serde_json::from_str(strip_codefence(raw)))
        .or_else(|_| parse_embedded_response(raw))
        .unwrap_or_else(|_| AdvisorResponse {
            what: "AI 返回了非结构化说明".into(),
            category: "unknown".into(),
            safe_to_delete: false,
            risk: "medium".into(),
            action: "keep".into(),
            reasoning: raw.trim().chars().take(500).collect(),
            needs_inspection: true,
            suggested_scaffold: None,
        });
    clamp_response(parsed, req)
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
    let path = req.path.replace('/', "\\").to_lowercase();
    let is_user_content = response.category == "user_content"
        || [
            "\\documents",
            "\\pictures",
            "\\desktop",
            "\\music",
            "\\videos",
        ]
        .iter()
        .any(|segment| path.contains(segment));
    let is_system = response.category == "system"
        || path.contains("\\windows")
        || path.contains("\\program files")
        || path.contains("\\system volume information")
        || path.contains("\\$recycle.bin");

    if is_user_content || is_system {
        response.safe_to_delete = false;
        response.risk = "high".into();
        response.action = "keep".into();
        response.needs_inspection = true;
    } else {
        if !matches!(response.risk.as_str(), "low" | "medium" | "high") {
            response.risk = "medium".into();
        }
        if response.action == "delete" {
            response.action = if response.safe_to_delete {
                "recycle".into()
            } else {
                "keep".into()
            };
        }
        if !response.safe_to_delete {
            response.action = "keep".into();
        }
    }
    response
}

fn strip_codefence(s: &str) -> &str {
    let s = s.trim();
    let s = s.strip_prefix("```json").unwrap_or(s);
    let s = s.strip_prefix("```").unwrap_or(s);
    s.strip_suffix("```").unwrap_or(s).trim()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn request(path: &str) -> AdvisorRequest {
        AdvisorRequest {
            question: None,
            path: path.into(),
            size_bytes: 42,
            file_count: 3,
            top_extensions: Vec::new(),
            sample_paths: Vec::new(),
            neighbors: Vec::new(),
            scaffold_hint: None,
        }
    }

    async fn response_server(status: &str, body: String) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let status = status.to_string();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 8192];
            let _ = socket.read(&mut request).await;
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        (format!("http://{address}"), server)
    }

    fn openai(base_url: String) -> Provider {
        Provider::OpenAI {
            api_key: "test-only".into(),
            model: "test".into(),
            base_url,
        }
    }

    #[test]
    fn openai_root_base_url_uses_v1_chat_completions() {
        let url = openai_chat_completions_url("https://example.test").unwrap();

        assert_eq!(url.as_str(), "https://example.test/v1/chat/completions");
    }

    #[test]
    fn openai_v1_base_url_is_not_duplicated() {
        let url = openai_chat_completions_url("https://example.test/v1/").unwrap();

        assert_eq!(url.as_str(), "https://example.test/v1/chat/completions");
    }

    #[test]
    fn openai_prefixed_base_url_preserves_its_prefix() {
        let url = openai_chat_completions_url("https://example.test/gateway/").unwrap();

        assert_eq!(
            url.as_str(),
            "https://example.test/gateway/chat/completions"
        );
    }

    #[test]
    fn openai_full_endpoint_is_not_duplicated() {
        let url = openai_chat_completions_url("https://example.test/v1/chat/completions").unwrap();

        assert_eq!(url.as_str(), "https://example.test/v1/chat/completions");
    }

    #[test]
    fn plain_text_falls_back_to_a_conservative_structured_response() {
        let response = parse_response("用途暂时不明确，请先人工确认。", &request("C:\\Mystery"));

        assert!(!response.safe_to_delete);
        assert_eq!(response.action, "keep");
        assert_eq!(response.risk, "medium");
        assert!(response.needs_inspection);
    }

    #[test]
    fn structured_json_is_extracted_from_compatible_provider_preamble() {
        let raw = r#"I'll inspect this conservatively.
        {"what":"renewable dependency cache","category":"cache","safe_to_delete":true,
        "risk":"low","action":"recycle","reasoning":"can be restored by reinstalling dependencies",
        "needs_inspection":false,"suggested_scaffold":null}
        Extra provider text."#;

        let response = parse_response(raw, &request("C:\\project\\node_modules"));

        assert_eq!(response.what, "renewable dependency cache");
        assert!(response.safe_to_delete);
        assert_eq!(response.action, "recycle");
        assert!(!response.needs_inspection);
    }

    #[test]
    fn unsafe_ai_actions_are_clamped_before_returning() {
        let raw = r#"{
            "what":"user files","category":"user_content","safe_to_delete":true,
            "risk":"low","action":"delete","reasoning":"delete all","needs_inspection":false
        }"#;
        let response = parse_response(raw, &request("C:\\Users\\alex\\Documents"));

        assert!(!response.safe_to_delete);
        assert_eq!(response.action, "keep");
        assert_eq!(response.risk, "high");
        assert!(response.needs_inspection);
    }

    #[tokio::test]
    async fn openai_compatible_timeout_is_enforced() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (_socket, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_millis(250)).await;
        });
        let provider = Provider::OpenAI {
            api_key: "test-only".into(),
            model: "test".into(),
            base_url: format!("http://{address}"),
        };

        let error = advise_with_options(
            &provider,
            &request("C:\\Cache"),
            AdviceStyle::Conservative,
            Duration::from_millis(40),
        )
        .await
        .unwrap_err();

        assert!(error.to_string().to_lowercase().contains("timed out"));
        server.abort();
    }

    #[tokio::test]
    async fn openai_compatible_structured_success_is_parsed() {
        let content = serde_json::json!({
            "what": "renewable cache",
            "category": "app_cache",
            "safe_to_delete": true,
            "risk": "low",
            "action": "delete",
            "reasoning": "can be regenerated",
            "needs_inspection": false
        })
        .to_string();
        let body = serde_json::json!({
            "choices": [{ "message": { "content": content } }]
        })
        .to_string();
        let (base_url, server) = response_server("200 OK", body).await;

        let response = advise_with_options(
            &openai(base_url),
            &request("C:\\SafeCache"),
            AdviceStyle::Balanced,
            Duration::from_secs(2),
        )
        .await
        .unwrap();

        assert!(response.safe_to_delete);
        assert_eq!(response.action, "recycle");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn openai_compatible_http_error_is_returned() {
        let (base_url, server) = response_server("500 Internal Server Error", "{}".into()).await;

        let error = advise_with_options(
            &openai(base_url),
            &request("C:\\SafeCache"),
            AdviceStyle::Conservative,
            Duration::from_secs(2),
        )
        .await
        .unwrap_err();

        assert!(error.to_string().contains("500"));
        server.await.unwrap();
    }
}
