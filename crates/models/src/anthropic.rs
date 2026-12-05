//! Anthropic model provider

use async_trait::async_trait;
use ravenbot_core::ModelProvider;
use serde::{Deserialize, Serialize};

use super::{
    citations, streaming, DeltaCallback, Message, ModelError, ModelProviderTrait, ModelResponse,
    StreamAccumulator, StreamChunk, ToolDefinition, Usage,
};

const BASE_URL: &str = "https://api.anthropic.com/v1";

/// Anthropic's `cache_control: {"type": "ephemeral"}` prompt-caching
/// breakpoint type. The cached prefix (everything up to and including the
/// block carrying it, in tools → system → messages order) is reusable for
/// 5 minutes, refreshed on each hit.
const CACHE_CONTROL_TYPE_EPHEMERAL: &str = "ephemeral";

/// Anthropic rejects a request with more than 4 cache breakpoints. This
/// provider ever emits at most 2 (below), so it stays well within the limit:
/// one on the last system block and one on the last block of the last
/// message. No breakpoint is placed on tool definitions: in the Messages
/// API ordering the system breakpoint already caches the tools+system
/// prefix, and the message breakpoint caches everything through the
/// conversation history.
const MAX_CACHE_BREAKPOINTS: usize = 4;

#[derive(Debug, Serialize)]
struct ChatRequest {
    model: String,
    messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<ToolParam>>,
    max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    system: Option<SystemPrompt>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    stream: bool,
    /// Extended thinking (visible chain-of-thought)
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<ThinkingConfig>,
}

#[derive(Debug, Serialize)]
struct ThinkingConfig {
    #[serde(rename = "type")]
    thinking_type: &'static str,
    budget_tokens: u32,
}

/// The Messages `system` field accepts either a plain string or an array of
/// text blocks. The string form is the pre-caching wire format and is kept
/// verbatim whenever prompt caching is off (custom gateways); the block form
/// is only used to carry a `cache_control` breakpoint on the last block.
#[derive(Debug, Serialize)]
#[serde(untagged)]
enum SystemPrompt {
    Text(String),
    Blocks(Vec<SystemBlock>),
}

#[derive(Debug, Serialize)]
struct SystemBlock {
    #[serde(rename = "type")]
    block_type: &'static str,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_control: Option<CacheControl>,
}

#[derive(Debug, Serialize)]
struct CacheControl {
    #[serde(rename = "type")]
    cache_type: &'static str,
}

#[derive(Debug, Serialize, Deserialize)]
struct ChatMessage {
    role: String,
    content: serde_json::Value,
}

#[derive(Debug, Serialize)]
struct ToolParam {
    name: String,
    description: String,
    input_schema: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    content: Vec<ContentBlock>,
    usage: UsageResponse,
    #[allow(dead_code)]
    stop_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
enum ContentBlock {
    #[serde(rename = "text")]
    Text { text: String },
    #[serde(rename = "tool_use")]
    ToolUse {
        id: String,
        name: String,
        input: serde_json::Value,
    },
    /// Hosted search, thinking, redacted thinking, and future server blocks are
    /// valid Anthropic content. Their metadata is parsed separately as citations.
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
struct UsageResponse {
    input_tokens: u64,
    output_tokens: u64,
}

pub struct AnthropicProvider {
    api_key: Option<String>,
    model_id: String,
    client: reqwest::Client,
    /// User-configured base URL override (None = official api.anthropic.com)
    base_url: Option<String>,
    /// Extra headers for gateways that require them (OpenCode Go's session id).
    headers: std::collections::HashMap<String, String>,
    /// Prompt-cache breakpoints: `None` = default (official Anthropic
    /// endpoint only), `Some(enabled)` = explicit caller choice. See
    /// [`Self::with_prompt_cache`].
    prompt_cache: Option<bool>,
}

impl AnthropicProvider {
    pub fn new(api_key: Option<String>) -> Self {
        Self {
            api_key,
            model_id: "claude-3-5-sonnet-20241022".to_string(),
            client: crate::http_client(),
            base_url: None,
            headers: std::collections::HashMap::new(),
            prompt_cache: None,
        }
    }

    /// Extra headers applied to every request (and the health check).
    pub fn with_headers(mut self, headers: std::collections::HashMap<String, String>) -> Self {
        self.headers = headers;
        self
    }

    pub fn with_model(mut self, model_id: impl Into<String>) -> Self {
        self.model_id = model_id.into();
        self
    }

