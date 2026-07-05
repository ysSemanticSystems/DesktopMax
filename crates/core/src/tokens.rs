/// Heuristic token estimate (chars / 4) — no tiktoken dependency.
pub fn estimate_tokens(text: &str) -> u32 {
    let chars = text.chars().count() as u32;
    (chars / 4).max(if text.is_empty() { 0 } else { 1 })
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ContextBudgetSegment {
    pub label: String,
    pub tokens: u32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ContextBudget {
    pub segments: Vec<ContextBudgetSegment>,
    pub total_tokens: u32,
    pub model_context_limit: u32,
    pub percent_used: f32,
}

impl ContextBudget {
    pub fn from_segments(segments: Vec<ContextBudgetSegment>, model_context_limit: u32) -> Self {
        let total_tokens: u32 = segments.iter().map(|s| s.tokens).sum();
        let percent_used = if model_context_limit > 0 {
            (total_tokens as f32 / model_context_limit as f32) * 100.0
        } else {
            0.0
        };
        Self {
            segments,
            total_tokens,
            model_context_limit,
            percent_used,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_budget_fixture_sums() {
        use super::{ContextBudget, ContextBudgetSegment, estimate_tokens};

        let system = "You are a helpful assistant.".repeat(20);
        let history = "User: hello\nAssistant: hi there".repeat(50);
        let segments = vec![
            ContextBudgetSegment {
                label: "System prompt".into(),
                tokens: estimate_tokens(&system),
            },
            ContextBudgetSegment {
                label: "History".into(),
                tokens: estimate_tokens(&history),
            },
        ];
        let budget = ContextBudget::from_segments(segments, 200_000);
        assert!(budget.total_tokens > 0);
        assert!(budget.percent_used > 0.0);
        assert!(budget.percent_used < 100.0);
    }
}
