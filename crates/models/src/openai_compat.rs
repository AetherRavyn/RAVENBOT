//! Generic OpenAI-compatible provider.
//!
//! Used by DeepSeek, Groq, Together, Perplexity, Mistral, Gemini (OpenAI variant),
//! and any future provider that speaks the OpenAI Chat Completions wire format.

use async_trait::async_trait;
use ravenbot_core::ModelProvider;
use serde::{Deserialize, Serialize};

use super::{
    citations, streaming, DeltaCallback, Message, ModelError, ModelProviderTrait, ModelResponse,
    StreamAccumulator, StreamChunk, ToolDefinition, Usage,
};

pub struct OpenAiCompatibleProvider {
    api_key: Option<String>,
    model_id: String,
    base_url: String,
    provider: ModelProvider,
    referer: Option<String>,
    headers: std::collections::HashMap<String, String>,
}

impl OpenAiCompatibleProvider {
    pub fn new(
        api_key: Option<String>,
        base_url: impl Into<String>,
        default_model: impl Into<String>,
        provider: ModelProvider,
    ) -> Self {
        Self {
            api_key,
            model_id: default_model.into(),
            base_url: base_url.into(),
            provider,
            referer: None,
            headers: std::collections::HashMap::new(),
        }
    }

    pub fn with_referer(mut self, referer: impl Into<String>) -> Self {
        self.referer = Some(referer.into());
        self
    }

    pub fn with_headers(mut self, headers: std::collections::HashMap<String, String>) -> Self {
        self.headers = headers;
        self
    }

    pub fn with_model(mut self, model_id: impl Into<String>) -> Self {
        self.model_id = model_id.into();
        self
    }

    async fn send_chat(
        &self,
        messages: &[Message],
        tools: &[ToolDefinition],
        temperature: f32,
        max_tokens: u32,
        stream: bool,
        on_delta: Option<&DeltaCallback>,
        _enable_reasoning: bool,
    ) -> Result<ModelResponse, ModelError> {
        // Shared OpenAI-compat path (DeepSeek/Groq/Gemini/Mistral/Together/
        // Perplexity/Cohere): clamp to 0..=2 so strict gateways 400 less.
        let temperature = temperature.clamp(0.0, 2.0);
        let api_key = self.api_key.as_ref().ok_or_else(|| {
            ModelError::Auth(format!(
                "{} API key not configured",
                self.provider.display_name()
            ))
        })?;

        let chat_messages: Vec<ChatMessage> = messages
            .iter()
            .map(|m| ChatMessage {
                role: m.role.clone(),
                content: m.openai_content(),
                tool_calls: m.openai_tool_calls(),
                tool_call_id: m.tool_call_id.clone(),
                name: m.name.clone(),
            })
            .collect();

        let tools_param = if tools.is_empty() {
            None
        } else {
            Some(
                tools
                    .iter()
                    .map(|t| ToolParam {
                        tool_type: "function".to_string(),
                        function: FunctionParam {
                            name: t.name.clone(),
                            description: t.description.clone(),
                            parameters: t.parameters.clone(),
                        },
                    })
                    .collect(),
            )
        };

        let request = ChatRequest {
            model: self.model_id.clone(),
            messages: chat_messages,
            tools: tools_param,
            temperature,
            max_tokens,
            stream,
            stream_options: if stream {
                Some(StreamOptions {
                    include_usage: true,
                })
            } else {
                None
            },
        };

        let mut req_builder = self
            .client()
            .post(format!("{}/chat/completions", self.base_url))
            .header("Authorization", format!("Bearer {}", api_key))
            .json(&request);

        if let Some(ref r) = self.referer {
            req_builder = req_builder.header("HTTP-Referer", r);
        }

        // Apply custom headers (e.g. x-opencode-session for OpenCode Go).
        //
        // OpenCode Go asks every harness to send a stable session id so it can
        // route and cache a conversation. A custom provider can supply its own
        // header; the built-in Go provider gets one automatically, once per
        // process, rather than once per request (a fresh id on every model call
        // would defeat the caching the header exists for).
        let mut applied_headers = self.headers.clone();
        if self.provider == ModelProvider::OpenCodeGo
            && !applied_headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("x-opencode-session"))
        {
            applied_headers.insert(
                "x-opencode-session".to_string(),
                opencode_session_id().to_string(),
            );
        }
        for (k, v) in &applied_headers {
            req_builder = req_builder.header(k, v);
        }

