use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use uuid::Uuid;

/// Message role in the conversation
///
/// The wire format is lowercase (`"user"`, `"assistant"`, …), matching the
/// TypeScript `MessageRole` and optimistic browser messages. Capitalized
/// aliases preserve compatibility with previously emitted payloads.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MessageRole {
    /// User message
    #[serde(alias = "User")]
    User,
    /// Assistant (bot) message
    #[serde(alias = "Assistant")]
    Assistant,
    /// System message
    #[serde(alias = "System")]
    System,
    /// Tool call or result
    #[serde(alias = "Tool")]
    Tool,
}

/// Status of a checklist item in a structured message
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ChecklistStatus {
    /// Not yet started
    Pending,
    /// Currently in progress
    InProgress,
    /// Completed successfully
    Completed,
    /// Failed
    Failed,
    /// Skipped
    Skipped,
}

/// An attachment to a message
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attachment {
    /// Unique identifier
    pub id: Uuid,
    /// File name
    pub name: String,
    /// MIME type
    pub mime_type: String,
    /// File size in bytes
    pub size: u64,
    /// Path to the file (stored locally)
    pub path: String,
    /// Inline base64 payload (for pasted/dropped images sent without disk IO)
    #[serde(default)]
    pub data: Option<String>,
    /// Whether this attachment is an image the model can see
    #[serde(default)]
    pub is_image: bool,
}

/// A checklist item in a structured message
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChecklistItem {
    /// Label for the task
    pub label: String,
    /// Current status
    pub status: ChecklistStatus,
    /// Result or output (if completed)
    pub result: Option<String>,
    /// Link to a sub-thread (if delegated)
    pub thread_id: Option<Uuid>,
    /// Link to a sub-bot (if delegated)
    pub bot_id: Option<Uuid>,
}

/// One span of a turn's trace, persisted with the answer.
///
/// Offsets are relative to the start of the turn, so a trace stays meaningful
/// after reload and can be drawn as a waterfall without the wall clock of the
/// machine that produced it. `kind` is `model`, `tool`, `memory`, `context`, or
/// `delegation`; unknown kinds render neutrally.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TraceSpan {
    pub id: String,
    pub kind: String,
    pub label: String,
    /// Milliseconds from the start of the turn to the start of this span.
    pub started_ms: u64,
    pub duration_ms: u64,
    #[serde(default)]
    pub failed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl TraceSpan {
    pub fn new(
        id: impl Into<String>,
        kind: impl Into<String>,
        label: impl Into<String>,
        started_ms: u64,
        duration_ms: u64,
    ) -> Self {
        Self {
            id: id.into(),
            kind: kind.into(),
            label: label.into(),
            started_ms,
            duration_ms,
            failed: false,
            detail: None,
        }
    }

    pub fn failed(mut self) -> Self {
        self.failed = true;
        self
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// The most spans kept on one message.
pub const MAX_MESSAGE_TRACE_SPANS: usize = 256;

/// A message in a thread
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    /// Unique identifier
    pub id: Uuid,
    /// Thread this message belongs to
    pub thread_id: Uuid,
    /// Message role
    pub role: MessageRole,
    /// Message content (text, or structured)
    pub content: MessageContent,
    /// Attachments
    pub attachments: Vec<Attachment>,
    /// Which bot spoke (None = human user / system). In office group threads
    /// this is the ONLY way to tell agents apart — the role is "assistant"
    /// for all of them, so the UI renders avatar+name from this field.
    #[serde(default)]
    pub sender_bot_id: Option<Uuid>,
    /// Human label for the sender ("You", or the bot's name/rank at send
    /// time). Denormalized so history survives renames/deletes.
    #[serde(default)]
    pub sender_name: Option<String>,
    /// Which message this quotes (a user reply, or office agent-to-agent discussion).
    #[serde(default)]
    pub reply_to_id: Option<Uuid>,
    /// Emoji reactions placed on this message, oldest first.
    ///
    /// Stored in `message_reactions` rather than in the message row because a
    /// reaction has its own lifecycle: it can be added and removed without
    /// rewriting the message, and the message text stays byte-for-byte the
    /// thing the model produced.
    #[serde(default)]
    pub reactions: Vec<String>,
    /// Estimated prompt tokens the model saw for this turn.
    ///
    /// Recorded on the assistant message so a reload can restore the composer's
    /// context meter before the next run emits a live `context` event. It is an
    /// estimate, not a provider billing figure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_used_tokens: Option<u64>,
    /// Context window used for that estimate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window_tokens: Option<u64>,
    /// Whether the turn compacted history before the model call.
    #[serde(default)]
    pub context_compacted: bool,
    /// Disjoint prompt-token buckets captured with the turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_system_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tool_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_memory_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_message_tokens: Option<u64>,
    /// Timestamp
    pub created_at: DateTime<Utc>,
}

/// One persisted emoji reaction on a message.
///
/// The app has a single human at the keyboard, so a reaction is identified by
/// the message and the emoji; the composite primary key in the database makes
/// "add" and "remove" a toggle rather than a count that can drift.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MessageReaction {
    /// Message the reaction belongs to.
    pub message_id: Uuid,
    /// The emoji itself (a short grapheme sequence, not an asset name).
    pub emoji: String,
    /// When it was first placed. Used for stable chip ordering.
    pub created_at: DateTime<Utc>,
}