    /// Point this provider at a compatible gateway/proxy instead of the
    /// official Anthropic API.
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        let url = base_url.into().trim_end_matches('/').to_string();
        if !url.is_empty() {
            self.base_url = Some(url);
        }
        self
    }

    /// Explicitly enable or opt out of Anthropic prompt-cache breakpoints
    /// (`cache_control: {"type": "ephemeral"}` on the last system block and
    /// the last message block).
    ///
    /// By default caching is on only for the official Anthropic endpoint.
    /// This same provider type is reused behind custom `base_url`s — user
    /// proxies/gateways, custom-provider specs, and non-Anthropic products
    /// that speak the Messages wire format (e.g. OpenCode Go's Claude
    /// route) — where a gateway may validate strictly, reject the unknown
    /// block field, or simply not forward it. Those paths keep the exact
    /// pre-caching wire format (plain-string `system`, string message
    /// content) unless a caller that knows its gateway forwards
    /// `cache_control` opts in here. OpenAI-compatible providers never
    /// reach this code at all.
    pub fn with_prompt_cache(mut self, enabled: bool) -> Self {
        self.prompt_cache = Some(enabled);
        self
    }

    fn prompt_cache_enabled(&self) -> bool {
        self.prompt_cache
            .unwrap_or_else(|| matches!(self.base_url.as_deref(), None | Some(BASE_URL)))
    }

    fn base_url(&self) -> &str {
        self.base_url.as_deref().unwrap_or(BASE_URL)
    }

    /// Build the Messages API request body. Split out of the send path so
    /// the wire format (in particular prompt-cache breakpoint placement)
    /// is unit-testable without a network round-trip.
    fn build_request(
        &self,
        messages: &[Message],
        tools: &[ToolDefinition],
        temperature: f32,
        max_tokens: u32,
        stream: bool,
        enable_reasoning: bool,
    ) -> ChatRequest {
        let prompt_cache = self.prompt_cache_enabled();
        // At most two breakpoints are emitted below (system + last
        // message), regardless of conversation length.
        debug_assert!(2 <= MAX_CACHE_BREAKPOINTS);

        // Extract system message if present
        let system_message = messages
            .iter()
            .find(|m| m.role == "system")
            .map(|m| m.content.clone());

        // Filter out system message from messages
        let mut chat_messages: Vec<ChatMessage> = messages
            .iter()
            .filter(|m| m.role != "system")
            .map(|m| {
                // Tool result: Anthropic expects role "user" with a
                // tool_result block keyed by the originating tool_use id.
                if m.role == "tool" {
                    let block = serde_json::json!({
                        "type": "tool_result",
                        "tool_use_id": m.tool_call_id.clone().unwrap_or_default(),
                        "content": m.content,
                    });
                    return ChatMessage {
                        role: "user".to_string(),
                        content: serde_json::Value::Array(vec![block]),
                    };
                }

                // Assistant tool calls: tool_use blocks alongside any text.
                if m.has_tool_calls() {
                    let mut blocks = Vec::new();
                    if !m.content.trim().is_empty() {
                        blocks.push(serde_json::json!({"type": "text", "text": m.content}));
                    }
                    for tc in &m.tool_calls {
                        blocks.push(serde_json::json!({
                            "type": "tool_use",
                            "id": tc.id,
                            "name": tc.name,
                            "input": tc.arguments,
                        }));
                    }
                    return ChatMessage {
                        role: "assistant".to_string(),
                        content: serde_json::Value::Array(blocks),
                    };
                }

                // Vision: image blocks precede the text block (Anthropic format)
                let content = if m.images.is_empty() {
                    serde_json::json!(m.content)
                } else {
                    let mut blocks = Vec::new();
                    for img in &m.images {
                        blocks.push(serde_json::json!({
                            "type": "image",
                            "source": {
                                "type": "base64",
                                "media_type": img.mime,
                                "data": img.data
                            }
                        }));
                    }
                    blocks.push(serde_json::json!({"type": "text", "text": m.content}));
                    serde_json::Value::Array(blocks)
                };
                ChatMessage {
                    role: m.role.clone(),
                    content,
                }
            })
            .collect();

        if prompt_cache {
            Self::apply_cache_breakpoint_to_last_message(&mut chat_messages);
        }

        let tools_param = if tools.is_empty() {
            None
        } else {
            Some(
                tools
                    .iter()
                    .map(|t| ToolParam {
                        name: t.name.clone(),
                        description: t.description.clone(),
                        input_schema: t.parameters.clone(),
                    })
                    .collect(),
            )
        };

        ChatRequest {
            model: self.model_id.clone(),
            messages: chat_messages,
            tools: tools_param,
            max_tokens,
            // Anthropic constraint: temperature must be exactly 1 when
            // extended thinking is enabled
            temperature: if enable_reasoning {
                Some(1.0)
            } else {
                Some(temperature)
            },
            system: Self::system_prompt(system_message, prompt_cache),
            stream,
            thinking: if enable_reasoning {
                // Budget must be strictly less than max_tokens; keep ~60%
                let budget = std::cmp::max(1024, max_tokens * 60 / 100);
                Some(ThinkingConfig {
                    thinking_type: "enabled",
                    budget_tokens: budget.min(max_tokens.saturating_sub(1)),
                })
            } else {
                None
            },
        }
    }

