//! Defensive extraction of provider-native web citations.
//!
//! Providers disagree on where grounding metadata lives, so this module reads
//! only documented citation paths. It never recursively harvests arbitrary URLs
//! from model output and skips malformed entries without failing a completion.

use ravenbot_core::{normalize_citation_anchors, push_source_unique, CitationAnchor, Source};
use serde_json::Value;

const MAX_CANDIDATES: usize = 100;

fn push_object(source: &Value, provider: &str, out: &mut Vec<Source>) {
    let Some(url) = ["url", "uri", "source"].iter().find_map(|key| {
        source
            .get(*key)
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
    }) else {
        return;
    };
    let title = source.get("title").and_then(Value::as_str);
    let snippet = ["snippet", "content", "cited_text"].iter().find_map(|key| {
        source
            .get(*key)
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
    });
    if let Some(source) = Source::sanitized_with_provider(url, title, snippet, Some(provider)) {
        push_source_unique(out, source);
    }
}

fn push_annotations(value: &Value, provider: &str, out: &mut Vec<Source>) {
    let Some(annotations) = value.get("annotations").and_then(Value::as_array) else {
        return;
    };
    for annotation in annotations.iter().take(MAX_CANDIDATES) {
        if annotation.get("type").and_then(Value::as_str) != Some("url_citation") {
            continue;
        }
        if let Some(nested) = annotation.get("url_citation") {
            push_object(nested, provider, out);
        } else {
            // Responses-style flattened annotation.
            push_object(annotation, provider, out);
        }
    }
}

/// OpenAI/OpenRouter Chat Completions annotations and Responses-style output.
pub fn extract_openai(value: &Value, provider: &str) -> Vec<Source> {
    let mut out = Vec::new();
    if let Some(choices) = value.get("choices").and_then(Value::as_array) {
        if let Some(choice) = choices.first() {
            if let Some(message) = choice.get("message") {
                push_annotations(message, provider, &mut out);
            }
            if let Some(delta) = choice.get("delta") {
                push_annotations(delta, provider, &mut out);
            }
        }
    }
    push_annotations(value, provider, &mut out);
    if let Some(output) = value.get("output").and_then(Value::as_array) {
        for item in output.iter().take(MAX_CANDIDATES) {
            if let Some(content) = item.get("content").and_then(Value::as_array) {
                for block in content.iter().take(MAX_CANDIDATES) {
                    push_annotations(block, provider, &mut out);
                }
            }
        }
    }
    out
}

/// A URL citation whose offsets are resolved only after the final text and
/// deduplicated source list are known. Missing/non-integer offsets stay absent
/// so one malformed annotation cannot discard otherwise valid citations.
#[derive(Debug, Clone)]
pub(crate) struct OpenAiCitationAnchor {
    url: String,
    start: Option<u32>,
    end: Option<u32>,
}

fn citation_offset(value: &Value, key: &str) -> Option<u32> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|offset| u32::try_from(offset).ok())
}

fn annotation_offset(annotation: &Value, citation: &Value, key: &str) -> Option<u32> {
    citation_offset(citation, key).or_else(|| citation_offset(annotation, key))
}

fn push_openai_anchor_candidates(value: &Value, out: &mut Vec<OpenAiCitationAnchor>) {
    let Some(annotations) = value.get("annotations").and_then(Value::as_array) else {
        return;
    };
    for annotation in annotations.iter().take(MAX_CANDIDATES) {
        if annotation.get("type").and_then(Value::as_str) != Some("url_citation") {
            continue;
        }
        let citation = annotation.get("url_citation").unwrap_or(annotation);
        let Some(url) = citation
            .get("url")
            .and_then(Value::as_str)
            .filter(|url| !url.trim().is_empty())
        else {
            continue;
        };
        out.push(OpenAiCitationAnchor {
            url: url.to_string(),
            start: annotation_offset(annotation, citation, "start_index"),
            end: annotation_offset(annotation, citation, "end_index"),
        });
    }
}

/// Extract OpenAI/OpenRouter URL-citation candidates from the same documented
/// annotation locations used for footer sources.
pub(crate) fn extract_openai_citation_anchors(value: &Value) -> Vec<OpenAiCitationAnchor> {
    let mut out = Vec::new();
    if let Some(choices) = value.get("choices").and_then(Value::as_array) {
        if let Some(choice) = choices.first() {
            if let Some(message) = choice.get("message") {
                push_openai_anchor_candidates(message, &mut out);
            }
            if let Some(delta) = choice.get("delta") {
                push_openai_anchor_candidates(delta, &mut out);
            }
        }
    }
    push_openai_anchor_candidates(value, &mut out);
    if let Some(output) = value.get("output").and_then(Value::as_array) {
        for item in output.iter().take(MAX_CANDIDATES) {
            if let Some(content) = item.get("content").and_then(Value::as_array) {
                for block in content.iter().take(MAX_CANDIDATES) {
                    push_openai_anchor_candidates(block, &mut out);
                }
            }
        }
    }
    out
}