/// Most citations one assistant message keeps. The cap bounds both persisted
/// message JSON and the number of live source events emitted during a run.
pub const MAX_MESSAGE_SOURCES: usize = 10;
/// Longest accepted source URL.
pub const MAX_SOURCE_URL_CHARS: usize = 2_000;
/// Longest source title or supporting snippet.
pub const MAX_SOURCE_TITLE_CHARS: usize = 300;
pub const MAX_SOURCE_SNIPPET_CHARS: usize = 1_000;

/// A web source (citation) backing an assistant answer
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Source {
    /// Source URL
    pub url: String,
    /// Source title
    pub title: String,
    /// Optional snippet of the supporting content
    #[serde(default)]
    pub snippet: Option<String>,
    /// Provider that supplied native grounding metadata; tool sources leave this unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

impl Source {
    /// Validate and bound untrusted provider/tool citation metadata. Only web
    /// URLs can reach the platform opener; control characters and oversized
    /// fields are dropped rather than persisted.
    pub fn sanitized(
        raw_url: &str,
        raw_title: Option<&str>,
        raw_snippet: Option<&str>,
    ) -> Option<Self> {
        Self::sanitized_with_provider(raw_url, raw_title, raw_snippet, None)
    }

    /// Provider-aware variant used by native citation parsers.
    pub fn sanitized_with_provider(
        raw_url: &str,
        raw_title: Option<&str>,
        raw_snippet: Option<&str>,
        provider: Option<&str>,
    ) -> Option<Self> {
        let url = raw_url.trim();
        if url.is_empty()
            || url.chars().count() > MAX_SOURCE_URL_CHARS
            || url.chars().any(|ch| ch.is_control() || ch.is_whitespace())
            || url.contains('\\')
        {
            return None;
        }
        let lower = url.to_ascii_lowercase();
        let authority = lower
            .strip_prefix("http://")
            .or_else(|| lower.strip_prefix("https://"))
            .unwrap_or_default();
        let authority = authority.split(['/', '?', '#']).next().unwrap_or_default();
        if authority.is_empty() {
            return None;
        }
        let parsed = crate::net::validate_http_url(url).ok()?;
        let url = parsed.to_string();
        if url.chars().count() > MAX_SOURCE_URL_CHARS {
            return None;
        }
        let title = raw_title
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .unwrap_or(&url);
        let snippet = raw_snippet
            .map(str::trim)
            .filter(|snippet| !snippet.is_empty());
        Some(Self {
            url: url.to_string(),
            title: clip_source_text(title, MAX_SOURCE_TITLE_CHARS),
            snippet: snippet.map(|text| clip_source_text(text, MAX_SOURCE_SNIPPET_CHARS)),
            provider: provider
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| clip_source_text(value, 40)),
        })
    }

    /// Stable identity for citation deduplication. Fragments are ignored because
    /// two provider annotations often point at different spans of one document.
    pub fn dedupe_key(&self) -> String {
        let Ok(mut url) = crate::net::validate_http_url(&self.url) else {
            return self.url.clone();
        };
        url.set_fragment(None);
        url.to_string()
    }
}

