//! OpenAI model provider

use async_trait::async_trait;
use ravenbot_core::ModelProvider;
use serde::{Deserialize, Serialize};

use super::{
    citations, streaming, DeltaCallback, Message, ModelError, ModelProviderTrait, ModelResponse,
    StreamAccumulator, StreamChunk, ToolDefinition, Usage,
};

const BASE_URL: &str = "https://api.openai.com/v1";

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

pub struct OpenAIProvider {
    api_key: Option<String>,
    model_id: String,
    client: reqwest::Client,
}

impl OpenAIProvider {
    pub fn new(api_key: Option<String>) -> Self {
        Self {
            api_key,
            model_id: "gpt-4o".to_string(),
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
        stream: bool,
        on_delta: Option<&DeltaCallback>,
        _enable_reasoning: bool,
    ) -> Result<ModelResponse, ModelError> {
        // Most OpenAI-wire providers accept 0..=2, but some gateways cap at
        // 1 — clamp defensively instead of failing the run on a 400.
        let temperature = temperature.clamp(0.0, 2.0);
        let api_key = self
            .api_key
            .as_ref()
            .ok_or_else(|| ModelError::Auth("OpenAI API key not configured".to_string()))?;

        let chat_messages: Vec<ChatMessage> = messages
            .iter()
            .map(|m| {
                // Vision: text + inline image parts (data URI) when images present.
                // Native assistant tool_calls / tool results round-trip by id.
                ChatMessage {
                    role: m.role.clone(),
                    content: m.openai_content(),
                    tool_calls: m.openai_tool_calls(),
                    tool_call_id: m.tool_call_id.clone(),
                    name: m.name.clone(),
                }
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

        let response = self
            .client
            .post(format!("{}/chat/completions", BASE_URL))
            .header("Authorization", format!("Bearer {}", api_key))
            .header("Content-Type", "application/json")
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
            // Streaming path: parse SSE chunks, forward deltas live
            let mut acc = StreamAccumulator::new();
            let mut completed = false;
            let saw_done = streaming::consume_sse(response, |json| {
                acc.push_citations(json, "openai");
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
            let sources = citations::extract_citations(&raw, "openai");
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
impl ModelProviderTrait for OpenAIProvider {
    fn provider_type(&self) -> ModelProvider {
        ModelProvider::OpenAI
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

        let response = self
            .client
            .get(format!("{}/models", BASE_URL))
            .header("Authorization", format!("Bearer {}", api_key))
            .send()
            .await;

        Ok(response.is_ok())
    }
}