        let response = req_builder.send().await.map_err(ModelError::Http)?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(ModelError::Provider(format!(
                "API error {}: {}",
                status, body
            )));
        }

        let provider_name = format!("{:?}", self.provider).to_ascii_lowercase();
        if let Some(on_delta) = on_delta {
            let mut acc = StreamAccumulator::new();
            let mut completed = false;
            let saw_done = streaming::consume_sse(response, |json| {
                acc.push_citations(json, &provider_name);
                if json
                    .get("choices")
                    .and_then(|choices| choices.get(0))
                    .and_then(|choice| choice.get("finish_reason"))
                    .and_then(|reason| reason.as_str())
                    .is_some()
                {
                    completed = true;
                }
                if let Some(usage) = json.get("usage") {
                    let input = usage
                        .get("prompt_tokens")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    let output = usage
                        .get("completion_tokens")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    if input > 0 || output > 0 {
                        acc.set_usage(input, output);
                    }
                }
                if let Some(choice) = json.get("choices").and_then(|c| c.get(0)) {
                    if let Some(delta) = choice.get("delta") {
                        if let Some(text) = streaming::openai_content_text(delta.get("content")) {
                            if !text.is_empty() {
                                acc.push_text(&text);
                                on_delta(StreamChunk::Text(&text));
                            }
                        }
                        // Reasoning, on its own tagged channel. `enable_reasoning`
                        // used to be ignored outright here, so a model that thought
                        // out loud had its thinking discarded.
                        let reasoning = streaming::openai_reasoning_delta(delta);
                        if !reasoning.is_empty() {
                            acc.push_reasoning(reasoning);
                            on_delta(StreamChunk::Reasoning(reasoning));
                        }
                        if let Some(tc) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                            for chunk in tc {
                                let func = chunk.get("function");
                                acc.push_tool_call_delta(
                                    chunk
                                        .get("index")
                                        .and_then(|v| v.as_u64())
                                        .map(|v| v as usize),
                                    chunk.get("id").and_then(|v| v.as_str()),
                                    func.and_then(|f| f.get("name")).and_then(|v| v.as_str()),
                                    func.and_then(|f| f.get("arguments"))
                                        .and_then(|v| v.as_str()),
                                );
                            }
                        }
                    }
                }
                Ok(())
            })
            .await
            .map_err(|error| streaming::preserve_stream_error(error, &acc))?;
            if !completed && !saw_done {
                return Err(ModelError::IncompleteStream {
                    partial: acc.content().to_string(),
                    sources: acc.sources().to_vec(),
                    citation_anchors: acc.citation_anchors(),
                });
            }
            Ok(acc.finish())
        } else {
            let raw: serde_json::Value = response.json().await.map_err(ModelError::Http)?;
            let chat_response: ChatResponse =
                serde_json::from_value(raw.clone()).map_err(ModelError::Serialization)?;
            let choice = chat_response
                .choices
                .first()
                .ok_or_else(|| ModelError::Provider("No response choices".to_string()))?;

            let tool_calls = choice
                .message
                .tool_calls
                .as_ref()
                .unwrap_or(&vec![])
                .iter()
                .filter_map(|tc| {
                    let args = serde_json::from_str(&tc.function.arguments).ok()?;
                    Some(super::ToolCall {
                        name: tc.function.name.clone(),
                        arguments: args,
                        id: tc.id.clone(),
                    })
                })
                .collect();

            let usage = chat_response
                .usage
                .as_ref()
                .map(|u| Usage {
                    input_tokens: u.prompt_tokens,
                    output_tokens: u.completion_tokens,
                    ..Usage::default()
                })
                .unwrap_or(Usage {
                    input_tokens: 0,
                    output_tokens: 0,
                    ..Usage::default()
                });

            let content = streaming::openai_content_text(choice.message.content.as_ref());
            let sources = citations::extract_citations(&raw, &provider_name);
            let citation_anchors = citations::normalize_openai_citation_anchors(
                content.as_deref().unwrap_or(""),
                &sources,
                &citations::extract_openai_citation_anchors(&raw),
            );

            Ok(ModelResponse {
                content,
                tool_calls,
                usage,
                reasoning: None,
                sources,
                citation_anchors,
            })
        }
    }

    fn client(&self) -> reqwest::Client {
        crate::http_client()
    }
}