/// Remap provider URLs to the final source snapshot, then validate UTF-16
/// offsets, deduplicate, sort, and cap the resulting anchors.
pub(crate) fn normalize_openai_citation_anchors(
    text: &str,
    sources: &[Source],
    candidates: &[OpenAiCitationAnchor],
) -> Vec<CitationAnchor> {
    let anchors = candidates.iter().filter_map(|candidate| {
        let start = candidate.start?;
        let end = candidate.end?;
        let source = Source::sanitized(&candidate.url, None, None)?;
        let key = source.dedupe_key();
        let source_index = sources
            .iter()
            .position(|source| source.dedupe_key() == key)?;
        Some(CitationAnchor {
            source_index: u32::try_from(source_index).ok()?,
            start,
            end,
        })
    });
    normalize_citation_anchors(text, sources, anchors)
}

/// Perplexity search results, xAI URL lists, and legacy URL-only citations.
pub fn extract_search_results(value: &Value, provider: &str) -> Vec<Source> {
    let mut out = Vec::new();
    if let Some(results) = value.get("search_results").and_then(Value::as_array) {
        for result in results.iter().take(MAX_CANDIDATES) {
            push_object(result, provider, &mut out);
        }
    }
    if let Some(citations) = value.get("citations").and_then(Value::as_array) {
        for citation in citations.iter().take(MAX_CANDIDATES) {
            if let Some(url) = citation.as_str() {
                if let Some(source) =
                    Source::sanitized_with_provider(url, None, None, Some(provider))
                {
                    push_source_unique(&mut out, source);
                }
            } else {
                push_object(citation, provider, &mut out);
            }
        }
    }
    out
}

fn push_anthropic_block(block: &Value, provider: &str, out: &mut Vec<Source>) {
    if let Some(citations) = block.get("citations").and_then(Value::as_array) {
        for citation in citations.iter().take(MAX_CANDIDATES) {
            if matches!(
                citation.get("type").and_then(Value::as_str),
                Some("web_search_result_location" | "search_result_location")
            ) {
                // Some gateways put an HTTP source directly in `source`.
                push_object(citation, provider, out);
            }
        }
    }
    if block.get("type").and_then(Value::as_str) == Some("web_search_tool_result") {
        if let Some(results) = block.get("content").and_then(Value::as_array) {
            for result in results.iter().take(MAX_CANDIDATES) {
                push_object(result, provider, out);
            }
        }
    }
}

/// Anthropic text citations and native web-search result blocks.
pub fn extract_anthropic(value: &Value, provider: &str) -> Vec<Source> {
    let mut out = Vec::new();
    if let Some(blocks) = value.get("content").and_then(Value::as_array) {
        for block in blocks.iter().take(MAX_CANDIDATES) {
            push_anthropic_block(block, provider, &mut out);
        }
    }
    if let Some(block) = value.get("content_block") {
        push_anthropic_block(block, provider, &mut out);
    }
    if let Some(citation) = value.pointer("/delta/citation") {
        if matches!(
            citation.get("type").and_then(Value::as_str),
            Some("web_search_result_location" | "search_result_location")
        ) {
            push_object(citation, provider, &mut out);
        }
    }
    out
}

/// Gemini grounding chunks, for gateways that expose the native shape.
pub fn extract_gemini(value: &Value, provider: &str) -> Vec<Source> {
    let mut out = Vec::new();
    let Some(candidates) = value.get("candidates").and_then(Value::as_array) else {
        return out;
    };
    let Some(chunks) = candidates
        .first()
        .and_then(|candidate| candidate.pointer("/groundingMetadata/groundingChunks"))
        .and_then(Value::as_array)
    else {
        return out;
    };
    for chunk in chunks.iter().take(MAX_CANDIDATES) {
        let Some(web) = chunk.get("web") else {
            continue;
        };
        let Some(uri) = web.get("uri").and_then(Value::as_str) else {
            continue;
        };
        let title = web.get("title").and_then(Value::as_str);
        if let Some(source) = Source::sanitized_with_provider(uri, title, None, Some(provider)) {
            push_source_unique(&mut out, source);
        }
    }
    out
}

