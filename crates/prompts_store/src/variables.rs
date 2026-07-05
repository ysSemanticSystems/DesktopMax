use std::collections::HashMap;

use regex::Regex;

use crate::error::{PromptsError, Result};
use crate::types::PromptVariable;

pub fn substitute(body: &str, values: &HashMap<String, String>) -> Result<String> {
    let re = Regex::new(r"\{\{([a-zA-Z_][a-zA-Z0-9_]*)\}\}").expect("valid regex");
    let mut missing = Vec::new();
    let result = re.replace_all(body, |caps: &regex::Captures| {
        let name = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        if name.is_empty() {
            return caps[0].to_string();
        }
        match values.get(name) {
            Some(v) => v.clone(),
            None => {
                missing.push(name.to_string());
                caps[0].to_string()
            }
        }
    });
    if !missing.is_empty() {
        missing.retain(|s| !s.is_empty());
        missing.sort();
        missing.dedup();
        return Err(PromptsError::Variable(format!(
            "missing values for: {}",
            missing.join(", ")
        )));
    }
    Ok(result.into_owned())
}

pub fn apply_variables(
    template: &str,
    variables: &[PromptVariable],
    values: &HashMap<String, String>,
) -> Result<String> {
    let mut merged = HashMap::new();
    for var in variables {
        match var {
            PromptVariable::Text { name, default } => {
                merged.insert(
                    name.clone(),
                    values.get(name).cloned().unwrap_or_else(|| default.clone()),
                );
            }
            PromptVariable::Enum {
                name,
                options,
                default,
            } => {
                let chosen = values.get(name).cloned().unwrap_or_else(|| default.clone());
                if !options.is_empty() && !options.contains(&chosen) {
                    return Err(PromptsError::Variable(format!(
                        "invalid value for {name}: {chosen}"
                    )));
                }
                merged.insert(name.clone(), chosen);
            }
        }
    }
    substitute(template, &merged)
}

pub fn extract_placeholders(body: &str) -> Vec<String> {
    let re = Regex::new(r"\{\{([a-zA-Z_][a-zA-Z0-9_]*)\}\}").expect("valid regex");
    let mut names: Vec<String> = re
        .captures_iter(body)
        .filter_map(|c| c.get(1).map(|m| m.as_str().to_string()))
        .collect();
    names.sort();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::PromptVariable;

    #[test]
    fn substitution_round_trip() {
        let body = "Hello {{name}}, tone={{tone}}.";
        let vars = vec![
            PromptVariable::Text {
                name: "name".into(),
                default: "world".into(),
            },
            PromptVariable::Enum {
                name: "tone".into(),
                options: vec!["formal".into(), "casual".into()],
                default: "casual".into(),
            },
        ];
        let mut values = HashMap::new();
        values.insert("name".into(), "Alice".into());
        values.insert("tone".into(), "formal".into());
        let out = apply_variables(body, &vars, &values).unwrap();
        assert_eq!(out, "Hello Alice, tone=formal.");
    }

    #[test]
    fn enum_rejects_invalid() {
        let vars = vec![PromptVariable::Enum {
            name: "tone".into(),
            options: vec!["formal".into()],
            default: "formal".into(),
        }];
        let mut values = HashMap::new();
        values.insert("tone".into(), "casual".into());
        assert!(apply_variables("{{tone}}", &vars, &values).is_err());
    }
}
