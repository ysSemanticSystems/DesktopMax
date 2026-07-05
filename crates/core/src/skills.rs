use regex::Regex;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub slash_command: Option<String>,
    pub user_invocable: bool,
    pub content: String,
    pub path: PathBuf,
}

#[derive(Debug, Deserialize)]
struct SkillsManifest {
    skills: Vec<SkillEntry>,
}

#[derive(Debug, Deserialize)]
struct SkillEntry {
    id: String,
    name: String,
    description: String,
    path: String,
    user_invocable: Option<bool>,
    slash_command: Option<String>,
}

#[derive(Clone)]
pub struct SkillRegistry {
    #[allow(dead_code)]
    root: PathBuf,
    skills: HashMap<String, Skill>,
    slash_map: HashMap<String, String>,
}

impl SkillRegistry {
    pub fn discover() -> crate::Result<Self> {
        let root = discover_skills_root()?;
        Self::with_root(root)
    }

    pub fn with_root(root: PathBuf) -> crate::Result<Self> {
        let manifest_path = root.join("manifest.toml");
        let mut registry = Self {
            root: root.clone(),
            skills: HashMap::new(),
            slash_map: HashMap::new(),
        };

        if manifest_path.exists() {
            let raw = std::fs::read_to_string(&manifest_path)?;
            let manifest: SkillsManifest = toml::from_str(&raw)?;
            for entry in manifest.skills {
                let path = root.join(&entry.path);
                if path.exists() {
                    registry.load_skill_file(
                        &entry.id,
                        &entry.name,
                        &entry.description,
                        entry.user_invocable.unwrap_or(false),
                        entry.slash_command.clone(),
                        &path,
                    )?;
                }
            }
        }

        registry.discover_project_skills()?;
        Ok(registry)
    }

    fn discover_project_skills(&mut self) -> crate::Result<()> {
        let project_skills = PathBuf::from(".cursor/skills");
        if !project_skills.exists() {
            return Ok(());
        }

        for entry in WalkDir::new(&project_skills)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name() == "SKILL.md")
        {
            let path = entry.path().to_path_buf();
            let parent = path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("project-skill")
                .to_string();
            let id = parent.replace(' ', "-").to_lowercase();
            if !self.skills.contains_key(&id) {
                self.load_skill_file(&id, &parent, "Project skill", true, None, &path)?;
            }
        }

        Ok(())
    }

    fn load_skill_file(
        &mut self,
        id: &str,
        name: &str,
        description: &str,
        user_invocable: bool,
        slash_command: Option<String>,
        path: &Path,
    ) -> crate::Result<()> {
        let raw = std::fs::read_to_string(path)?;
        let (meta_name, meta_desc) = parse_frontmatter(&raw);
        let skill = Skill {
            id: id.to_string(),
            name: meta_name.unwrap_or_else(|| name.to_string()),
            description: meta_desc.unwrap_or_else(|| description.to_string()),
            slash_command: slash_command.clone(),
            user_invocable,
            content: raw,
            path: path.to_path_buf(),
        };

        if let Some(cmd) = slash_command {
            self.slash_map
                .insert(cmd.trim_start_matches('/').into(), id.to_string());
        }

        self.skills.insert(id.to_string(), skill);
        Ok(())
    }

    pub fn list(&self) -> Vec<&Skill> {
        let mut skills: Vec<_> = self.skills.values().collect();
        skills.sort_by(|a, b| a.name.cmp(&b.name));
        skills
    }

    pub fn get(&self, id: &str) -> Option<&Skill> {
        self.skills.get(id)
    }

    pub fn resolve_slash(&self, input: &str) -> Option<&Skill> {
        let trimmed = input.trim();
        if let Some(cmd) = trimmed.strip_prefix('/') {
            let id = self.slash_map.get(cmd)?;
            return self.skills.get(id);
        }
        None
    }

    pub fn summary_for_prompt(&self) -> String {
        self.list()
            .iter()
            .filter(|s| s.user_invocable)
            .map(|s| {
                let cmd = s
                    .slash_command
                    .clone()
                    .unwrap_or_else(|| format!("/{}", s.id));
                format!("- {cmd}: {} — {}", s.name, s.description)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// One-line slash command list for compact/local prompts.
    pub fn summary_compact_for_prompt(&self) -> String {
        self.list()
            .iter()
            .filter(|s| s.user_invocable)
            .take(12)
            .map(|s| {
                s.slash_command
                    .clone()
                    .unwrap_or_else(|| format!("/{}", s.id))
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn expand_skill_prompt(&self, skill_id: &str, user_request: &str) -> crate::Result<String> {
        let skill = self
            .skills
            .get(skill_id)
            .ok_or_else(|| crate::Error::Skill(format!("skill not found: {skill_id}")))?;

        Ok(format!(
            "Follow this skill exactly:\n\n{}\n\n---\n\nUser request: {}",
            skill.content, user_request
        ))
    }

    pub fn clone_registry(&self) -> Self {
        self.clone()
    }
}

fn discover_skills_root() -> crate::Result<PathBuf> {
    if let Some(root) = crate::paths::skills_root() {
        return Ok(root);
    }
    PathBuf::from("skills")
        .canonicalize()
        .map_err(|_| crate::Error::Skill("could not find skills/manifest.toml".into()))
}

fn parse_frontmatter(content: &str) -> (Option<String>, Option<String>) {
    if !content.starts_with("---") {
        return (None, None);
    }
    let Some(end) = content[3..].find("---") else {
        return (None, None);
    };
    let frontmatter = &content[3..3 + end];
    let name_re = Regex::new(r"(?m)^name:\s*(.+)$").ok();
    let desc_re = Regex::new(r"(?m)^description:\s*(.+)$").ok();
    let name = name_re
        .and_then(|re| re.captures(frontmatter))
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().trim_matches('"').to_string());
    let description = desc_re
        .and_then(|re| re.captures(frontmatter))
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().trim_matches('"').to_string());
    (name, description)
}
