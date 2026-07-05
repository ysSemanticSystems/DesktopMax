use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use crate::store::MemoryStore;
use crate::types::{MemoryCategory, MemoryContext, MemorySettings};
use desktopmax_core::Result;

pub struct MemoryRetriever;

impl MemoryRetriever {
    pub async fn build_context(
        store: &MemoryStore,
        user_id: Uuid,
        query: &str,
        settings: &MemorySettings,
    ) -> Result<MemoryContext> {
        let mut seen_facts: HashSet<String> = HashSet::new();
        let mut facts_by_category: HashMap<MemoryCategory, Vec<String>> = HashMap::new();

        // Always include a slice of structured active facts per category
        for category in [
            MemoryCategory::Profile,
            MemoryCategory::Objective,
            MemoryCategory::Opinion,
            MemoryCategory::Temporal,
            MemoryCategory::Preference,
            MemoryCategory::Project,
            MemoryCategory::Constraint,
        ] {
            let facts = store
                .list_active_facts_by_category(user_id, category, 6)
                .await?;
            for fact in facts {
                if seen_facts.insert(fact.object_text.clone()) {
                    facts_by_category
                        .entry(category)
                        .or_default()
                        .push(fact.object_text);
                }
            }
        }

        // Query-relevant facts via FTS
        if !query.trim().is_empty() {
            let hits = store
                .search_facts_fts(user_id, query, settings.max_injected_facts as i64)
                .await?;
            for fact in hits {
                if seen_facts.insert(fact.object_text.clone()) {
                    facts_by_category
                        .entry(fact.category)
                        .or_default()
                        .push(fact.object_text);
                }
            }
        }

        let episodes = if query.trim().is_empty() {
            vec![]
        } else {
            store
                .search_episodes_fts(user_id, query, settings.max_injected_episodes as i64)
                .await?
        };

        let mut facts_by_category_vec: Vec<(MemoryCategory, Vec<String>)> = facts_by_category
            .into_iter()
            .map(|(cat, mut lines)| {
                lines.truncate(settings.max_injected_facts);
                (cat, lines)
            })
            .filter(|(_, lines)| !lines.is_empty())
            .collect();

        facts_by_category_vec.sort_by_key(|(cat, _)| category_order(*cat));

        let formatted = format_context(&facts_by_category_vec, &episodes);

        Ok(MemoryContext {
            facts_by_category: facts_by_category_vec,
            episodes,
            formatted,
        })
    }
}

fn category_order(cat: MemoryCategory) -> u8 {
    match cat {
        MemoryCategory::Profile => 0,
        MemoryCategory::Objective => 1,
        MemoryCategory::Temporal => 2,
        MemoryCategory::Project => 3,
        MemoryCategory::Opinion => 4,
        MemoryCategory::Preference => 5,
        MemoryCategory::Relationship => 6,
        MemoryCategory::Constraint => 7,
    }
}

fn format_context(facts: &[(MemoryCategory, Vec<String>)], episodes: &[String]) -> String {
    let mut out = String::from("<user_memory>\n");
    out.push_str("The following is distilled from prior conversations. Prefer it over assumptions, but verify if the user contradicts it.\n\n");

    for (category, lines) in facts {
        out.push_str(&format!("## {}\n", category.section_title()));
        for line in lines {
            out.push_str("- ");
            out.push_str(line);
            out.push('\n');
        }
        out.push('\n');
    }

    if !episodes.is_empty() {
        out.push_str("## Relevant past context\n");
        for ep in episodes {
            out.push_str("- ");
            out.push_str(ep);
            out.push('\n');
        }
        out.push('\n');
    }

    out.push_str("</user_memory>\n");
    out
}
