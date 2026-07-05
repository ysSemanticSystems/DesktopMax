use crate::types::{Citation, CitationLink, KnowledgeChunk};
use crate::yrt::YrtSearchResult;

const INSTRUCTION: &str = "Answer using the external knowledge below when relevant. Cite sources by title and kind (transcription, wiki, etc.). Say clearly when the provided evidence is insufficient.";

pub fn map_yrt_results(
    source_id: &str,
    results: &[YrtSearchResult],
) -> (Vec<KnowledgeChunk>, Vec<Citation>) {
    let mut chunks = Vec::with_capacity(results.len());
    let mut citations = Vec::with_capacity(results.len());

    for result in results {
        let chunk = &result.chunk;
        let excerpt = truncate_excerpt(&chunk.content, 280);
        let links = citation_links(&chunk.source_kind, &chunk.metadata);

        chunks.push(KnowledgeChunk {
            id: chunk.id.clone(),
            title: chunk.title.clone(),
            content: chunk.content.clone(),
            source_kind: chunk.source_kind.clone(),
            score: result.score,
            metadata: chunk.metadata.clone(),
        });

        citations.push(Citation {
            source_id: source_id.to_string(),
            title: chunk.title.clone(),
            source_kind: chunk.source_kind.clone(),
            excerpt,
            score: result.score,
            links,
        });
    }

    (chunks, citations)
}

fn citation_links(source_kind: &str, metadata: &serde_json::Value) -> Vec<CitationLink> {
    let mut links = Vec::new();
    if let Some(video_id) = metadata.get("video_id").and_then(|v| v.as_str()) {
        let start_secs = metadata
            .get("start_ms")
            .or_else(|| metadata.get("start_seconds"))
            .and_then(|v| v.as_u64().or_else(|| v.as_i64().map(|n| n as u64)))
            .map(|ms| {
                if metadata.get("start_ms").is_some() {
                    ms / 1000
                } else {
                    ms
                }
            })
            .unwrap_or(0);
        let url = if start_secs > 0 {
            format!("https://youtube.com/watch?v={video_id}&t={start_secs}")
        } else {
            format!("https://youtube.com/watch?v={video_id}")
        };
        links.push(CitationLink {
            label: "Watch on YouTube".into(),
            url: Some(url),
        });
    }
    if source_kind == "wiki" {
        if let Some(path) = metadata.get("path").and_then(|v| v.as_str()) {
            let mut label = path.to_string();
            if let Some(patch) = metadata.get("patch").and_then(|v| v.as_str()) {
                label = format!("{path} ({patch})");
            }
            links.push(CitationLink { label, url: None });
        }
    }
    if let Some(project) = metadata.get("project_name").and_then(|v| v.as_str()) {
        links.push(CitationLink {
            label: format!("Project: {project}"),
            url: None,
        });
    }
    links
}

pub fn build_prompt_block(
    source_id: &str,
    source_name: &str,
    scope_id: &str,
    scope_name: Option<&str>,
    chunks: &[KnowledgeChunk],
) -> String {
    if chunks.is_empty() {
        return String::new();
    }

    let scope_attr = scope_name
        .map(|n| format!(" project=\"{n}\" project_id=\"{scope_id}\""))
        .unwrap_or_else(|| format!(" project_id=\"{scope_id}\""));

    let mut block = format!(
        "<external_knowledge source=\"{source_id}\" source_name=\"{source_name}\"{scope_attr}>\n\
         <instructions>{INSTRUCTION}</instructions>\n"
    );

    for (i, chunk) in chunks.iter().enumerate() {
        block.push_str(&format!(
            "<chunk index=\"{}\" kind=\"{}\" title=\"{}\" score=\"{:.2}\">\n{}\n</chunk>\n",
            i + 1,
            escape_attr(&chunk.source_kind),
            escape_attr(&chunk.title),
            chunk.score,
            chunk.content.trim()
        ));
    }

    block.push_str("</external_knowledge>");
    block
}

pub fn format_for_injection(
    responses: &[crate::types::RetrieveResponse],
    max_chars: usize,
) -> String {
    let mut combined = String::new();
    for response in responses {
        if response.prompt_block.is_empty() {
            continue;
        }
        if !combined.is_empty() {
            combined.push_str("\n\n");
        }
        combined.push_str(&response.prompt_block);
        if combined.chars().count() > max_chars {
            combined = truncate_to_chars(&combined, max_chars);
            combined.push_str("\n<!-- truncated to max_total_prompt_chars -->");
            break;
        }
    }
    combined
}

pub fn truncate_to_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    format!(
        "{}…",
        s.chars().take(max.saturating_sub(1)).collect::<String>()
    )
}

fn truncate_excerpt(s: &str, max: usize) -> String {
    truncate_to_chars(s.trim(), max)
}

fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yrt::YrtSearchResult;

    #[test]
    fn maps_fixture_to_citations() {
        let raw = include_str!("../tests/fixtures/yrt_search_response.json");
        let results: Vec<YrtSearchResult> = serde_json::from_str(raw).unwrap();
        let (chunks, citations) = map_yrt_results("youtube-recordings", &results);
        assert_eq!(chunks.len(), 2);
        assert_eq!(citations[0].source_kind, "transcription");
        assert!(citations[0].links.iter().any(|l| l
            .url
            .as_deref()
            .unwrap_or("")
            .contains("youtube.com")));
    }

    #[test]
    fn prompt_block_contains_xml_wrapper() {
        let raw = include_str!("../tests/fixtures/yrt_search_response.json");
        let results: Vec<YrtSearchResult> = serde_json::from_str(raw).unwrap();
        let (chunks, _) = map_yrt_results("youtube-recordings", &results);
        let block = build_prompt_block(
            "youtube-recordings",
            "YouTube Recordings",
            "proj-uuid",
            Some("Hearthstone Battlegrounds"),
            &chunks,
        );
        assert!(block.contains("<external_knowledge"));
        assert!(block.contains("Hearthstone Battlegrounds"));
        assert!(block.contains("<instructions>"));
    }

    #[test]
    fn truncates_long_prompt() {
        let block = "x".repeat(20_000);
        let out = truncate_to_chars(&block, 100);
        assert!(out.chars().count() <= 100);
    }
}
