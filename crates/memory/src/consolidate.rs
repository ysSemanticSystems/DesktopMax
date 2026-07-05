use serde_json::json;
use uuid::Uuid;

use crate::store::MemoryStore;
use crate::types::{
    ConsolidationResult, MemoryFactRecord, MemorySettings, ResolutionOption, ResolutionQuestion,
};
use desktopmax_core::Result;

pub struct MemoryConsolidator;

impl MemoryConsolidator {
    /// Scan active facts for duplicates; auto-merge obvious ones, queue resolution questions for ambiguous conflicts.
    pub async fn consolidate(
        store: &MemoryStore,
        user_id: Uuid,
        settings: &MemorySettings,
    ) -> Result<ConsolidationResult> {
        let facts = store.list_all_active_facts(user_id).await?;
        let mut result = ConsolidationResult::default();
        let mut handled: std::collections::HashSet<Uuid> = std::collections::HashSet::new();

        for i in 0..facts.len() {
            if handled.contains(&facts[i].id) {
                continue;
            }
            for j in (i + 1)..facts.len() {
                if handled.contains(&facts[j].id) {
                    continue;
                }
                if facts[i].category != facts[j].category {
                    continue;
                }

                let sim = text_similarity(&facts[i].object_text, &facts[j].object_text);
                let same_subject = facts[i]
                    .subject
                    .as_deref()
                    .zip(facts[j].subject.as_deref())
                    .map(|(a, b)| normalize(a) == normalize(b))
                    .unwrap_or(false);

                if is_auto_merge(&facts[i], &facts[j], sim) {
                    let canonical = pick_canonical(&facts[i], &facts[j]);
                    let merged = if canonical == facts[i].id {
                        facts[j].id
                    } else {
                        facts[i].id
                    };
                    store
                        .merge_facts(
                            user_id,
                            canonical,
                            merged,
                            "auto: high-similarity duplicate",
                        )
                        .await?;
                    handled.insert(merged);
                    result.auto_merged += 1;
                    continue;
                }

                if should_ask_resolution(&facts[i], &facts[j], sim, same_subject, settings) {
                    if store
                        .has_pending_resolution_for_facts(&[facts[i].id, facts[j].id])
                        .await?
                    {
                        continue;
                    }
                    let question = build_resolution_question(&facts[i], &facts[j]);
                    store.create_resolution_question(user_id, &question).await?;
                    result.questions_created += 1;
                }
            }
        }

        Ok(result)
    }

    pub async fn list_pending_resolutions(
        store: &MemoryStore,
        user_id: Uuid,
    ) -> Result<Vec<ResolutionQuestion>> {
        store.list_pending_resolutions(user_id).await
    }

    pub async fn resolve_question(
        store: &MemoryStore,
        user_id: Uuid,
        question_id: Uuid,
        option_id: &str,
    ) -> Result<()> {
        let question = store
            .get_resolution_question(user_id, question_id)
            .await?
            .ok_or_else(|| {
                desktopmax_core::Error::Other(anyhow::anyhow!("resolution question not found"))
            })?;

        let option = question
            .options
            .iter()
            .find(|o| o.id == option_id)
            .ok_or_else(|| {
                desktopmax_core::Error::Other(anyhow::anyhow!("invalid resolution option"))
            })?;

        match option_id {
            "merge_newer" | "merge_older" | "merge_longer" => {
                if question.fact_ids.len() >= 2 {
                    let (a, b) = (question.fact_ids[0], question.fact_ids[1]);
                    let canonical = match option_id {
                        "merge_newer" => store.newer_fact_id(a, b).await?,
                        "merge_older" => store.older_fact_id(a, b).await?,
                        _ => store.longer_fact_id(a, b).await?,
                    };
                    let merged = if canonical == a { b } else { a };
                    store
                        .merge_facts(user_id, canonical, merged, "user resolution merge")
                        .await?;
                }
            }
            "keep_both" => {
                // Mark temporal overlap only — both stay active with clarified valid_from ordering
                store.dismiss_resolution(question_id, option_id).await?;
                return Ok(());
            }
            "supersede_old" => {
                if question.fact_ids.len() >= 2 {
                    let older = store.older_fact_id(question.fact_ids[0], question.fact_ids[1]).await?;
                    let newer = if older == question.fact_ids[0] {
                        question.fact_ids[1]
                    } else {
                        question.fact_ids[0]
                    };
                    store
                        .supersede_fact(user_id, older, newer, "user resolution supersede")
                        .await?;
                }
            }
            _ => {}
        }

        store
            .resolve_question(question_id, option_id, json!({ "option": option.label }))
            .await?;
        Ok(())
    }
}

