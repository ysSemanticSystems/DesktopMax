/// Rough token estimate for pre-send budgeting only (`chars / 4`).
///
/// Known biases: undercounts code (symbols/punctuation), CJK (often ~1–2 chars per token),
/// and any non-Latin scripts; overcounts may occur for whitespace-heavy prose. Prefer
/// provider-reported `usage` for persisted `token_in` / `token_out` when available.
pub fn estimate_tokens(text: &str) -> u32 {
    let chars = text.chars().count() as u32;
    (chars / 4).max(if text.is_empty() { 0 } else { 1 })
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ContextBudgetSegment {
    pub label: String,
    pub tokens: u32,
    /// `true` when `tokens` comes from `estimate_tokens` rather than provider usage.
    #[serde(default = "default_is_estimate")]
    pub is_estimate: bool,
}

fn default_is_estimate() -> bool {
    true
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
    #[test]
    fn context_budget_fixture_sums() {
        use super::{estimate_tokens, ContextBudget, ContextBudgetSegment};

        let system = "You are a helpful assistant.".repeat(20);
        let history = "User: hello\nAssistant: hi there".repeat(50);
        let segments = vec![
            ContextBudgetSegment {
                label: "System prompt".into(),
                tokens: estimate_tokens(&system),
                is_estimate: true,
            },
            ContextBudgetSegment {
                label: "History".into(),
                tokens: estimate_tokens(&history),
                is_estimate: true,
            },
        ];
        let budget = ContextBudget::from_segments(segments, 200_000);
        assert!(budget.total_tokens > 0);
        assert!(budget.percent_used > 0.0);
        assert!(budget.percent_used < 100.0);
    }
}