fn clip_source_text(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut clipped: String = text.chars().take(max).collect();
    clipped.push('…');
    clipped
}

/// Append a source once, preserving provider/tool order and the global cap.
/// Returns `true` when the collection changed, including duplicate metadata
/// enrichment, so callers can publish an updated live snapshot.
pub fn push_source_unique(sources: &mut Vec<Source>, source: Source) -> bool {
    let key = source.dedupe_key();
    if let Some(existing) = sources
        .iter_mut()
        .find(|existing| existing.dedupe_key() == key)
    {
        let mut changed = false;
        if existing.title == existing.url && source.title != source.url {
            existing.title = source.title;
            changed = true;
        }
        if existing.snippet.is_none() && source.snippet.is_some() {
            existing.snippet = source.snippet;
            changed = true;
        }
        if existing.provider.is_none() && source.provider.is_some() {
            existing.provider = source.provider;
            changed = true;
        }
        return changed;
    }
    if sources.len() >= MAX_MESSAGE_SOURCES {
        return false;
    }
    sources.push(source);
    true
}

/// Run-wide citation accumulator. Provider citations are kept ahead of tool
/// sources so ten early search results cannot crowd out citations from the final
/// answer. Duplicates enrich the provider copy without changing its position.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceAccumulator {
    provider: Vec<Source>,
    tools: Vec<Source>,
}

impl SourceAccumulator {
    pub fn push_provider(&mut self, source: Source) -> bool {
        push_source_unique(&mut self.provider, source)
    }

    pub fn extend_provider(&mut self, sources: impl IntoIterator<Item = Source>) -> bool {
        let mut changed = false;
        for source in sources {
            changed |= self.push_provider(source);
        }
        changed
    }

    pub fn push_tool(&mut self, source: Source) -> bool {
        push_source_unique(&mut self.tools, source)
    }

    pub fn extend_tool(&mut self, sources: impl IntoIterator<Item = Source>) -> bool {
        let mut changed = false;
        for source in sources {
            changed |= self.push_tool(source);
        }
        changed
    }

    /// Stable bounded snapshot used for live events and final persistence.
    pub fn snapshot(&self) -> Vec<Source> {
        let mut merged = self.provider.clone();
        for source in &self.tools {
            push_source_unique(&mut merged, source.clone());
        }
        merged
    }

    pub fn is_empty(&self) -> bool {
        self.provider.is_empty() && self.tools.is_empty()
    }
}

/// Maximum inline citation markers persisted with one assistant message.
pub const MAX_MESSAGE_CITATION_ANCHORS: usize = 64;

/// A clickable inline citation endpoint into a message's Markdown source.
///
/// Offsets are half-open UTF-16 code units, matching JavaScript string indexing.
/// The source index always refers to the final validated `sources` snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitationAnchor {
    pub source_index: u32,
    pub start: u32,
    pub end: u32,
}

impl CitationAnchor {
    /// Validate an untrusted provider/IPC anchor against the final text and
    /// source list. Boundaries that split a surrogate pair are rejected.
    pub fn sanitized(
        source_index: u32,
        start: u32,
        end: u32,
        text: &str,
        source_count: usize,
    ) -> Option<Self> {
        if source_index as usize >= source_count || start >= end {
            return None;
        }
        let utf16_len = text.encode_utf16().count() as u32;
        if end > utf16_len || !utf16_boundary(text, start) || !utf16_boundary(text, end) {
            return None;
        }
        Some(Self {
            source_index,
            start,
            end,
        })
    }
}

fn utf16_boundary(text: &str, offset: u32) -> bool {
    if offset as usize > text.encode_utf16().count() {
        return false;
    }
    text.encode_utf16()
        .nth(offset as usize)
        .is_none_or(|unit| !(0xdc00..=0xdfff).contains(&unit))
}

