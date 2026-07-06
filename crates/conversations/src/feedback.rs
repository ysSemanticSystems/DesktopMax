//! Phase 3 feedback dataset exporters (KTO, DPO, SFT) and analytics helpers.

use serde_json::json;

use desktopmax_core::messages::Role;

use crate::error::{ConversationsError, Result};
use crate::types::{FeedbackExportFormat, FeedbackLabelCounts, FeedbackLabels, FeedbackRecord};

/// One KTO training row: `{prompt, completion, label}`.
pub fn kto_line(prompt: &str, completion: &str, label: bool) -> Result<String> {
    serde_json::to_string(&json!({
        "prompt": prompt,
        "completion": completion,
        "label": label,
    }))
    .map_err(|e| ConversationsError::Other(e.into()))
}

/// One DPO training row: `{prompt, chosen, rejected}`.
pub fn dpo_line(prompt: &str, chosen: &str, rejected: &str) -> Result<String> {
    serde_json::to_string(&json!({
        "prompt": prompt,
        "chosen": chosen,
        "rejected": rejected,
    }))
    .map_err(|e| ConversationsError::Other(e.into()))
}

/// One SFT row: `{messages: [{role, content}, ...]}`.
pub fn sft_line(messages: &[(Role, String)]) -> Result<String> {
    let arr: Vec<_> = messages
        .iter()
        .map(|(role, content)| {
            json!({
                "role": match role {
                    Role::User => "user",
                    Role::Assistant => "assistant",
                    Role::System => "system",
                },
                "content": content,
            })
        })
        .collect();
    serde_json::to_string(&json!({ "messages": arr }))
        .map_err(|e| ConversationsError::Other(e.into()))
}

pub fn format_message_chain_prompt(messages: &[(Role, String)]) -> String {
    messages
        .iter()
        .map(|(role, text)| {
            let label = match role {
                Role::User => "User",
                Role::Assistant => "Assistant",
                Role::System => "System",
            };
            format!("{label}: {text}")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Map stored rating to KTO boolean label. Thumbs: 5=up, 1=down. Stars: >=4 positive, <=2 negative.
pub fn rating_to_kto_label(rating: i32) -> Option<bool> {
    if rating >= 4 {
        Some(true)
    } else if rating <= 2 {
        Some(false)
    } else {
        None
    }
}

pub fn is_positive_feedback(record: &FeedbackRecord) -> bool {
    record.rating.is_some_and(|r| r >= 4)
}

pub fn is_negative_feedback(record: &FeedbackRecord) -> bool {
    record.rating.is_some_and(|r| r <= 2)
}

pub fn merge_label_counts(acc: &mut FeedbackLabelCounts, labels: &FeedbackLabels) {
    if labels.accuracy {
        acc.accuracy += 1;
    }
    if labels.helpfulness {
        acc.helpfulness += 1;
    }
    if labels.tone {
        acc.tone += 1;
    }
    if labels.formatting {
        acc.formatting += 1;
    }
    if labels.safety {
        acc.safety += 1;
    }
    if labels.hallucination {
        acc.hallucination += 1;
    }
}

pub fn validate_kto_line(line: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
        return false;
    };
    v.get("prompt").and_then(|p| p.as_str()).is_some()
        && v.get("completion").and_then(|c| c.as_str()).is_some()
        && v.get("label").and_then(|l| l.as_bool()).is_some()
}

pub fn validate_dpo_line(line: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
        return false;
    };
    v.get("prompt").and_then(|p| p.as_str()).is_some()
        && v.get("chosen").and_then(|c| c.as_str()).is_some()
        && v.get("rejected").and_then(|r| r.as_str()).is_some()
}

pub fn validate_sft_line(line: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
        return false;
    };
    v.get("messages")
        .and_then(|m| m.as_array())
        .map(|arr| {
            !arr.is_empty()
                && arr.iter().all(|entry| {
                    entry.get("role").and_then(|r| r.as_str()).is_some()
                        && entry.get("content").and_then(|c| c.as_str()).is_some()
                })
        })
        .unwrap_or(false)
}

pub fn export_format_name(format: FeedbackExportFormat) -> &'static str {
    match format {
        FeedbackExportFormat::Kto => "kto",
        FeedbackExportFormat::Dpo => "dpo",
        FeedbackExportFormat::Sft => "sft",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use uuid::Uuid;

    use crate::types::FeedbackTargetKind;

    #[test]
    fn kto_line_validates() {
        let line = kto_line("prompt text", "completion", true).unwrap();
        assert!(validate_kto_line(&line));
    }

    #[test]
    fn dpo_line_validates() {
        let line = dpo_line("ctx", "good", "bad").unwrap();
        assert!(validate_dpo_line(&line));
    }

    #[test]
    fn sft_line_validates() {
        let line =
            sft_line(&[(Role::User, "hi".into()), (Role::Assistant, "hello".into())]).unwrap();
        assert!(validate_sft_line(&line));
    }

    #[test]
    fn rating_to_kto_label_mapping() {
        assert_eq!(rating_to_kto_label(5), Some(true));
        assert_eq!(rating_to_kto_label(1), Some(false));
        assert_eq!(rating_to_kto_label(3), None);
    }

    #[test]
    fn feedback_polarity() {
        let positive = FeedbackRecord {
            id: Uuid::new_v4(),
            target_kind: FeedbackTargetKind::Message,
            message_id: None,
            conversation_id: Uuid::new_v4(),
            rating: Some(5),
            labels: FeedbackLabels::default(),
            comment: None,
            model: None,
            provider: None,
            prompt_version_id: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        assert!(is_positive_feedback(&positive));
        assert!(!is_negative_feedback(&positive));
    }
}