/// Merge all explicitly supported native citation shapes in stable order.
pub fn extract_citations(value: &Value, provider: &str) -> Vec<Source> {
    let mut out = Vec::new();
    for extractor in [
        extract_openai as fn(&Value, &str) -> Vec<Source>,
        extract_search_results,
        extract_anthropic,
        extract_gemini,
    ] {
        for source in extractor(value, provider) {
            push_source_unique(&mut out, source);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_openai_and_openrouter_annotations_with_snippets() {
        let value = json!({
            "choices": [{
                "message": {
                    "annotations": [
                        {"type": "url_citation", "url_citation": {
                            "url": "https://EXAMPLE.com:443/a/../doc#part",
                            "title": "Docs",
                            "snippet": "",
                            "content": "Supporting excerpt"
                        }},
                        {"type": "url_citation", "url": "https://example.com/doc#other", "title": "Duplicate"},
                        {"type": "file_citation", "url": "https://ignored.example"}
                    ]
                }
            }]
        });
        let sources = extract_citations(&value, "openrouter");
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].url, "https://example.com/doc#part");
        assert_eq!(sources[0].title, "Docs");
        assert_eq!(sources[0].snippet.as_deref(), Some("Supporting excerpt"));
        assert_eq!(sources[0].provider.as_deref(), Some("openrouter"));
    }

    #[test]
    fn extracts_search_results_url_lists_and_anthropic_citations() {
        let perplexity = json!({
            "search_results": [{"url": "https://example.com/a", "title": "A", "snippet": "Proof"}],
            "citations": ["https://example.com/b", "file:///tmp/secret"]
        });
        let sources = extract_citations(&perplexity, "perplexity");
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].snippet.as_deref(), Some("Proof"));

        let anthropic = json!({
            "content": [{
                "type": "text",
                "text": "Answer",
                "citations": [{
                    "type": "web_search_result_location",
                    "url": "https://docs.example.com",
                    "title": "Documentation",
                    "cited_text": "Relevant passage"
                }]
            }]
        });
        let sources = extract_citations(&anthropic, "anthropic");
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].snippet.as_deref(), Some("Relevant passage"));
    }

    #[test]
    fn streams_capture_citation_deltas_and_gemini_chunks() {
        let event = json!({
            "type": "content_block_delta",
            "delta": {
                "type": "citations_delta",
                "citation": {
                    "type": "web_search_result_location",
                    "url": "https://example.com",
                    "title": "Example"
                }
            }
        });
        assert_eq!(extract_citations(&event, "anthropic").len(), 1);

        let start = json!({
            "type": "content_block_start",
            "content_block": {
                "type": "web_search_tool_result",
                "content": [{
                    "type": "web_search_result",
                    "url": "https://example.com/streamed",
                    "title": "Streamed result"
                }]
            }
        });
        let streamed = extract_citations(&start, "anthropic");
        assert_eq!(streamed.len(), 1);
        assert_eq!(streamed[0].url, "https://example.com/streamed");

        let gemini = json!({
            "candidates": [{
                "groundingMetadata": {
                    "groundingChunks": [{"web": {"uri": "https://example.com", "title": "Example"}}]
                }
            }]
        });
        assert_eq!(extract_citations(&gemini, "gemini").len(), 1);
    }

    #[test]
    fn malformed_citations_are_skipped_without_failing_valid_ones() {
        let value = json!({
            "annotations": [
                null,
                {"type": "url_citation", "url_citation": {"url": 42}},
                {"type": "url_citation", "url_citation": {"url": "javascript:alert(1)"}},
                {"type": "url_citation", "url_citation": {"url": "https://user:pass@example.com"}},
                {"type": "url_citation", "url_citation": {"url": "https://example.com/valid"}}
            ]
        });
        let sources = extract_citations(&value, "openai");
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].url, "https://example.com/valid");
    }

    #[test]
    fn openai_anchors_remap_canonical_urls_and_drop_invalid_final_offsets() {
        let value = json!({
            "choices": [{"message": {"annotations": [
                {"type": "url_citation", "url_citation": {
                    "url": "https://EXAMPLE.com:443/a/../doc#part",
                    "start_index": 2,
                    "end_index": 3
                }},
                {"type": "url_citation", "url_citation": {
                    "url": "https://example.com/doc#other",
                    "start_index": 0,
                    "end_index": 1
                }},
                {"type": "url_citation", "url_citation": {
                    "url": "https://example.com/doc",
                    "start_index": 1,
                    "end_index": 99
                }},
                {"type": "url_citation", "url_citation": {
                    "url": "https://example.com/doc",
                    "start_index": 3,
                    "end_index": 2
                }},
                {"type": "url_citation", "url_citation": {
                    "url": "https://example.com/doc",
                    "start_index": "bad",
                    "end_index": 1
                }},
                {"type": "url_citation", "url_citation": {
                    "url": "https://example.com/not-in-final-sources",
                    "start_index": 0,
                    "end_index": 1
                }}
            ]}}]
        });
        let sources =
            vec![Source::sanitized("https://example.com/doc#final", Some("Docs"), None).unwrap()];
        let candidates = extract_openai_citation_anchors(&value);
        assert_eq!(candidates.len(), 6);
        assert_eq!(
            normalize_openai_citation_anchors("Abcd", &sources, &candidates),
            vec![
                CitationAnchor {
                    source_index: 0,
                    start: 0,
                    end: 1,
                },
                CitationAnchor {
                    source_index: 0,
                    start: 2,
                    end: 3,
                },
            ]
        );
    }
}
