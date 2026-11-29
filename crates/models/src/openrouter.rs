//! OpenRouter model provider

use async_trait::async_trait;
use ravenbot_core::ModelProvider;
use serde::{Deserialize, Serialize};

use super::{
    citations, streaming, DeltaCallback, Message, ModelCallOptions, ModelError, ModelProviderTrait,
    ModelResponse, StreamAccumulator, StreamChunk, ToolDefinition, Usage,
};

const BASE_URL: &str = "https://openrouter.ai/api/v1";

/// Models whose OpenRouter route searches the web even without an explicit
/// server tool. RAVENBOT's search-off policy cannot honestly describe these
/// routes, so they are rejected before any request is sent.
fn has_always_on_search(model_id: &str) -> bool {
    let model = model_id.trim().to_ascii_lowercase();
    if model.split(':').any(|variant| variant == "online") {
        return true;
    }
    let mut parts = model.split('/');
    let vendor = parts.next().unwrap_or_default();
    let name = parts
        .next()
        .unwrap_or_default()
        .split(':')
        .next()
        .unwrap_or_default();
    vendor == "perplexity" || (vendor == "openrouter" && name == "auto") || name.contains("-search")
}

#[derive(Debug, Serialize)]
struct ChatRequest {
    model: String,
    messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<ToolParam>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tool_calls: Option<u32>,
    temperature: f32,
    max_tokens: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<StreamOptions>,
}