#[async_trait]
impl ModelProviderTrait for OpenAiCompatibleProvider {
    fn provider_type(&self) -> ModelProvider {
        self.provider.clone()
    }

    async fn complete(
        &self,
        messages: &[Message],
        tools: &[ToolDefinition],
        temperature: f32,
        max_tokens: u32,
    ) -> Result<ModelResponse, ModelError> {
        self.send_chat(messages, tools, temperature, max_tokens, false, None, false)
            .await
    }

    async fn complete_stream(
        &self,
        messages: &[Message],
        tools: &[ToolDefinition],
        temperature: f32,
        max_tokens: u32,
        on_delta: DeltaCallback,
        enable_reasoning: bool,
    ) -> Result<ModelResponse, ModelError> {
        self.send_chat(
            messages,
            tools,
            temperature,
            max_tokens,
            true,
            Some(&on_delta),
            enable_reasoning,
        )
        .await
    }

    fn with_model(mut self: Box<Self>, model_id: String) -> Box<dyn ModelProviderTrait> {
        self.model_id = model_id;
        Box::new(*self)
    }

    async fn health_check(&self) -> Result<bool, ModelError> {
        let api_key = match &self.api_key {
            Some(key) => key,
            None => return Ok(false),
        };

        // Go's chat base (`…/go/openai/v1`) does not serve `/models`; the
        // unified model list lives one level up at `…/go/v1`. A health check
        // that 404s on a working key would report the provider as down.
        let base = if self.provider == ModelProvider::OpenCodeGo {
            "https://opencode.ai/inference/go/v1"
        } else {
            self.base_url.as_str()
        };

        let mut req = self
            .client()
            .get(format!("{}/models", base))
            .header("Authorization", format!("Bearer {}", api_key));

        if self.provider == ModelProvider::OpenCodeGo
            && !self
                .headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("x-opencode-session"))
        {
            req = req.header("x-opencode-session", opencode_session_id());
        }
        for (k, v) in &self.headers {
            req = req.header(k, v);
        }

        // A 401/403 is not "healthy", and a 404 on the wrong path is not
        // either. The old `response.is_ok()` reported a server that answered
        // anything as connected, which made a revoked key look fine.
        match req.send().await {
            Ok(response) => Ok(response.status().is_success()),
            Err(_) => Ok(false),
        }
    }
}

// ── Shared wire types ─────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
struct ChatRequest {
    model: String,
    messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<ToolParam>>,
    temperature: f32,
    max_tokens: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<StreamOptions>,
}

#[derive(Debug, Serialize)]
struct StreamOptions {
    include_usage: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct ChatMessage {
    role: String,
    content: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<super::WireToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Debug, Serialize)]
struct ToolParam {
    #[serde(rename = "type")]
    tool_type: String,
    function: FunctionParam,
}

#[derive(Debug, Serialize)]
struct FunctionParam {
    name: String,
    description: String,
    parameters: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
    usage: Option<UsageResponse>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    message: ResponseMessage,
}

#[derive(Debug, Deserialize)]
struct ResponseMessage {
    content: Option<serde_json::Value>,
    tool_calls: Option<Vec<ToolCallResponse>>,
}