/// Validate, deduplicate, sort, and cap anchors against the final source list.
pub fn normalize_citation_anchors(
    text: &str,
    sources: &[Source],
    anchors: impl IntoIterator<Item = CitationAnchor>,
) -> Vec<CitationAnchor> {
    let mut out = Vec::new();
    for anchor in anchors {
        let Some(anchor) = CitationAnchor::sanitized(
            anchor.source_index,
            anchor.start,
            anchor.end,
            text,
            sources.len(),
        ) else {
            continue;
        };
        if !out.contains(&anchor) {
            out.push(anchor);
        }
        if out.len() >= MAX_MESSAGE_CITATION_ANCHORS {
            break;
        }
    }
    out.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then_with(|| a.end.cmp(&b.end))
            .then_with(|| a.source_index.cmp(&b.source_index))
    });
    out
}

/// Content of a message - can be plain text or structured
/**
 * One tool invocation an agent made while producing a message.
 *
 * The schema already had `MessageContent::ToolCall` and `::ToolResult` variants,
 * and nothing ever constructed them — so every tool an agent ran during a turn
 * existed only as a transient SSE marker in the front end and was gone the moment
 * the page reloaded. What the user saw after a reload was an answer with no
 * account of how it was reached: "fixed three files" with no files.
 *
 * Kept on the assistant message rather than as its own rows for two reasons.
 * Separate rows would enter the transcript the model reads back as history, so
 * the model would be handed its own tool calls as if the user had said them.
 * And a tool call belongs to the turn that made it — detached rows can be
 * reordered, orphaned by a failed run, or orphaned by a message that was
 * deleted, none of which has a meaning.
 *
 * One row per turn, `serde(default)` like `reasoning`, so no migration: existing
 * rows decode with an empty vec.
 */
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolTrace {
    /// The skill name as the model called it. Displayed, so it must survive.
    pub name: String,
    /// Arguments, as given. Useful precisely when the answer looks wrong.
    #[serde(default)]
    pub arguments: serde_json::Value,
    /// Truncated result. The full result can be megabytes; the answer to "did it
    /// work and what did it say" fits in a few hundred bytes.
    #[serde(default)]
    pub result: serde_json::Value,
    #[serde(default)]
    pub is_error: bool,
    /// Wall-clock milliseconds. A turn that felt slow is usually one call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// User-configured per-call price for a paid tool, when one exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
}

/// How many tool traces one message keeps.
///
/// A bounded answer to "an agent can loop". The cap is generous — 64 calls is a
/// long turn by any measure — and hitting it means the trace itself was telling
/// you something. Entries are kept oldest-first, because the first call is the
/// one that set the turn's direction and the last ones are usually retries of it.
pub const MAX_MESSAGE_TOOL_TRACES: usize = 64;

impl ToolTrace {
    /// Cap a stored result so one file-read cannot make a message unbounded.
    const MAX_RESULT_CHARS: usize = 4_000;
    /// Cap arguments for the same reason — a pasted document is not an argument.
    const MAX_ARGS_CHARS: usize = 2_000;

    pub fn new(name: impl Into<String>, arguments: serde_json::Value) -> Self {
        Self {
            name: name.into(),
            arguments: Self::clip(arguments, Self::MAX_ARGS_CHARS),
            result: serde_json::Value::Null,
            is_error: false,
            duration_ms: None,
            cost: None,
        }
    }

    pub fn with_result(mut self, result: serde_json::Value, is_error: bool) -> Self {
        self.result = Self::clip(result, Self::MAX_RESULT_CHARS);
        self.is_error = is_error;
        self
    }

    pub fn with_duration_ms(mut self, ms: u64) -> Self {
        self.duration_ms = Some(ms);
        self
    }

    pub fn with_cost(mut self, cost: f64) -> Self {
        self.cost = Some(cost);
        self
    }