#[derive(Debug, Serialize)]
struct StreamOptions {
    #[serde(rename = "include_usage")]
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
#[serde(tag = "type")]
enum ToolParam {
    #[serde(rename = "function")]
    Function { function: FunctionParam },
    #[serde(rename = "openrouter:web_search")]
    OpenRouterWebSearch {
        parameters: HostedWebSearchParameters,
    },
}

#[derive(Debug, Serialize)]
struct HostedWebSearchParameters {
    engine: &'static str,
    max_uses: u32,
    max_results: u32,
    max_total_results: u32,
    search_context_size: &'static str,
}

impl HostedWebSearchParameters {
    fn bounded() -> Self {
        Self {
            engine: "exa",
            max_uses: 2,
            max_results: 5,
            max_total_results: 5,
            search_context_size: "low",
        }
    }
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

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct UsageResponse {
    prompt_tokens: u64,
    completion_tokens: u64,
    server_tool_use_details: Option<ServerToolUseDetails>,
    cost_details: Option<CostDetails>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ServerToolUseDetails {
    web_search_requests: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct CostDetails {
    server_tool_cost: Option<f64>,
}

impl UsageResponse {
    fn into_usage(self) -> Usage {
        Usage {
            input_tokens: self.prompt_tokens,
            output_tokens: self.completion_tokens,
            hosted_search_requests: self
                .server_tool_use_details
                .map(|details| details.web_search_requests)
                .unwrap_or(0),
            hosted_search_cost: self
                .cost_details
                .and_then(|details| details.server_tool_cost),
        }
    }
}

pub struct OpenRouterProvider {
    api_key: Option<String>,
    model_id: String,
    base_url: String,
    client: reqwest::Client,
}

impl OpenRouterProvider {
    pub fn new(api_key: Option<String>) -> Self {
        Self {
            api_key,
            model_id: "anthropic/claude-3-5-sonnet".to_string(),
            base_url: BASE_URL.to_string(),
            client: crate::http_client(),
        }
    }

    pub fn with_model(mut self, model_id: impl Into<String>) -> Self {
        self.model_id = model_id.into();
        self
    }

    /// Shared send path for both non-streaming and streaming requests
    async fn send_chat(
        &self,
        messages: &[Message],
        tools: &[ToolDefinition],
        temperature: f32,
        max_tokens: u32,
        hosted_web_search: bool,
        stream: bool,
        on_delta: Option<&DeltaCallback>,
        _enable_reasoning: bool,
    ) -> Result<ModelResponse, ModelError> {
        if has_always_on_search(&self.model_id) {
            return Err(ModelError::Provider(format!(
                "OpenRouter model '{}' has always-on web search and cannot guarantee the search-off policy",
                self.model_id
            )));
        }
        // OpenRouter passes temperature through to 300+ upstreams with
        // different caps — clamp to the common 0..=2 range.
        let temperature = temperature.clamp(0.0, 2.0);
        let api_key = self
            .api_key
            .as_ref()
            .ok_or_else(|| ModelError::Auth("OpenRouter API key not configured".to_string()))?;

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

        let mut tools_param: Vec<ToolParam> = tools
            .iter()
            .map(|t| ToolParam::Function {
                function: FunctionParam {
                    name: t.name.clone(),
                    description: t.description.clone(),
                    parameters: t.parameters.clone(),
                },
            })
            .collect();
        if hosted_web_search {
            tools_param.push(ToolParam::OpenRouterWebSearch {
                parameters: HostedWebSearchParameters::bounded(),
            });
        }
        let tools_param = (!tools_param.is_empty()).then_some(tools_param);

        let request = ChatRequest {
            model: self.model_id.clone(),
            messages: chat_messages,
            tools: tools_param,
            max_tool_calls: hosted_web_search.then_some(2),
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

        let response = self
            .client
            .post(format!("{}/chat/completions", self.base_url))
            .header("Authorization", format!("Bearer {}", api_key))
            .header("HTTP-Referer", "https://ravenbot.local")
            .header("X-Title", "RAVENBOT")
            .json(&request)
            .send()
            .await
            .map_err(ModelError::Http)?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(ModelError::Provider(format!(
                "API error {}: {}",
                status, body
            )));
        }

        if let Some(on_delta) = on_delta {
            // Streaming path: parse SSE chunks, forward deltas live
            let mut acc = StreamAccumulator::new();
            let mut completed = false;
            let saw_done = streaming::consume_sse(response, |json| {
                acc.push_citations(json, "openrouter");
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
                    if let Ok(usage) = serde_json::from_value::<UsageResponse>(usage.clone()) {
                        acc.set_usage_details(usage.into_usage());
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
            // Non-streaming path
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

            let content = streaming::openai_content_text(choice.message.content.as_ref());
            let sources = citations::extract_citations(&raw, "openrouter");
            let citation_anchors = citations::normalize_openai_citation_anchors(
                content.as_deref().unwrap_or(""),
                &sources,
                &citations::extract_openai_citation_anchors(&raw),
            );
            let usage = chat_response
                .usage
                .map(UsageResponse::into_usage)
                .unwrap_or_default();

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
}

#[async_trait]
impl ModelProviderTrait for OpenRouterProvider {
    fn provider_type(&self) -> ModelProvider {
        ModelProvider::OpenRouter
    }

    fn supports_hosted_search(&self) -> bool {
        true
    }

    async fn complete(
        &self,
        messages: &[Message],
        tools: &[ToolDefinition],
        temperature: f32,
        max_tokens: u32,
    ) -> Result<ModelResponse, ModelError> {
        self.complete_with_options(
            messages,
            tools,
            temperature,
            max_tokens,
            &ModelCallOptions::default(),
        )
        .await
    }

    async fn complete_with_options(
        &self,
        messages: &[Message],
        tools: &[ToolDefinition],
        temperature: f32,
        max_tokens: u32,
        options: &ModelCallOptions,
    ) -> Result<ModelResponse, ModelError> {
        self.send_chat(
            messages,
            tools,
            temperature,
            max_tokens,
            options.hosted_web_search,
            false,
            None,
            false,
        )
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
        self.complete_stream_with_options(
            messages,
            tools,
            temperature,
            max_tokens,
            on_delta,
            enable_reasoning,
            &ModelCallOptions::default(),
        )
        .await
    }

    async fn complete_stream_with_options(
        &self,
        messages: &[Message],
        tools: &[ToolDefinition],
        temperature: f32,
        max_tokens: u32,
        on_delta: DeltaCallback,
        enable_reasoning: bool,
        options: &ModelCallOptions,
    ) -> Result<ModelResponse, ModelError> {
        self.send_chat(
            messages,
            tools,
            temperature,
            max_tokens,
            options.hosted_web_search,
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

        let response = self
            .client
            .get(format!("{}/models", self.base_url))
            .header("Authorization", format!("Bearer {}", api_key))
            .send()
            .await;

        Ok(response.is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::task::JoinHandle;

    async fn serve_once(
        response_body: String,
        content_type: &'static str,
    ) -> (String, JoinHandle<Value>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("test listener");
        let address = listener.local_addr().expect("listener address");
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut request = Vec::new();
            let mut chunk = [0_u8; 8_192];
            let header_end = loop {
                let read = socket.read(&mut chunk).await.expect("read headers");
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
                let read = socket.read(&mut chunk).await.expect("read body");
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..read]);
            }
            let body = serde_json::from_slice(&request[header_end..header_end + content_length])
                .expect("request JSON");
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            socket
                .write_all(response.as_bytes())
                .await
                .expect("write response");
            body
        });
        (format!("http://{address}/api/v1"), server)
    }

    fn test_provider(base_url: String) -> OpenRouterProvider {
        OpenRouterProvider {
            api_key: Some("test-key".to_string()),
            model_id: "test/model".to_string(),
            base_url,
            client: crate::http_client(),
        }
    }

    fn function_tools() -> Vec<ToolDefinition> {
        vec![ToolDefinition {
            name: "get_status".to_string(),
            description: "Read status".to_string(),
            parameters: json!({"type": "object", "properties": {}}),
        }]
    }

    #[tokio::test]
    async fn always_on_search_models_are_rejected_before_any_request() {
        for model in [
            "perplexity/sonar-pro",
            "openai/gpt-5-search-api",
            "openai/gpt-4o-mini-search-preview",
            "openai/gpt-4.1:online",
            "openrouter/auto",
            "openrouter/auto:free",
        ] {
            let provider = test_provider("http://127.0.0.1:1".to_string()).with_model(model);
            let error = provider
                .complete(&[Message::text("user", "hello")], &[], 0.2, 100)
                .await
                .expect_err("always-on search must fail closed");
            assert!(
                matches!(error, ModelError::Provider(ref message) if message.contains("always-on web search")),
                "{model}: {error:?}"
            );
        }
    }

    #[tokio::test]
    async fn hosted_search_off_omits_server_tool_and_tool_call_cap() {
        let body = json!({
            "choices": [{"message": {"role": "assistant", "content": "Answer"}}],
            "usage": {"prompt_tokens": 5, "completion_tokens": 2}
        })
        .to_string();
        let (base_url, server) = serve_once(body, "application/json").await;
        let provider = test_provider(base_url);
        assert!(provider.supports_hosted_search());

        let response = provider
            .complete(
                &[Message::text("user", "status?")],
                &function_tools(),
                0.2,
                100,
            )
            .await
            .expect("completion");
        let request = server.await.expect("server");

        let tools = request["tools"].as_array().expect("function tools");
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["type"], "function");
        assert!(tools
            .iter()
            .all(|tool| tool["type"] != "openrouter:web_search"));
        assert!(request.get("max_tool_calls").is_none());
        assert!(request.get("plugins").is_none());
        assert_eq!(request["model"], "test/model");
        assert_eq!(response.usage.hosted_search_requests, 0);
        assert_eq!(response.usage.hosted_search_cost, None);
    }

    #[tokio::test]
    async fn hosted_search_on_sends_bounded_tool_and_parses_usage_and_anchors() {
        let body = json!({
            "choices": [{"message": {
                "role": "assistant",
                "content": "Abcd",
                "annotations": [
                    {"type": "url_citation", "url_citation": {
                        "url": "https://example.com/other",
                        "title": "Other",
                        "start_index": 1,
                        "end_index": 2
                    }},
                    {"type": "url_citation", "url_citation": {
                        "url": "https://EXAMPLE.com:443/a/../doc#part",
                        "title": "Docs",
                        "start_index": 2,
                        "end_index": 3
                    }},
                    {"type": "url_citation", "url_citation": {
                        "url": "https://example.com/doc#duplicate",
                        "title": "Duplicate",
                        "start_index": 0,
                        "end_index": 1
                    }},
                    {"type": "url_citation", "url_citation": {
                        "url": "https://example.com/doc",
                        "start_index": 3,
                        "end_index": 99
                    }},
                    {"type": "url_citation", "url_citation": {
                        "url": "https://example.com/doc",
                        "start_index": "bad",
                        "end_index": 1
                    }},
                    {"type": "url_citation", "url_citation": {
                        "url": "javascript:alert(1)",
                        "start_index": 0,
                        "end_index": 1
                    }}
                ]
            }}],
            "usage": {
                "prompt_tokens": 11,
                "completion_tokens": 4,
                "server_tool_use_details": {"web_search_requests": 2},
                "cost_details": {"server_tool_cost": 0.0125}
            }
        })
        .to_string();
        let (base_url, server) = serve_once(body, "application/json").await;
        let provider = test_provider(base_url);

        let response = provider
            .complete_with_options(
                &[Message::text("user", "research this")],
                &function_tools(),
                0.2,
                100,
                &ModelCallOptions {
                    hosted_web_search: true,
                },
            )
            .await
            .expect("completion");
        let request = server.await.expect("server");

        let tools = request["tools"].as_array().expect("tools");
        assert_eq!(tools.len(), 2);
        assert_eq!(
            tools
                .iter()
                .filter(|tool| tool["type"] == "openrouter:web_search")
                .count(),
            1
        );
        assert_eq!(
            tools
                .iter()
                .filter(|tool| tool["type"] == "function")
                .count(),
            1
        );
        let server_tool = tools
            .iter()
            .find(|tool| tool["type"] == "openrouter:web_search")
            .expect("server tool");
        assert_eq!(
            server_tool["parameters"],
            json!({
                "engine": "exa",
                "max_uses": 2,
                "max_results": 5,
                "max_total_results": 5,
                "search_context_size": "low"
            })
        );
        assert_eq!(request["max_tool_calls"], 2);
        assert!(request.get("plugins").is_none());
        assert_eq!(response.usage.input_tokens, 11);
        assert_eq!(response.usage.output_tokens, 4);
        assert_eq!(response.usage.hosted_search_requests, 2);
        assert_eq!(response.usage.hosted_search_cost, Some(0.0125));
        assert_eq!(response.sources.len(), 2);
        assert_eq!(response.sources[0].url, "https://example.com/other");
        assert_eq!(response.sources[1].url, "https://example.com/doc#part");
        assert_eq!(
            response.citation_anchors,
            vec![
                ravenbot_core::CitationAnchor {
                    source_index: 1,
                    start: 0,
                    end: 1,
                },
                ravenbot_core::CitationAnchor {
                    source_index: 0,
                    start: 1,
                    end: 2,
                },
                ravenbot_core::CitationAnchor {
                    source_index: 1,
                    start: 2,
                    end: 3,
                },
            ]
        );
    }

    #[tokio::test]
    async fn hosted_search_replays_client_tool_calls_without_dropping_the_server_tool() {
        let body = json!({
            "choices": [{"message": {"role": "assistant", "content": "Done"}}]
        })
        .to_string();
        let (base_url, server) = serve_once(body, "application/json").await;
        let provider = test_provider(base_url);
        let mut assistant = Message::text("assistant", "Checking the status.");
        assistant.tool_calls.push(crate::ToolCall {
            id: "call-status".to_string(),
            name: "get_status".to_string(),
            arguments: json!({}),
        });
        let messages = vec![
            Message::text("user", "Research and check status"),
            assistant,
            Message::tool_result("call-status", "get_status", "{\"status\":\"ok\"}"),
        ];

        provider
            .complete_with_options(
                &messages,
                &function_tools(),
                0.2,
                100,
                &ModelCallOptions {
                    hosted_web_search: true,
                },
            )
            .await
            .expect("mixed-tool replay");
        let request = server.await.expect("server");

        assert_eq!(request["messages"][1]["role"], "assistant");
        assert_eq!(request["messages"][1]["tool_calls"][0]["id"], "call-status");
        assert_eq!(request["messages"][2]["role"], "tool");
        assert_eq!(request["messages"][2]["tool_call_id"], "call-status");
        assert!(request["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .any(|tool| tool["type"] == "openrouter:web_search"));
    }

    #[tokio::test]
    async fn streaming_hosted_search_retains_usage_cost_and_anchors() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Ab\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"annotations\":[{\"type\":\"url_citation\",\"url_citation\":{\"url\":\"https://example.com/doc#stream\",\"title\":\"Docs\",\"start_index\":0,\"end_index\":2}},{\"type\":\"url_citation\",\"url_citation\":{\"url\":\"https://example.com/doc\",\"start_index\":2,\"end_index\":99}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"cd\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":7,\"completion_tokens\":5,\"server_tool_use_details\":{\"web_search_requests\":1},\"cost_details\":{\"server_tool_cost\":0.004}}}\n\n",
            "data: [DONE]\n\n",
        )
        .to_string();
        let (base_url, server) = serve_once(body, "text/event-stream").await;
        let provider = test_provider(base_url);
        let deltas = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let captured = deltas.clone();
        let on_delta: DeltaCallback = Arc::new(move |chunk| {
            if let StreamChunk::Text(text) = chunk {
                captured.lock().expect("deltas").push(text.to_string());
            }
        });

        let response = provider
            .complete_stream_with_options(
                &[Message::text("user", "research this")],
                &function_tools(),
                0.2,
                100,
                on_delta,
                false,
                &ModelCallOptions {
                    hosted_web_search: true,
                },
            )
            .await
            .expect("stream completion");
        let request = server.await.expect("server");

        assert_eq!(request["stream"], true);
        assert_eq!(request["max_tool_calls"], 2);
        assert_eq!(
            request["tools"]
                .as_array()
                .expect("tools")
                .iter()
                .filter(|tool| tool["type"] == "openrouter:web_search")
                .count(),
            1
        );
        assert_eq!(deltas.lock().expect("deltas").concat(), "Abcd");
        assert_eq!(response.content.as_deref(), Some("Abcd"));
        assert_eq!(response.usage.input_tokens, 7);
        assert_eq!(response.usage.output_tokens, 5);
        assert_eq!(response.usage.hosted_search_requests, 1);
        assert_eq!(response.usage.hosted_search_cost, Some(0.004));
        assert_eq!(response.sources.len(), 1);
        assert_eq!(
            response.citation_anchors,
            vec![ravenbot_core::CitationAnchor {
                source_index: 0,
                start: 0,
                end: 2,
            }]
        );
    }

    #[tokio::test]
    async fn interrupted_stream_preserves_resolved_citation_anchors() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Partial\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"annotations\":[{\"type\":\"url_citation\",\"url_citation\":{\"url\":\"https://example.com/partial\",\"title\":\"Partial\",\"start_index\":0,\"end_index\":7}},{\"type\":\"url_citation\",\"url_citation\":{\"url\":\"https://example.com/partial\",\"start_index\":0,\"end_index\":99}}]}}]}\n\n",
            "data: {truncated\n\n",
        )
        .to_string();
        let (base_url, server) = serve_once(body, "text/event-stream").await;
        let provider = test_provider(base_url);

        let error = provider
            .complete_stream_with_options(
                &[Message::text("user", "research this")],
                &function_tools(),
                0.2,
                100,
                Arc::new(|_| {}),
                false,
                &ModelCallOptions {
                    hosted_web_search: true,
                },
            )
            .await
            .expect_err("truncated stream");
        server.await.expect("server");

        match error {
            ModelError::IncompleteStream {
                partial,
                sources,
                citation_anchors,
            } => {
                assert_eq!(partial, "Partial");
                assert_eq!(sources.len(), 1);
                assert_eq!(
                    citation_anchors,
                    vec![ravenbot_core::CitationAnchor {
                        source_index: 0,
                        start: 0,
                        end: 7,
                    }]
                );
            }
            other => panic!("unexpected error: {other}"),
        }
    }
}