    /// Wire form of the system prompt. With caching on, the (single)
    /// system text becomes one text block carrying the ephemeral
    /// breakpoint — in tools → system → messages order that caches the
    /// whole tools+system prefix. With caching off, or for empty system
    /// text, the original plain-string form is preserved byte-for-byte.
    fn system_prompt(system: Option<String>, prompt_cache: bool) -> Option<SystemPrompt> {
        let text = system?;
        if prompt_cache && !text.trim().is_empty() {
            Some(SystemPrompt::Blocks(vec![SystemBlock {
                block_type: "text",
                text,
                cache_control: Some(CacheControl {
                    cache_type: CACHE_CONTROL_TYPE_EPHEMERAL,
                }),
            }]))
        } else {
            Some(SystemPrompt::Text(text))
        }
    }

    /// Add the ephemeral breakpoint to the last block of the last message,
    /// caching tools+system+conversation-history up to that point. Plain
    /// string content is upgraded to a single text block (the only way to
    /// attach `cache_control`); array content (tool calls/results, vision)
    /// keeps its shape and only gains the field on its final block.
    ///
    /// No-ops on an empty conversation, empty text, or a final block that
    /// already carries `cache_control` or is of a non-cacheable type.
    fn apply_cache_breakpoint_to_last_message(messages: &mut [ChatMessage]) {
        let Some(last) = messages.last_mut() else {
            return;
        };
        match &mut last.content {
            serde_json::Value::String(text) => {
                if text.trim().is_empty() {
                    return;
                }
                let text = text.clone();
                last.content = serde_json::Value::Array(vec![serde_json::json!({
                    "type": "text",
                    "text": text,
                    "cache_control": {"type": CACHE_CONTROL_TYPE_EPHEMERAL},
                })]);
            }
            serde_json::Value::Array(blocks) => {
                let Some(block) = blocks.last_mut() else {
                    return;
                };
                let block_type = block.get("type").and_then(|v| v.as_str());
                let non_empty_text = block_type != Some("text")
                    || block
                        .get("text")
                        .and_then(|v| v.as_str())
                        .is_some_and(|t| !t.trim().is_empty());
                let cacheable = matches!(
                    block_type,
                    Some("text" | "image" | "tool_use" | "tool_result")
                ) && non_empty_text;
                if cacheable && block.get("cache_control").is_none() {
                    block["cache_control"] =
                        serde_json::json!({"type": CACHE_CONTROL_TYPE_EPHEMERAL});
                }
            }
            _ => {}
        }
    }

    /// Shared send path for both non-streaming and streaming requests
    async fn send_chat(
        &self,
        messages: &[Message],
        tools: &[ToolDefinition],
        temperature: f32,
        max_tokens: u32,
        stream: bool,
        on_delta: Option<&DeltaCallback>,
        enable_reasoning: bool,
    ) -> Result<ModelResponse, ModelError> {
        let api_key = self
            .api_key
            .as_ref()
            .ok_or_else(|| ModelError::Auth("Anthropic API key not configured".to_string()))?;

        let request = self.build_request(
            messages,
            tools,
            temperature,
            max_tokens,
            stream,
            enable_reasoning,
        );

        let mut builder = self
            .client
            .post(format!("{}/messages", self.base_url()))
            .header("x-api-key", api_key)
            .header("anthropic-version", "2023-06-01")
            .header("content-type", "application/json");
        for (k, v) in &self.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        let response = builder
            .json(&request)
            .send()
            .await
            .map_err(ModelError::Http)?;

        if !response.status().is_success() {
            let status = response.status();
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string);
            let body = response.text().await.unwrap_or_default();
            let suffix = retry_after
                .map(|value| format!(" (retry-after: {value})"))
                .unwrap_or_default();
            return Err(ModelError::Provider(format!(
                "API error {}: {}{suffix}",
                status, body
            )));
        }