fn normalize(s: &str) -> String {
    s.trim().to_lowercase()
}

fn text_similarity(a: &str, b: &str) -> f32 {
    let a = normalize(a);
    let b = normalize(b);
    if a == b {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a.contains(&b) || b.contains(&a) {
        return 0.92;
    }
    let a_tokens: std::collections::HashSet<_> = a.split_whitespace().collect();
    let b_tokens: std::collections::HashSet<_> = b.split_whitespace().collect();
    let inter = a_tokens.intersection(&b_tokens).count() as f32;
    let union = a_tokens.union(&b_tokens).count() as f32;
    if union == 0.0 {
        0.0
    } else {
        inter / union
    }
}

fn is_auto_merge(a: &MemoryFactRecord, b: &MemoryFactRecord, sim: f32) -> bool {
    sim >= 0.92
        || (sim >= 0.75
            && a.subject.as_deref() == b.subject.as_deref()
            && a.subject.is_some())
}

fn should_ask_resolution(
    a: &MemoryFactRecord,
    b: &MemoryFactRecord,
    sim: f32,
    same_subject: bool,
    settings: &MemorySettings,
) -> bool {
    let threshold = settings.duplicate_similarity_threshold;
    (sim >= threshold && sim < 0.92 && a.object_text != b.object_text)
        || (same_subject && a.object_text != b.object_text && sim >= 0.35)
}

fn pick_canonical(a: &MemoryFactRecord, b: &MemoryFactRecord) -> Uuid {
    if a.object_text.len() >= b.object_text.len() {
        a.id
    } else {
        b.id
    }
}

fn build_resolution_question(a: &MemoryFactRecord, b: &MemoryFactRecord) -> ResolutionQuestion {
    let subject = a
        .subject
        .as_deref()
        .or(b.subject.as_deref())
        .unwrap_or("this topic");

    ResolutionQuestion {
        id: Uuid::new_v4(),
        question_text: format!(
            "I have two related memories about \"{subject}\" that may conflict or duplicate. Which should I keep as canonical?\n\nA) {}\n(valid from {})\n\nB) {}\n(valid from {})",
            a.object_text,
            a.valid_from.format("%Y-%m-%d"),
            b.object_text,
            b.valid_from.format("%Y-%m-%d"),
        ),
        fact_ids: vec![a.id, b.id],
        options: vec![
            ResolutionOption {
                id: "merge_longer".into(),
                label: "Keep the more detailed version".into(),
                description: "Merge into the longer, more specific fact; retire the other.".into(),
            },
            ResolutionOption {
                id: "merge_newer".into(),
                label: "Keep the newer statement".into(),
                description: "Treat the more recent fact as current; retire the older.".into(),
            },
            ResolutionOption {
                id: "supersede_old".into(),
                label: "Temporal supersede (old → new)".into(),
                description: "Mark the older fact as valid_until now; keep both in history.".into(),
            },
            ResolutionOption {
                id: "keep_both".into(),
                label: "Keep both (distinct)".into(),
                description: "These are genuinely different; do not merge.".into(),
            },
        ],
    }
}

pub fn format_resolution_prompt(questions: &[ResolutionQuestion]) -> String {
    if questions.is_empty() {
        return String::new();
    }
    let mut out = String::from("<memory_resolution_needed>\n");
    out.push_str("The memory system found ambiguous duplicate facts. If natural in this turn, ask the user ONE clarifying question (not a list dump). Options:\n\n");
    for q in questions.iter().take(2) {
        out.push_str(&q.question_text);
        out.push_str("\n\nOptions:\n");
        for opt in &q.options {
            out.push_str(&format!("- {}: {}\n", opt.label, opt.description));
        }
        out.push('\n');
    }
    out.push_str("Resolve via: `desktopmax memory resolve <question-id> <option-id>`\n");
    out.push_str("</memory_resolution_needed>\n");
    out
}
