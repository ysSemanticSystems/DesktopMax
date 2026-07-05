use std::sync::Arc;

use desktopmax_core::messages::Message;
use desktopmax_core::provider::{CompletionRequest, LlmProvider};
use desktopmax_core::Result;
use tracing::warn;

use crate::store::MemoryStore;
use crate::types::ExtractionResult;

const EXTRACTION_PROMPT: &str = r#"You are DesktopMax Memory Extractor. Analyze the conversation turn and extract durable memories.

Return ONLY valid JSON (no markdown fences) with this shape:
{
  "facts": [
    {
      "category": "profile|objective|opinion|temporal|preference|relationship|project|constraint",
      "object_text": "concise natural language fact",
      "subject": "optional entity",
      "predicate": "optional relation",
      "confidence": 0.0-1.0,
      "valid_from": "ISO8601 or null",
      "valid_until": "ISO8601 or null",
      "supersedes_text": "substring of an outdated fact to retire, or null",
      "entities": ["Proper Nouns", "Projects"]
    }
  ],
  "episode_summary": "one sentence summary of what happened this turn",
  "episode_content": "2-4 sentence episodic note for future retrieval"
}

Rules:
- Extract ONLY information stated or clearly implied by the user (not assistant guesses).
- Prefer atomic facts over long paragraphs.
- Use category "objective" for goals/tasks; "opinion" for beliefs/preferences; "temporal" for dates/deadlines/schedules.
- If the user corrects earlier information, set supersedes_text to the old fact phrasing.
- If nothing worth remembering, return {"facts":[],"episode_summary":null,"episode_content":null}.
"#;

pub struct MemoryExtractor;

impl MemoryExtractor {
    pub async fn extract_turn(
        provider: Arc<dyn LlmProvider>,
        turn_text: &str,
    ) -> Result<ExtractionResult> {
        if turn_text.trim().is_empty() {
            return Ok(ExtractionResult {
                facts: vec![],
                episode_summary: None,
                episode_content: None,
            });
        }

        let request = CompletionRequest {
            system: EXTRACTION_PROMPT.into(),
            messages: vec![Message::user(format!(
                "Extract memories from this conversation turn:\n\n{turn_text}"
            ))],
            tools: vec![],
            max_tokens: 2048,
            model: String::new(),
            stream: false,
        };

        let response = match provider.complete(request).await {
            Ok(r) => r,
            Err(e) => {
                warn!("memory extraction LLM failed: {e}");
                return Ok(ExtractionResult {
                    facts: vec![],
                    episode_summary: None,
                    episode_content: None,
                });
            }
        };

        let raw = response.message.text();
        parse_extraction_json(&raw)
    }
}

fn parse_extraction_json(raw: &str) -> Result<ExtractionResult> {
    let trimmed = raw.trim();
    if let Ok(parsed) = serde_json::from_str::<ExtractionResult>(trimmed) {
        return Ok(parsed);
    }

    // Tolerate model wrapping JSON in prose
    if let Some(start) = trimmed.find('{') {
        if let Some(end) = trimmed.rfind('}') {
            let slice = &trimmed[start..=end];
            if let Ok(parsed) = serde_json::from_str::<ExtractionResult>(slice) {
                return Ok(parsed);
            }
        }
    }

    warn!("failed to parse extraction JSON: {raw}");
    Ok(ExtractionResult {
        facts: vec![],
        episode_summary: None,
        episode_content: None,
    })
}

pub async fn run_extraction(
    store: &MemoryStore,
    provider: Arc<dyn LlmProvider>,
    user_id: uuid::Uuid,
    conversation_id: uuid::Uuid,
    source_message_id: Option<uuid::Uuid>,
    require_approval: bool,
) -> Result<usize> {
    let turn = store.recent_turn_text(conversation_id, 4).await?;
    let extracted = MemoryExtractor::extract_turn(provider, &turn).await?;
    if require_approval {
        store
            .queue_extracted_facts(
                user_id,
                conversation_id,
                source_message_id,
                &extracted.facts,
            )
            .await
    } else {
        let (facts, _) = store
            .apply_extraction(
                user_id,
                conversation_id,
                source_message_id,
                &extracted.facts,
                extracted.episode_summary.as_deref(),
                extracted.episode_content.as_deref(),
            )
            .await?;
        Ok(facts)
    }
}