        if let Some(on_delta) = on_delta {
            // Streaming path: Anthropic event-based SSE
            let mut acc = StreamAccumulator::new();
            let mut completed = false;
            // Extended thinking: reasoning deltas stream on their own tagged
            // channel so the UI can show them live and keep them out of the
            // answer; they are also kept out of the final content (returned
            // separately as `reasoning`).
            let saw_done = streaming::consume_sse(response, |json| {
                acc.push_citations(json, "anthropic");
                if json.get("type").and_then(|v| v.as_str()) == Some("message_stop") {
                    completed = true;
                }
                match json.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                    "message_start" => {
                        if let Some(input) = json
                            .pointer("/message/usage/input_tokens")
                            .and_then(|v| v.as_u64())
                        {
                            let output = acc.usage().map(|u| u.output_tokens).unwrap_or(0);
                            acc.set_usage(input, output);
                        }
                    }
                    "content_block_start" => {
                        if let Some(block) = json.get("content_block") {
                            if block.get("type").and_then(|v| v.as_str()) == Some("tool_use") {
                                let index = json
                                    .get("index")
                                    .and_then(|v| v.as_u64())
                                    .map(|v| v as usize)
                                    .unwrap_or(0);
                                let id = block.get("id").and_then(|v| v.as_str()).unwrap_or("");
                                let name = block.get("name").and_then(|v| v.as_str()).unwrap_or("");
                                acc.push_tool_use_start(index, id, name);
                            }
                        }
                    }
                    "content_block_delta" => {
                        let index = json
                            .get("index")
                            .and_then(|v| v.as_u64())
                            .map(|v| v as usize)
                            .unwrap_or(0);
                        if let Some(delta) = json.get("delta") {
                            match delta.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                                "text_delta" => {
                                    if let Some(text) = delta.get("text").and_then(|v| v.as_str()) {
                                        if !text.is_empty() {
                                            acc.push_text(text);
                                            on_delta(StreamChunk::Text(text));
                                        }
                                    }
                                }
                                // Reasoning goes out on its own channel, tagged.
                                //
                                // It used to be pushed through `on_delta` with
                                // literal `<think>` / `</think>` markers wrapped
                                // around it, which meant the private trace was
                                // indistinguishable from the answer: it landed in
                                // the same buffer, so `Clear` at the next tool
                                // round erased it, and a stream cut mid-thought
                                // left the markers open in the user's paragraph.
                                "thinking_delta" => {
                                    if let Some(thinking) =
                                        delta.get("thinking").and_then(|v| v.as_str())
                                    {
                                        if !thinking.is_empty() {
                                            acc.push_reasoning(thinking);
                                            on_delta(StreamChunk::Reasoning(thinking));
                                        }
                                    }
                                }
                                // Signature blocks accompany thinking — never rendered
                                "signature_delta" => {}
                                "input_json_delta" => {
                                    if let Some(pj) =
                                        delta.get("partial_json").and_then(|v| v.as_str())
                                    {
                                        acc.push_tool_json_delta(index, pj);
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    "message_delta" => {
                        if let Some(output) = json
                            .pointer("/usage/output_tokens")
                            .and_then(|v| v.as_u64())
                        {
                            let input = acc.usage().map(|u| u.input_tokens).unwrap_or(0);
                            acc.set_usage(input, output);
                        }
                    }
                    _ => {}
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

            let mut content_text = String::new();
            let mut tool_calls = Vec::new();

            for block in &chat_response.content {
                match block {
                    ContentBlock::Text { text } => {
                        content_text.push_str(text);
                    }
                    ContentBlock::ToolUse { id, name, input } => {
                        tool_calls.push(super::ToolCall {
                            name: name.clone(),
                            arguments: input.clone(),
                            id: id.clone(),
                        });
                    }
                    ContentBlock::Other => {}
                }
            }

            let usage = Usage {
                input_tokens: chat_response.usage.input_tokens,
                output_tokens: chat_response.usage.output_tokens,
                ..Usage::default()
            };

            let content = if content_text.is_empty() {
                None
            } else {
                Some(content_text)
            };
            let sources = citations::extract_citations(&raw, "anthropic");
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
}

#[async_trait]
impl ModelProviderTrait for AnthropicProvider {
    fn provider_type(&self) -> ModelProvider {
        ModelProvider::Anthropic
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

        let mut builder = self
            .client
            .get(format!("{}/models", self.base_url()))
            .header("x-api-key", api_key)
            .header("anthropic-version", "2023-06-01");
        for (k, v) in &self.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        let response = builder.send().await;

        Ok(response.is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_search_blocks_do_not_break_response_deserialization() {
        let raw = serde_json::json!({
            "content": [
                {
                    "type": "text",
                    "text": "Grounded answer",
                    "citations": [{
                        "type": "web_search_result_location",
                        "url": "https://example.com/docs",
                        "title": "Docs",
                        "cited_text": "Relevant passage"
                    }]
                },
                {
                    "type": "web_search_tool_result",
                    "tool_use_id": "srvtoolu_1",
                    "content": [{
                        "type": "web_search_result",
                        "url": "https://example.com/docs",
                        "title": "Docs",
                        "encrypted_content": "opaque"
                    }]
                }
            ],
            "usage": {"input_tokens": 5, "output_tokens": 3},
            "stop_reason": "end_turn"
        });
        let response: ChatResponse = serde_json::from_value(raw.clone()).unwrap();
        assert!(matches!(response.content[1], ContentBlock::Other));
        let sources = citations::extract_citations(&raw, "anthropic");
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].snippet.as_deref(), Some("Relevant passage"));
        assert_eq!(sources[0].provider.as_deref(), Some("anthropic"));
    }

    fn request_wire(
        provider: &AnthropicProvider,
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> serde_json::Value {
        let request = provider.build_request(messages, tools, 0.0, 1024, false, false);
        serde_json::to_value(&request).unwrap()
    }

    fn count_cache_controls(value: &serde_json::Value) -> usize {
        match value {
            serde_json::Value::Object(map) => {
                map.contains_key("cache_control") as usize
                    + map.values().map(count_cache_controls).sum::<usize>()
            }
            serde_json::Value::Array(items) => items.iter().map(count_cache_controls).sum(),
            _ => 0,
        }
    }

    fn sample_tools() -> Vec<ToolDefinition> {
        vec![ToolDefinition {
            name: "lookup".to_string(),
            description: "Look something up".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {"q": {"type": "string"}},
            }),
        }]
    }

    fn sample_messages() -> Vec<Message> {
        vec![
            Message::text("system", "You are a careful assistant."),
            Message::text("user", "first question"),
            Message::text("assistant", "first answer"),
            Message::text("user", "latest question"),
        ]
    }

    #[test]
    fn prompt_cache_breakpoints_on_system_and_last_message_only() {
        let provider = AnthropicProvider::new(Some("k".into()));
        let wire = request_wire(&provider, &sample_messages(), &sample_tools());

        // System: block form carrying the ephemeral breakpoint. In
        // tools -> system -> messages order this caches the tools+system
        // prefix, so tool definitions need no breakpoint of their own.
        assert_eq!(
            wire["system"],
            serde_json::json!([{
                "type": "text",
                "text": "You are a careful assistant.",
                "cache_control": {"type": "ephemeral"},
            }])
        );
        assert!(wire["tools"][0].get("cache_control").is_none());

        // Last message: upgraded to a text block carrying the breakpoint.
        assert_eq!(
            wire["messages"][2]["content"],
            serde_json::json!([{
                "type": "text",
                "text": "latest question",
                "cache_control": {"type": "ephemeral"},
            }])
        );
        // Earlier history is untouched (still plain strings).
        assert_eq!(wire["messages"][0]["content"], "first question");
        assert_eq!(wire["messages"][1]["content"], "first answer");

        assert_eq!(count_cache_controls(&wire), 2);
        assert!(count_cache_controls(&wire) <= MAX_CACHE_BREAKPOINTS);
    }

    #[test]
    fn prompt_cache_breakpoint_count_respects_limit_on_long_history() {
        let provider = AnthropicProvider::new(Some("k".into()));
        let mut messages = vec![Message::text("system", "system prompt")];
        for i in 0..50 {
            let role = if i % 2 == 0 { "user" } else { "assistant" };
            messages.push(Message::text(role, format!("message {i}")));
        }
        let wire = request_wire(&provider, &messages, &sample_tools());
        assert_eq!(count_cache_controls(&wire), 2);
        assert!(count_cache_controls(&wire) <= MAX_CACHE_BREAKPOINTS);
    }

    #[test]
    fn prompt_cache_disabled_for_custom_base_url_gateway_by_default() {
        // Anthropic-compatible gateways/proxies (custom base_url) keep the
        // exact pre-caching wire format: plain-string system, string
        // message content, no cache_control anywhere.
        let provider = AnthropicProvider::new(Some("k".into()))
            .with_base_url("https://gateway.example.com/v1");
        let wire = request_wire(&provider, &sample_messages(), &sample_tools());

        assert_eq!(wire["system"], "You are a careful assistant.");
        assert_eq!(wire["messages"][2]["content"], "latest question");
        assert_eq!(count_cache_controls(&wire), 0);
    }

    #[test]
    fn prompt_cache_explicit_opt_in_out_overrides_endpoint_default() {
        let gateway = AnthropicProvider::new(Some("k".into()))
            .with_base_url("https://gateway.example.com/v1")
            .with_prompt_cache(true);
        let wire = request_wire(&gateway, &sample_messages(), &sample_tools());
        assert_eq!(count_cache_controls(&wire), 2);
        assert!(wire["system"].is_array());

        let official = AnthropicProvider::new(Some("k".into())).with_prompt_cache(false);
        let wire = request_wire(&official, &sample_messages(), &sample_tools());
        assert_eq!(count_cache_controls(&wire), 0);
        assert_eq!(wire["system"], "You are a careful assistant.");
        assert_eq!(wire["messages"][2]["content"], "latest question");
    }

    #[test]
    fn prompt_cache_breakpoint_on_tool_result_tool_use_and_vision_last_blocks() {
        let provider = AnthropicProvider::new(Some("k".into()));

        // Tool result as the final message (continuing a tool loop).
        let messages = vec![
            Message::text("system", "sys"),
            Message::tool_result("call_1", "lookup", "result text"),
        ];
        let wire = request_wire(&provider, &messages, &sample_tools());
        let last = &wire["messages"][0]["content"][0];
        assert_eq!(last["type"], "tool_result");
        assert_eq!(
            last["cache_control"],
            serde_json::json!({"type": "ephemeral"})
        );

        // Assistant tool call as the final message.
        let messages = vec![
            Message::text("system", "sys"),
            Message::assistant_tool_calls(
                "",
                vec![crate::ToolCall {
                    name: "lookup".to_string(),
                    arguments: serde_json::json!({"q": "x"}),
                    id: "call_1".to_string(),
                }],
            ),
        ];
        let wire = request_wire(&provider, &messages, &sample_tools());
        let last = &wire["messages"][0]["content"][0];
        assert_eq!(last["type"], "tool_use");
        assert_eq!(
            last["cache_control"],
            serde_json::json!({"type": "ephemeral"})
        );

        // Vision message: breakpoint lands on the trailing text block.
        let messages = vec![
            Message::text("system", "sys"),
            Message::text("user", "what is this?").with_images(vec![crate::MessageImage {
                data: "aGVsbG8=".to_string(),
                mime: "image/png".to_string(),
            }]),
        ];
        let wire = request_wire(&provider, &messages, &[]);
        let content = &wire["messages"][0]["content"];
        assert_eq!(content[0]["type"], "image");
        assert!(content[0].get("cache_control").is_none());
        assert_eq!(content[1]["type"], "text");
        assert_eq!(
            content[1]["cache_control"],
            serde_json::json!({"type": "ephemeral"})
        );
    }

    #[test]
    fn prompt_cache_skips_empty_system_empty_last_message_and_no_messages() {
        let provider = AnthropicProvider::new(Some("k".into()));

        // No system prompt + empty last message: no breakpoints at all,
        // and the wire shapes are unchanged.
        let messages = vec![Message::text("user", "")];
        let wire = request_wire(&provider, &messages, &[]);
        assert!(wire["system"].is_null());
        assert_eq!(wire["messages"][0]["content"], "");
        assert_eq!(count_cache_controls(&wire), 0);

        // Empty system text: plain-string form, no system breakpoint.
        let messages = vec![Message::text("system", "   "), Message::text("user", "hi")];
        let wire = request_wire(&provider, &messages, &[]);
        assert_eq!(wire["system"], "   ");
        assert_eq!(count_cache_controls(&wire), 1);

        // System-only conversation: one (system) breakpoint, no panic.
        let messages = vec![Message::text("system", "only system")];
        let wire = request_wire(&provider, &messages, &[]);
        assert_eq!(wire["messages"], serde_json::json!([]));
        assert_eq!(count_cache_controls(&wire), 1);

        // No messages at all: no panic, no breakpoints.
        let wire = request_wire(&provider, &[], &[]);
        assert_eq!(count_cache_controls(&wire), 0);
    }
}