#[derive(Debug, Deserialize)]
struct ToolCallResponse {
    id: String,
    function: FunctionCall,
}

#[derive(Debug, Deserialize)]
struct FunctionCall {
    name: String,
    arguments: String,
}

#[derive(Debug, Deserialize)]
struct UsageResponse {
    prompt_tokens: u64,
    completion_tokens: u64,
}

// ── Public constructors for each provider ─────────────────────────────────────

pub fn deepseek_provider(api_key: Option<String>) -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::new(
        api_key,
        "https://api.deepseek.com/v1",
        "deepseek-chat",
        ModelProvider::DeepSeek,
    )
}

pub fn groq_provider(api_key: Option<String>) -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::new(
        api_key,
        "https://api.groq.com/openai/v1",
        "llama-3.3-70b-versatile",
        ModelProvider::Groq,
    )
}

pub fn gemini_provider(api_key: Option<String>) -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::new(
        api_key,
        "https://generativelanguage.googleapis.com/v1beta/openai",
        "gemini-2.0-flash",
        ModelProvider::Gemini,
    )
}

pub fn mistral_provider(api_key: Option<String>) -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::new(
        api_key,
        "https://api.mistral.ai/v1",
        "mistral-large-latest",
        ModelProvider::Mistral,
    )
}

pub fn together_provider(api_key: Option<String>) -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::new(
        api_key,
        "https://api.together.xyz/v1",
        "meta-llama/Llama-3.3-70B-Instruct-Turbo",
        ModelProvider::Together,
    )
}

pub fn perplexity_provider(api_key: Option<String>) -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::new(
        api_key,
        "https://api.perplexity.ai",
        "llama-3.1-sonar-large-128k-online",
        ModelProvider::Perplexity,
    )
}

pub fn cohere_provider(api_key: Option<String>) -> OpenAiCompatibleProvider {
    // Cohere's OpenAI-compatible surface lives under /compatibility/v1, so
    // `{base}/chat/completions` resolves correctly (the old /v2/chat base
    // produced /v2/chat/chat/completions → 404 on every call).
    OpenAiCompatibleProvider::new(
        api_key,
        "https://api.cohere.com/compatibility/v1",
        "command-r-plus",
        ModelProvider::Cohere,
    )
}

pub fn opencode_provider(api_key: Option<String>) -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::new(
        api_key,
        "https://opencode.ai/zen/v1",
        "claude-sonnet-4-5",
        ModelProvider::OpenCode,
    )
}

/// OpenCode Go subscription endpoint.
///
/// Distinct from Zen (`opencode.ai/zen/v1`): Go is a paid plan with its own
/// inference host, its own key, and its own model ids. The chat-completions
/// models (Beam Free, GLM, Kimi, DeepSeek, MiMo, MiniMax, LongCat, Step, Hy)
/// speak the OpenAI wire format; the few models served only through
/// `/responses`, `/anthropic` or `/google` are deliberately not listed in the
/// desktop catalog until an adapter exists for them.
pub fn opencode_go_provider(api_key: Option<String>) -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::new(
        api_key,
        "https://opencode.ai/inference/go/openai/v1",
        "deepseek-v4.1-flash",
        ModelProvider::OpenCodeGo,
    )
}

/// Stable session id for OpenCode Go, created once per process.
///
/// Go's documentation asks harnesses to send an `x-opencode-session` header so
/// requests from one conversation are routed and cached together. A random id
/// per request would be worse than none, and the provider is constructed fresh
/// for every model round, so the value cannot live on the instance.
fn opencode_session_id() -> &'static str {
    static SESSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SESSION.get_or_init(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        format!("ravenbot-{}-{:x}", std::process::id(), nanos)
    })
}

/// The headers every OpenCode Go request must carry.
pub(crate) fn opencode_session_headers() -> std::collections::HashMap<String, String> {
    let mut headers = std::collections::HashMap::new();
    headers.insert(
        "x-opencode-session".to_string(),
        opencode_session_id().to_string(),
    );
    headers
}

