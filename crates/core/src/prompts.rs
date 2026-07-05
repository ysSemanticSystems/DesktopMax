use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModeId {
    Chat,
    Code,
    Cowork,
}

impl ModeId {
    pub fn from_str_id(s: &str) -> Option<Self> {
        match s {
            "chat" => Some(Self::Chat),
            "code" => Some(Self::Code),
            "cowork" => Some(Self::Cowork),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Code => "code",
            Self::Cowork => "cowork",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PromptBundle {
    pub mode: ModeId,
    pub name: String,
    pub description: String,
    pub system_prompt: String,
}

#[derive(Debug, Deserialize)]
struct PromptManifest {
    modes: Vec<ModeEntry>,
    tool_supplements: Option<ToolSupplements>,
}

#[derive(Debug, Deserialize)]
struct ModeEntry {
    id: String,
    name: String,
    description: String,
    system_prompt: String,
    desktop_variant: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ToolSupplements {
    glob: Option<String>,
    grep: Option<String>,
    deferred: Option<String>,
}

pub struct PromptRegistry {
    root: PathBuf,
    manifest: PromptManifest,
}

impl PromptRegistry {
    pub fn discover() -> crate::Result<Self> {
        let root = discover_prompts_root()?;
        let manifest_path = root.join("manifest.toml");
        let raw = std::fs::read_to_string(&manifest_path).map_err(|e| {
            crate::Error::Prompt(format!("failed to read {}: {e}", manifest_path.display()))
        })?;
        let manifest: PromptManifest = toml::from_str(&raw)?;
        Ok(Self { root, manifest })
    }

    pub fn with_root(root: PathBuf) -> crate::Result<Self> {
        let manifest_path = root.join("manifest.toml");
        let raw = std::fs::read_to_string(&manifest_path)?;
        let manifest: PromptManifest = toml::from_str(&raw)?;
        Ok(Self { root, manifest })
    }

    pub fn modes(&self) -> Vec<(ModeId, &str, &str)> {
        self.manifest
            .modes
            .iter()
            .filter_map(|m| {
                ModeId::from_str_id(&m.id).map(|id| (id, m.name.as_str(), m.description.as_str()))
            })
            .collect()
    }

    pub fn build(&self, mode: ModeId, ctx: &PromptContext) -> crate::Result<PromptBundle> {
        let entry = self
            .manifest
            .modes
            .iter()
            .find(|m| ModeId::from_str_id(&m.id) == Some(mode))
            .ok_or_else(|| crate::Error::Prompt(format!("unknown mode: {}", mode.as_str())))?;

        let prompt_path = if mode == ModeId::Code {
            entry
                .desktop_variant
                .as_ref()
                .unwrap_or(&entry.system_prompt)
        } else {
            &entry.system_prompt
        };

        let mut system_prompt = self.read_prompt_file(prompt_path)?;
        system_prompt = inject_context(&system_prompt, ctx);

        if mode == ModeId::Code {
            if let Some(supplements) = &self.manifest.tool_supplements {
                for supplement in [&supplements.glob, &supplements.grep, &supplements.deferred] {
                    if let Some(path) = supplement {
                        if let Ok(content) = self.read_prompt_file(path) {
                            system_prompt.push_str("\n\n");
                            system_prompt.push_str(&content);
                        }
                    }
                }
            }
        }

        Ok(PromptBundle {
            mode,
            name: entry.name.clone(),
            description: entry.description.clone(),
            system_prompt,
        })
    }

    fn read_prompt_file(&self, relative: &str) -> crate::Result<String> {
        let path = self.root.join(relative);
        std::fs::read_to_string(&path).map_err(|e| {
            crate::Error::Prompt(format!("failed to read prompt {}: {e}", path.display()))
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct PromptContext {
    pub working_directory: String,
    pub is_git_repo: bool,
    pub platform: String,
    pub shell: String,
    pub os_version: String,
    pub model_name: String,
    pub model_id: String,
    pub current_date: String,
    pub user_email: Option<String>,
    pub skills_summary: Option<String>,
    pub memory_summary: Option<String>,
    pub knowledge_summary: Option<String>,
}

impl PromptContext {
    pub fn from_env(model_name: &str, model_id: &str, working_dir: &Path) -> Self {
        let is_git_repo = working_dir.join(".git").exists();
        Self {
            working_directory: working_dir.display().to_string(),
            is_git_repo,
            platform: std::env::consts::OS.into(),
            shell: std::env::var("SHELL").unwrap_or_else(|_| "unknown".into()),
            os_version: sys_os_version(),
            model_name: model_name.into(),
            model_id: model_id.into(),
            current_date: chrono::Local::now().format("%Y-%m-%d").to_string(),
            user_email: None,
            skills_summary: None,
            memory_summary: None,
            knowledge_summary: None,
        }
    }
}

fn discover_prompts_root() -> crate::Result<PathBuf> {
    let candidates = [
        PathBuf::from("prompts"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../prompts"),
    ];
    candidates
        .into_iter()
        .find(|p| p.join("manifest.toml").exists())
        .ok_or_else(|| crate::Error::Prompt("could not find prompts/manifest.toml".into()))
}

fn inject_context(template: &str, ctx: &PromptContext) -> String {
    let mut result = template.to_string();

    let git_repo = if ctx.is_git_repo { "yes" } else { "no" };
    let email = ctx.user_email.as_deref().unwrap_or("");

    for (needle, value) in [
        ("[user's working directory]", ctx.working_directory.as_str()),
        ("<project-dir>", ctx.working_directory.as_str()),
        ("[platform]", ctx.platform.as_str()),
        ("[shell]", ctx.shell.as_str()),
        ("[os version]", ctx.os_version.as_str()),
        ("[yes/no]", git_repo),
        ("[email redacted]", email),
    ] {
        result = result.replace(needle, value);
    }

    if let Some(skills) = &ctx.skills_summary {
        result.push_str("\n\n<available_skills>\n");
        result.push_str(skills);
        result.push_str("\n</available_skills>");
    }

    if let Some(memory) = &ctx.memory_summary {
        result.push_str("\n\n");
        result.push_str(memory);
    }

    if let Some(knowledge) = &ctx.knowledge_summary {
        result.push_str("\n\n");
        result.push_str(knowledge);
    }

    result.push_str("\n\n<env>\n");
    result.push_str(&format!("Working directory: {}\n", ctx.working_directory));
    result.push_str(&format!(
        "Is directory a git repo: {}\n",
        if ctx.is_git_repo { "yes" } else { "no" }
    ));
    result.push_str(&format!("Platform: {}\n", ctx.platform));
    result.push_str(&format!("Shell: {}\n", ctx.shell));
    result.push_str(&format!("OS Version: {}\n", ctx.os_version));
    result.push_str(&format!("Model: {} ({})\n", ctx.model_name, ctx.model_id));
    result.push_str(&format!("Today's date: {}\n", ctx.current_date));
    result.push_str("</env>\n");

    result
}

fn sys_os_version() -> String {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| format!("Darwin {}", s.trim()))
            .unwrap_or_else(|| "Darwin".into())
    }
    #[cfg(not(target_os = "macos"))]
    {
        format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
    }
}