    /// Clip a JSON value by rendering it to a string and truncating.
    ///
    /// Truncating the rendered form rather than the JSON structure keeps the
    /// value parseable by whatever reads it next — a half-cut JSON object would
    /// not be, and an unparsable trace is worse than a short one.
    fn clip(value: serde_json::Value, max: usize) -> serde_json::Value {
        let rendered = match &value {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        if rendered.chars().count() <= max {
            return value;
        }
        let cut: String = rendered.chars().take(max).collect();
        serde_json::Value::String(format!("{cut}…"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum MessageContent {
    /// Plain text message
    Text {
        text: String,
        /// Web sources/citations backing this message (empty for most messages)
        #[serde(default)]
        sources: Vec<Source>,
        /// Inline citation endpoints into `text` (empty for legacy messages).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        citation_anchors: Vec<CitationAnchor>,
        /**
         * The model's reasoning for this message, across every round of the run
         * that produced it.
         *
         * A field of its own rather than `<think>` markers inside `text`, because
         * the two were indistinguishable in practice: the streamed buffer was
         * cleared at each tool round so the trace vanished, an interrupted stream
         * left the markers open in the user's paragraph, and a renderer that
         * missed a marker showed private notes as answer text. Stored apart, the
         * reasoning cannot leak into the answer no matter how the front end is
         * written.
         *
         * `serde(default)` because `content` is stored as a JSON blob, so this
         * needs no migration — every existing row decodes with `None`.
         */
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reasoning: Option<String>,
        /**
         * Every tool this message's turn ran, in order.
         *
         * On the message rather than as separate `ToolCall` rows because rows
         * would be fed back to the model as history, and because a tool call
         * belongs to the turn that made it — a detached row can be orphaned by a
         * failed run or a deleted message, which has no meaning.
         */
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tools: Vec<ToolTrace>,
        /// The turn's model/tool/memory spans, for the trace waterfall.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        spans: Vec<TraceSpan>,
    },
    /// Structured checklist message
    Checklist {
        text: Option<String>,
        items: Vec<ChecklistItem>,
    },
    /// Tool call
    ToolCall {
        tool_name: String,
        arguments: serde_json::Value,
    },
    /// Tool result
    ToolResult {
        tool_name: String,
        result: serde_json::Value,
        is_error: bool,
    },
}

impl Message {
    /// Create a new user message
    pub fn user(thread_id: Uuid, text: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            thread_id,
            role: MessageRole::User,
            content: MessageContent::Text {
                text: text.into(),
                sources: Vec::new(),
                citation_anchors: Vec::new(),
                reasoning: None,
                tools: Vec::new(),
                spans: Vec::new(),
            },
            attachments: Vec::new(),
            sender_bot_id: None,
            sender_name: Some("You".to_string()),
            reply_to_id: None,
            reactions: Vec::new(),
            context_used_tokens: None,
            context_window_tokens: None,
            context_compacted: false,
            context_system_tokens: None,
            context_tool_tokens: None,
            context_memory_tokens: None,
            context_message_tokens: None,
            created_at: Utc::now(),
        }
    }

    /// Create a new assistant message
    pub fn assistant(thread_id: Uuid, text: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            thread_id,
            role: MessageRole::Assistant,
            content: MessageContent::Text {
                text: text.into(),
                sources: Vec::new(),
                citation_anchors: Vec::new(),
                reasoning: None,
                tools: Vec::new(),
                spans: Vec::new(),
            },
            attachments: Vec::new(),
            sender_bot_id: None,
            sender_name: None,
            reply_to_id: None,
            reactions: Vec::new(),
            context_used_tokens: None,
            context_window_tokens: None,
            context_compacted: false,
            context_system_tokens: None,
            context_tool_tokens: None,
            context_memory_tokens: None,
            context_message_tokens: None,
            created_at: Utc::now(),
        }
    }

    /// Create a new assistant message spoken by a specific bot (office rooms).
    pub fn assistant_from_bot(
        thread_id: Uuid,
        bot_id: Uuid,
        bot_name: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        let mut msg = Self::assistant(thread_id, text);
        msg.sender_bot_id = Some(bot_id);
        msg.sender_name = Some(bot_name.into());
        msg
    }

    /// Create a new assistant message with web sources/citations
    pub fn assistant_with_sources(
        thread_id: Uuid,
        text: impl Into<String>,
        sources: Vec<Source>,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            thread_id,
            role: MessageRole::Assistant,
            content: MessageContent::Text {
                text: text.into(),
                sources,
                citation_anchors: Vec::new(),
                reasoning: None,
                tools: Vec::new(),
                spans: Vec::new(),
            },
            attachments: Vec::new(),
            sender_bot_id: None,
            sender_name: None,
            reply_to_id: None,
            reactions: Vec::new(),
            context_used_tokens: None,
            context_window_tokens: None,
            context_compacted: false,
            context_system_tokens: None,
            context_tool_tokens: None,
            context_memory_tokens: None,
            context_message_tokens: None,
            created_at: Utc::now(),
        }
    }

    /// An assistant reply that carries its reasoning separately from its answer.
    ///
    /// The reasoning is passed through rather than wrapped in markers so it stays
    /// a distinct thing all the way to the renderer. `strip_thinking` below exists
    /// for the messages written before this field did, which still carry markers
    /// inside their text.
    pub fn assistant_with_reasoning(
        thread_id: Uuid,
        text: impl Into<String>,
        reasoning: impl Into<String>,
        sources: Vec<Source>,
    ) -> Self {
        let reasoning = reasoning.into();
        let reasoning = if reasoning.trim().is_empty() {
            None
        } else {
            Some(reasoning)
        };
        Self {
            id: Uuid::new_v4(),
            thread_id,
            role: MessageRole::Assistant,
            content: MessageContent::Text {
                text: text.into(),
                sources,
                citation_anchors: Vec::new(),
                reasoning,
                tools: Vec::new(),
                spans: Vec::new(),
            },
            attachments: Vec::new(),
            sender_bot_id: None,
            sender_name: None,
            reply_to_id: None,
            reactions: Vec::new(),
            context_used_tokens: None,
            context_window_tokens: None,
            context_compacted: false,
            context_system_tokens: None,
            context_tool_tokens: None,
            context_memory_tokens: None,
            context_message_tokens: None,
            created_at: Utc::now(),
        }
    }

    /// Create an assistant reply with sources and validated inline citation
    /// anchors. Anchors are normalized against the final text/source snapshot.
    pub fn assistant_with_citations(
        thread_id: Uuid,
        text: impl Into<String>,
        reasoning: impl Into<String>,
        sources: Vec<Source>,
        citation_anchors: Vec<CitationAnchor>,
    ) -> Self {
        let text = text.into();
        let citation_anchors = normalize_citation_anchors(&text, &sources, citation_anchors);
        let mut message = Self::assistant_with_reasoning(thread_id, text, reasoning, sources);
        if let MessageContent::Text {
            citation_anchors: anchors,
            ..
        } = &mut message.content
        {
            *anchors = citation_anchors;
        }
        message
    }

    /**
     * Pull any `<think>` block out of a message body, returning it separately.
     *
     * For messages stored before `MessageContent::Text::reasoning` existed, whose
     * text still carries the markers. Handles *every* block, not just the first:
     * a run is many model rounds and each contributed one, so a single-regex
     * version silently dropped all but the first and left the rest in the answer
     * as raw markup.
     *
     * Returns `None` when there is nothing to lift, which is the common case now.
     */
    pub fn split_thinking(text: &str) -> (String, Option<String>) {
        if !text.to_ascii_lowercase().contains("<think>") {
            return (text.to_string(), None);
        }
        let mut body = String::with_capacity(text.len());
        let mut thinking: Vec<String> = Vec::new();
        let mut rest = text;
        // Loop rather than a single `replace`, because a model can emit more than
        // one block and a run of rounds produced several.
        while let Some(start) = rest.to_ascii_lowercase().find("<think>") {
            let (before, after_open) = rest.split_at(start + "<think>".len());
            body.push_str(before);
            match after_open.to_ascii_lowercase().find("</think>") {
                Some(end) => {
                    let (block, tail) = after_open.split_at(end);
                    let block = block.trim();
                    if !block.is_empty() {
                        thinking.push(block.to_string());
                    }
                    rest = &tail["</think>".len()..];
                }
                // Unterminated: a stream cut mid-thought. Treated as reasoning so
                // it cannot be shown as answer text.
                None => {
                    let block = after_open.trim();
                    if !block.is_empty() {
                        thinking.push(block.to_string());
                    }
                    rest = "";
                }
            }
        }
        body.push_str(rest);
        let joined = if thinking.is_empty() {
            None
        } else {
            Some(thinking.join("\n\n"))
        };
        (body.trim().to_string(), joined)
    }

    /// Create a new checklist message
    pub fn checklist(thread_id: Uuid, items: Vec<ChecklistItem>) -> Self {
        Self {
            id: Uuid::new_v4(),
            thread_id,
            role: MessageRole::Assistant,
            content: MessageContent::Checklist { text: None, items },
            attachments: Vec::new(),
            sender_bot_id: None,
            sender_name: None,
            reply_to_id: None,
            reactions: Vec::new(),
            context_used_tokens: None,
            context_window_tokens: None,
            context_compacted: false,
            context_system_tokens: None,
            context_tool_tokens: None,
            context_memory_tokens: None,
            context_message_tokens: None,
            created_at: Utc::now(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn message_roles_round_trip_as_frontend_lowercase_values() {
        let user = Message::user(Uuid::new_v4(), "hi");
        let assistant = Message::assistant(Uuid::new_v4(), "hello");

        assert_eq!(
            serde_json::to_value(&user.role).expect("serialize user role"),
            Value::String("user".to_string())
        );
        assert_eq!(
            serde_json::to_value(&assistant.role).expect("serialize assistant role"),
            Value::String("assistant".to_string())
        );
        assert_eq!(
            serde_json::from_value::<Message>(serde_json::to_value(&user).expect("serialize user"))
                .expect("deserialize user")
                .role,
            MessageRole::User
        );
    }

    #[test]
    fn sources_are_bounded_web_only_and_deduplicated() {
        let source = Source::sanitized(
            " https://example.com/a#section ",
            Some("  Example title  "),
            Some(" supporting text "),
        )
        .expect("web source");
        assert_eq!(source.url, "https://example.com/a#section");
        assert_eq!(source.title, "Example title");
        assert_eq!(source.snippet.as_deref(), Some("supporting text"));
        assert_eq!(source.dedupe_key(), "https://example.com/a");

        let mut sources = Vec::new();
        assert!(push_source_unique(&mut sources, source.clone()));
        assert!(!push_source_unique(
            &mut sources,
            Source::sanitized("https://example.com/a#other", None, None).unwrap(),
        ));
        assert_eq!(sources.len(), 1);

        let mut enriched =
            vec![Source::sanitized("https://example.com/enrich", None, None).unwrap()];
        assert!(push_source_unique(
            &mut enriched,
            Source::sanitized_with_provider(
                "https://example.com/enrich#part",
                Some("Better title"),
                Some("Better snippet"),
                Some("openai"),
            )
            .unwrap(),
        ));
        assert_eq!(enriched[0].title, "Better title");
        assert_eq!(enriched[0].snippet.as_deref(), Some("Better snippet"));
        assert_eq!(enriched[0].provider.as_deref(), Some("openai"));
        for unsafe_url in [
            "javascript:alert(1)",
            "file:///tmp/secret",
            "http://",
            "http:///path",
            "https://example.com/a b",
            "https://user:pass@example.com/",
            "http://169.254.169.254/latest/meta-data",
            "http://metadata.google.internal/computeMetadata/v1",
            "http://metadata.google.internal./computeMetadata/v1",
            "http://[fd00:ec2::254]/",
            "http://[::ffff:169.254.169.254]/",
            "http://[fe90::1]/",
        ] {
            assert!(
                Source::sanitized(unsafe_url, None, None).is_none(),
                "{unsafe_url}"
            );
        }
        let long = Source::sanitized(
            "https://example.com",
            Some(&"t".repeat(MAX_SOURCE_TITLE_CHARS + 20)),
            Some(&"s".repeat(MAX_SOURCE_SNIPPET_CHARS + 20)),
        )
        .unwrap();
        assert_eq!(long.title.chars().count(), MAX_SOURCE_TITLE_CHARS + 1);
        assert_eq!(
            long.snippet.unwrap().chars().count(),
            MAX_SOURCE_SNIPPET_CHARS + 1
        );
    }

    #[test]
    fn source_accumulator_prioritizes_provider_citations_and_enriches_duplicates() {
        let mut accumulator = SourceAccumulator::default();
        accumulator.push_tool(
            Source::sanitized("https://example.com/doc", None, Some("Tool excerpt")).unwrap(),
        );
        accumulator.push_provider(
            Source::sanitized_with_provider(
                "https://example.com/doc#citation",
                Some("Provider title"),
                None,
                Some("openai"),
            )
            .unwrap(),
        );
        accumulator
            .push_tool(Source::sanitized("https://example.com/tool", Some("Tool"), None).unwrap());
        let snapshot = accumulator.snapshot();
        assert_eq!(snapshot.len(), 2);
        assert_eq!(snapshot[0].title, "Provider title");
        assert_eq!(snapshot[0].snippet.as_deref(), Some("Tool excerpt"));
        assert_eq!(snapshot[0].provider.as_deref(), Some("openai"));
        assert_eq!(snapshot[1].url, "https://example.com/tool");

        let restored: SourceAccumulator =
            serde_json::from_value(serde_json::to_value(&accumulator).unwrap()).unwrap();
        assert_eq!(restored.snapshot(), snapshot);
    }

    #[test]
    fn legacy_sources_decode_without_provider_metadata() {
        let source: Source = serde_json::from_value(serde_json::json!({
            "url": "https://example.com",
            "title": "Example"
        }))
        .expect("legacy source");
        assert!(source.provider.is_none());
        assert!(source.snippet.is_none());
    }

    #[test]
    fn citation_anchors_validate_utf16_bounds_and_remap_against_sources() {
        let text = "A 😀 claim";
        let sources =
            vec![Source::sanitized("https://example.com", Some("Example"), None).unwrap()];
        let anchors = normalize_citation_anchors(
            text,
            &sources,
            [
                CitationAnchor {
                    source_index: 0,
                    start: 2,
                    end: 4,
                },
                CitationAnchor {
                    source_index: 0,
                    start: 3,
                    end: 4,
                },
                CitationAnchor {
                    source_index: 1,
                    start: 0,
                    end: 1,
                },
                CitationAnchor {
                    source_index: 0,
                    start: 0,
                    end: 99,
                },
                CitationAnchor {
                    source_index: 0,
                    start: 2,
                    end: 4,
                },
            ],
        );
        assert_eq!(
            anchors,
            vec![CitationAnchor {
                source_index: 0,
                start: 2,
                end: 4,
            }]
        );
    }

    #[test]
    fn legacy_text_content_decodes_without_citation_anchors() {
        let message: Message = serde_json::from_value(serde_json::json!({
            "id": Uuid::new_v4(),
            "thread_id": Uuid::new_v4(),
            "role": "assistant",
            "content": { "type": "Text", "text": "legacy" },
            "attachments": [],
            "created_at": "2026-01-01T00:00:00Z"
        }))
        .expect("legacy message");
        match message.content {
            MessageContent::Text {
                citation_anchors, ..
            } => assert!(citation_anchors.is_empty()),
            _ => panic!("expected text content"),
        }
    }

    #[test]
    fn message_role_accepts_legacy_capitalized_values() {
        assert_eq!(
            serde_json::from_value::<MessageRole>(json!("User")).expect("deserialize User"),
            MessageRole::User
        );
        assert_eq!(
            serde_json::from_value::<MessageRole>(json!("Assistant"))
                .expect("deserialize Assistant"),
            MessageRole::Assistant
        );
    }
}

#[cfg(test)]
mod trace_span_tests {
    use super::*;

    #[test]
    fn old_messages_decode_with_no_spans() {
        let msg: Message = serde_json::from_value(serde_json::json!({
            "id": Uuid::new_v4(),
            "thread_id": Uuid::new_v4(),
            "role": "assistant",
            "content": { "type": "Text", "text": "old" },
            "attachments": [],
            "created_at": "2026-01-01T00:00:00Z"
        }))
        .expect("legacy message decodes");
        match msg.content {
            MessageContent::Text { spans, .. } => assert!(spans.is_empty()),
            _ => panic!("expected text content"),
        }
    }

    #[test]
    fn spans_round_trip_and_keep_failure_detail() {
        let span = TraceSpan::new("s1", "memory", "Memory saved", 120, 40)
            .failed()
            .with_detail("updated preference");
        let value = serde_json::to_value(&span).expect("serialize span");
        let back: TraceSpan = serde_json::from_value(value).expect("deserialize span");
        assert_eq!(back.id, "s1");
        assert_eq!(back.kind, "memory");
        assert_eq!(back.started_ms, 120);
        assert!(back.failed);
        assert_eq!(back.detail.as_deref(), Some("updated preference"));
    }
}