pub fn cline_provider(api_key: Option<String>) -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::new(
        api_key,
        "https://api.cline.bot/api/v1",
        "claude-sonnet-4-5",
        ModelProvider::Cline,
    )
}

pub fn xai_provider(api_key: Option<String>) -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::new(
        api_key,
        "https://api.x.ai/v1",
        "grok-2-latest",
        ModelProvider::XAI,
    )
}

pub fn tokenrouter_provider(api_key: Option<String>) -> OpenAiCompatibleProvider {
    // Unified multi-model gateway: one OpenAI-compatible endpoint fronting
    // DeepSeek/Qwen/GLM/Kimi/GPT/Grok and more.
    OpenAiCompatibleProvider::new(
        api_key,
        "https://api.tokenrouter.com/v1",
        "deepseek/deepseek-v4.1-flash",
        ModelProvider::TokenRouter,
    )
}

/// User-defined provider on an arbitrary OpenAI-compatible base URL.
pub fn custom_provider(
    api_key: Option<String>,
    base_url: impl Into<String>,
    default_model: impl Into<String>,
) -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::new(api_key, base_url, default_model, ModelProvider::Custom)
}

/// Built-in OpenAI-compatible provider re-pointed at a user-supplied base URL
/// (proxy/gateway override). Keeps the built-in's default model.
pub fn openai_compat_with_base(
    api_key: Option<String>,
    base_url: impl Into<String>,
    provider: ModelProvider,
) -> OpenAiCompatibleProvider {
    let default_model = match provider {
        ModelProvider::OpenRouter => "anthropic/claude-3.5-sonnet",
        ModelProvider::OpenAI => "gpt-4o",
        ModelProvider::DeepSeek => "deepseek-chat",
        ModelProvider::Groq => "llama-3.3-70b-versatile",
        ModelProvider::Gemini => "gemini-2.0-flash",
        ModelProvider::Mistral => "mistral-large-latest",
        ModelProvider::Together => "meta-llama/Llama-3.3-70B-Instruct-Turbo",
        ModelProvider::Perplexity => "llama-3.1-sonar-large-128k-online",
        ModelProvider::Cohere => "command-r-plus",
        ModelProvider::MiMo => "mimo-7b",
        ModelProvider::OpenCode => "claude-sonnet-4-5",
        ModelProvider::OpenCodeGo => "deepseek-v4.1-flash",
        ModelProvider::Cline => "claude-sonnet-4-5",
        ModelProvider::XAI => "grok-2-latest",
        ModelProvider::TokenRouter => "deepseek/deepseek-v4.1-flash",
        _ => "",
    };
    OpenAiCompatibleProvider::new(api_key, base_url, default_model, provider)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn serve_once(body: String) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut chunk = [0_u8; 8_192];
            let header_end = loop {
                let read = socket.read(&mut chunk).await.unwrap();
                if read == 0 {
                    panic!("request ended before headers");
                }
                request.extend_from_slice(&chunk[..read]);
                if let Some(position) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                    break position + 4;
                }
            };
            let headers = String::from_utf8_lossy(&request[..header_end]);
            let content_length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            while request.len() < header_end + content_length {
                let read = socket.read(&mut chunk).await.unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..read]);
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        (format!("http://{address}/v1"), task)
    }

    #[tokio::test]
    async fn nonstreaming_perplexity_search_results_become_sources() {
        let body = serde_json::json!({
            "choices": [{"message": {"role": "assistant", "content": "Grounded answer"}}],
            "search_results": [{
                "url": "https://example.com/docs",
                "title": "Docs",
                "snippet": "Supporting passage"
            }],
            "citations": ["https://example.com/docs#duplicate", "file:///tmp/secret"],
            "usage": {"prompt_tokens": 5, "completion_tokens": 3}
        })
        .to_string();
        let (base_url, server) = serve_once(body).await;
        let provider = OpenAiCompatibleProvider::new(
            Some("test-key".to_string()),
            base_url,
            "sonar",
            ModelProvider::Perplexity,
        );
        let response = provider
            .complete(&[Message::text("user", "research this")], &[], 0.2, 100)
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(response.content.as_deref(), Some("Grounded answer"));
        assert_eq!(response.sources.len(), 1);
        assert_eq!(response.sources[0].title, "Docs");
        assert_eq!(
            response.sources[0].snippet.as_deref(),
            Some("Supporting passage")
        );
        assert_eq!(response.sources[0].provider.as_deref(), Some("perplexity"));
    }

    #[tokio::test]
    async fn streaming_annotations_and_incomplete_citations_are_preserved() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Grounded \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"annotations\":[{\"type\":\"url_citation\",\"url_citation\":{\"url\":\"https://example.com/a\",\"title\":\"A\",\"content\":\"Excerpt\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"answer\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        )
        .to_string();
        let (base_url, server) = serve_once(body).await;
        let provider = OpenAiCompatibleProvider::new(
            Some("test-key".to_string()),
            base_url,
            "search-model",
            ModelProvider::OpenAI,
        );
        let deltas = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let captured = deltas.clone();
        let on_delta: DeltaCallback = Arc::new(move |chunk| {
            if let StreamChunk::Text(text) = chunk {
                captured.lock().unwrap().push(text.to_string());
            }
        });
        let response = provider
            .complete_stream(
                &[Message::text("user", "research this")],
                &[],
                0.2,
                100,
                on_delta,
                false,
            )
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(response.content.as_deref(), Some("Grounded answer"));
        assert_eq!(deltas.lock().unwrap().concat(), "Grounded answer");
        assert_eq!(response.sources.len(), 1);
        assert_eq!(response.sources[0].snippet.as_deref(), Some("Excerpt"));
    }

    #[tokio::test]
    async fn malformed_stream_chunks_preserve_prior_text_and_citations() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Partial\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"annotations\":[{\"type\":\"url_citation\",\"url_citation\":{\"url\":\"https://example.com/partial\",\"title\":\"Partial\"}}]}}]}\n\n",
            "data: {truncated\n\n",
        )
        .to_string();
        let (base_url, server) = serve_once(body).await;
        let provider = OpenAiCompatibleProvider::new(
            Some("test-key".to_string()),
            base_url,
            "search-model",
            ModelProvider::OpenAI,
        );
        let error = provider
            .complete_stream(
                &[Message::text("user", "research this")],
                &[],
                0.2,
                100,
                Arc::new(|_| {}),
                false,
            )
            .await
            .unwrap_err();
        server.await.unwrap();
        match error {
            ModelError::IncompleteStream {
                partial, sources, ..
            } => {
                assert_eq!(partial, "Partial");
                assert_eq!(sources.len(), 1);
                assert_eq!(sources[0].url, "https://example.com/partial");
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[tokio::test]
    async fn incomplete_stream_returns_complete_citations() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Partial\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"annotations\":[{\"type\":\"url_citation\",\"url_citation\":{\"url\":\"https://example.com/partial\",\"title\":\"Partial\"}}]}}]}\n\n",
        )
        .to_string();
        let (base_url, server) = serve_once(body).await;
        let provider = OpenAiCompatibleProvider::new(
            Some("test-key".to_string()),
            base_url,
            "search-model",
            ModelProvider::OpenAI,
        );
        let error = provider
            .complete_stream(
                &[Message::text("user", "research this")],
                &[],
                0.2,
                100,
                Arc::new(|_| {}),
                false,
            )
            .await
            .unwrap_err();
        server.await.unwrap();
        match error {
            ModelError::IncompleteStream {
                partial, sources, ..
            } => {
                assert_eq!(partial, "Partial");
                assert_eq!(sources.len(), 1);
                assert_eq!(sources[0].url, "https://example.com/partial");
            }
            other => panic!("unexpected error: {other}"),
        }
    }
}
