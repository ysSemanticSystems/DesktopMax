use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use desktopmax_core::provider::factory;
use desktopmax_core::{
    Agent, AgentEvent, AppConfig, ModeId, PromptRegistry, ProviderKind, Session, SkillRegistry,
};
use desktopmax_knowledge::{CommandOutcome, KnowledgeRuntime};
use desktopmax_memory::{
    health_check as memory_health, settings_from_config, MemoryConsolidator, MemoryRuntime,
};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "desktopmax",
    about = "DesktopMax — Claude Desktop, rebuilt in Rust"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Provider: anthropic or lmstudio
    #[arg(long, env = "DESKTOPMAX_PROVIDER")]
    provider: Option<String>,

    /// Mode: chat, code, or cowork
    #[arg(short, long, default_value = "chat")]
    mode: ModeArg,

    /// Working directory
    #[arg(short, long, default_value = ".")]
    workdir: PathBuf,
}

#[derive(Subcommand)]
enum Commands {
    /// Interactive chat session
    Chat {
        #[arg(short, long)]
        message: Option<String>,
    },
    /// Check provider connectivity
    Doctor,
    /// List available modes and skills
    Info,
    /// Initialize config directory
    Init,
    /// Memory database commands
    Memory {
        #[command(subcommand)]
        command: MemoryCommands,
    },
    /// External knowledge source commands
    Knowledge {
        #[command(subcommand)]
        command: KnowledgeCommands,
    },
    /// Export training datasets
    Export {
        #[command(subcommand)]
        command: ExportCommands,
    },
}

#[derive(Subcommand)]
enum ExportCommands {
    /// Export feedback datasets (KTO, DPO, SFT JSONL)
    Feedback {
        /// Format: kto, dpo, or sft
        #[arg(long)]
        format: String,
        #[arg(short, long)]
        output: PathBuf,
    },
}

#[derive(Subcommand)]
enum MemoryCommands {
    /// Start Docker memory stack (runs scripts/setup-memory.sh)
    Init,
    /// Check memory database connectivity
    Status,
    /// List active distilled facts
    Facts {
        #[arg(short, long, default_value = "20")]
        limit: i64,
    },
    /// Merge duplicate facts (auto-merge + queue ambiguous ones)
    Consolidate,
    /// List pending memory resolution questions
    Resolutions,
    /// Resolve a memory question: resolve <question-id> <option-id>
    Resolve {
        question_id: String,
        option_id: String,
    },
}

#[derive(Subcommand)]
enum KnowledgeCommands {
    /// Check configured knowledge sources
    Status,
    /// List scopes (projects) for a source
    Scopes {
        #[arg(long, default_value = "youtube-recordings")]
        source: String,
    },
}

#[derive(Clone, ValueEnum)]
enum ModeArg {
    Chat,
    Code,
    Cowork,
}

impl From<ModeArg> for ModeId {
    fn from(value: ModeArg) -> Self {
        match value {
            ModeArg::Chat => ModeId::Chat,
            ModeArg::Code => ModeId::Code,
            ModeArg::Cowork => ModeId::Cowork,
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .init();

    let cli = Cli::parse();
    let mut config = AppConfig::load()?;

    if let Some(provider) = &cli.provider {
        config.provider.kind = match provider.to_lowercase().as_str() {
            "lmstudio" | "local" => ProviderKind::Lmstudio,
            _ => ProviderKind::Anthropic,
        };
    }

    match cli.command {
        Some(Commands::Doctor) => {
            let status = factory::health_check(&config).await?;
            println!("{status}");
        }
        Some(Commands::Init) => {
            let dir = AppConfig::ensure_config_dir()?;
            let config_path = dir.join("config.toml");
            if !config_path.exists() {
                let example = std::fs::read_to_string("config.example.toml")
                    .or_else(|_| {
                        std::fs::read_to_string(
                            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                                .join("../../config.example.toml"),
                        )
                    })
                    .unwrap_or_default();
                std::fs::write(&config_path, example)?;
            }
            println!("Config directory: {}", dir.display());
            println!("Edit {} to set your API keys.", config_path.display());
        }
        Some(Commands::Info) => {
            let prompts = PromptRegistry::discover()?;
            let skills = SkillRegistry::discover()?;
            let provider_label = match config.provider.kind {
                ProviderKind::Anthropic => format!("anthropic ({})", config.anthropic.model),
                ProviderKind::Lmstudio => format!("lmstudio ({})", config.lmstudio.base_url),
            };
            println!("Provider config: {provider_label}");
            println!("\nModes:");
            for (mode, name, desc) in prompts.modes() {
                println!("  {} — {}: {}", mode.as_str(), name, desc);
            }
            println!("\nSkills:");
            for skill in skills.list() {
                let cmd = skill
                    .slash_command
                    .clone()
                    .unwrap_or_else(|| format!("/{}", skill.id));
                println!("  {cmd} — {}", skill.name);
            }
        }
        Some(Commands::Chat { message }) => {
            run_chat(config, cli.mode.into(), cli.workdir, message).await?;
        }
        Some(Commands::Memory { command }) => {
            run_memory_command(config, command).await?;
        }
        Some(Commands::Knowledge { command }) => {
            run_knowledge_command(config, command).await?;
        }
        Some(Commands::Export { command }) => {
            run_export_command(config, command).await?;
        }
        None => {
            run_chat(config, cli.mode.into(), cli.workdir, None).await?;
        }
    }

    Ok(())
}

async fn run_chat(
    config: AppConfig,
    mode: ModeId,
    workdir: PathBuf,
    single_message: Option<String>,
) -> anyhow::Result<()> {
    let provider = factory::from_config(&config)?;
    let agent = Agent::new(provider)?;
    let memory = if config.memory.enabled {
        match MemoryRuntime::connect(&settings_from_config(&config.memory)).await {
            Ok(m) => Some(m),
            Err(e) => {
                eprintln!("Memory disabled for this session: {e}");
                None
            }
        }
    } else {
        None
    };
    let mut knowledge = if config.knowledge.enabled {
        let rt = KnowledgeRuntime::from_config(&config.knowledge);
        rt.startup_health_checks(&config.knowledge).await;
        Some(rt)
    } else {
        None
    };
    let mut session = Session::new(mode, workdir.canonicalize().unwrap_or(workdir));
    if let Some(mem) = &memory {
        mem.ensure_conversation(&mut session).await?;
    }
    if let Some(k) = &mut knowledge {
        k.apply_config_defaults(&mut session).await;
    }

    if let Some(msg) = single_message {
        handle_turn(
            &agent,
            memory.as_ref(),
            knowledge.as_mut(),
            &mut session,
            &msg,
        )
        .await?;
        return Ok(());
    }

    println!("DesktopMax ({})", mode.as_str());
    if memory.is_some() {
        println!("Long-term memory: enabled");
    }
    if knowledge.is_some() {
        println!("External knowledge: enabled");
    }
    println!("Type a message, /skill-name, or 'exit' to quit.\n");

    let stdin = tokio::io::stdin();
    let mut reader = tokio::io::BufReader::new(stdin);
    let mut line = String::new();

    loop {
        print!("> ");
        use tokio::io::AsyncBufReadExt;
        line.clear();
        if reader.read_line(&mut line).await? == 0 {
            break;
        }
        let input = line.trim();
        if input.is_empty() {
            continue;
        }
        if input == "exit" || input == "quit" {
            break;
        }
        handle_turn(
            &agent,
            memory.as_ref(),
            knowledge.as_mut(),
            &mut session,
            input,
        )
        .await?;
        println!();
    }

    Ok(())
}

async fn handle_turn(
    agent: &Agent,
    memory: Option<&MemoryRuntime>,
    knowledge: Option<&mut KnowledgeRuntime>,
    session: &mut Session,
    input: &str,
) -> anyhow::Result<()> {
    if let Some(k) = knowledge {
        match k.handle_slash_command(session, input).await? {
            CommandOutcome::Handled(msg) => {
                println!("{msg}");
                return Ok(());
            }
            CommandOutcome::Continue => {}
        }
        k.prepare_turn(session, input).await?;
    }

    if let Some(mem) = memory {
        mem.prepare_turn(session, input).await?;
    }

    let before_count = session.messages.len();
    let mut printed_any = false;

    agent
        .stream_send(
            session,
            input,
            |event| match event {
                AgentEvent::TextDelta(delta) => {
                    print!("{delta}");
                    printed_any = true;
                }
                AgentEvent::ToolUse { name, input, .. } => {
                    eprintln!("\n[tool: {name}] {input}");
                }
                AgentEvent::ToolResult {
                    name,
                    content,
                    is_error,
                } => {
                    let prefix = if is_error { "error" } else { "result" };
                    eprintln!("[{prefix}: {name}] {}", truncate(&content, 200));
                }
                AgentEvent::TurnComplete { .. } => {}
                AgentEvent::Error(err) => eprintln!("\nError: {err}"),
            },
            None,
        )
        .await?;

    if printed_any {
        println!();
    }

    if !session.knowledge_citations.is_empty() {
        println!("Sources:");
        for c in &session.knowledge_citations {
            println!(
                "  • [{}] {} (score {:.0}%) — {}",
                c.source_kind,
                c.title,
                c.score * 100.0,
                truncate(&c.excerpt, 120)
            );
            for link in &c.links {
                if let Some(url) = &link.url {
                    println!("    → {}: {url}", link.label);
                }
            }
        }
    }

    if let Some(mem) = memory {
        let mut last_assistant_id = None;
        for msg in &session.messages[before_count..] {
            if let Ok(Some(id)) = mem.persist_message(session, msg).await {
                if matches!(msg.role, desktopmax_core::messages::Role::Assistant) {
                    last_assistant_id = Some(id);
                }
            }
        }
        if let (Some(conv_id), Some(msg_id)) = (session.db_conversation_id, last_assistant_id) {
            mem.spawn_extraction(agent.provider_handle(), conv_id, Some(msg_id));
        }
    }

    Ok(())
}

async fn run_memory_command(config: AppConfig, command: MemoryCommands) -> anyhow::Result<()> {
    match command {
        MemoryCommands::Init => {
            let script =
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/setup-memory.sh");
            let status = std::process::Command::new("bash")
                .arg(&script)
                .current_dir(script.parent().unwrap().parent().unwrap())
                .status()?;
            if !status.success() {
                anyhow::bail!("setup-memory.sh failed with status {status}");
            }
        }
        MemoryCommands::Status => {
            let settings = settings_from_config(&config.memory);
            let status = memory_health(&settings.database_url).await?;
            println!("{status}");
            if config.memory.enabled {
                let runtime = MemoryRuntime::connect(&settings).await?;
                let user_id = runtime.store().ensure_user().await?;
                let (conversations, messages, facts, episodes) =
                    runtime.store().stats(user_id).await?;
                println!(
                    "conversations={conversations} messages={messages} active_facts={facts} episodes={episodes}"
                );
            } else {
                println!("memory.enabled is false in config — set enabled = true after setup");
            }
        }
        MemoryCommands::Facts { limit } => {
            let settings = settings_from_config(&config.memory);
            let runtime = MemoryRuntime::connect(&settings).await?;
            let user_id = runtime.store().ensure_user().await?;
            use desktopmax_memory::MemoryCategory;
            for category in [
                MemoryCategory::Profile,
                MemoryCategory::Objective,
                MemoryCategory::Opinion,
                MemoryCategory::Temporal,
            ] {
                let facts = runtime
                    .store()
                    .list_active_facts_by_category(user_id, category, limit)
                    .await?;
                if facts.is_empty() {
                    continue;
                }
                println!("\n## {}", category.section_title());
                for fact in facts {
                    println!("- {}", fact.object_text);
                }
            }
        }
        MemoryCommands::Consolidate => {
            let settings = settings_from_config(&config.memory);
            let runtime = MemoryRuntime::connect(&settings).await?;
            let result = runtime.run_consolidation().await?;
            println!(
                "Consolidation complete: auto_merged={} resolution_questions={}",
                result.auto_merged, result.questions_created
            );
        }
        MemoryCommands::Resolutions => {
            let settings = settings_from_config(&config.memory);
            let runtime = MemoryRuntime::connect(&settings).await?;
            let user_id = runtime.store().ensure_user().await?;
            let questions =
                MemoryConsolidator::list_pending_resolutions(runtime.store(), user_id).await?;
            if questions.is_empty() {
                println!("No pending resolution questions.");
            }
            for q in questions {
                println!("\nID: {}", q.id);
                println!("{}", q.question_text);
                for opt in &q.options {
                    println!("  [{}] {} — {}", opt.id, opt.label, opt.description);
                }
            }
        }
        MemoryCommands::Resolve {
            question_id,
            option_id,
        } => {
            let settings = settings_from_config(&config.memory);
            let runtime = MemoryRuntime::connect(&settings).await?;
            let user_id = runtime.store().ensure_user().await?;
            let qid = uuid::Uuid::parse_str(&question_id)?;
            MemoryConsolidator::resolve_question(runtime.store(), user_id, qid, &option_id).await?;
            println!("Resolved {question_id} with option {option_id}");
        }
    }
    Ok(())
}

async fn run_knowledge_command(
    config: AppConfig,
    command: KnowledgeCommands,
) -> anyhow::Result<()> {
    if !config.knowledge.enabled {
        anyhow::bail!("Knowledge is disabled — set [knowledge] enabled = true in config");
    }
    let runtime = KnowledgeRuntime::from_config(&config.knowledge);
    let session = Session::new(ModeId::Chat, std::env::current_dir()?);

    match command {
        KnowledgeCommands::Status => {
            let sources = runtime.list_sources(&session).await?;
            if sources.is_empty() {
                println!("No knowledge sources configured.");
                return Ok(());
            }
            for s in sources {
                let health_icon = match s.health.status {
                    desktopmax_knowledge::HealthStatus::Healthy => "ok",
                    desktopmax_knowledge::HealthStatus::Degraded => "degraded",
                    desktopmax_knowledge::HealthStatus::Unreachable => "down",
                };
                println!(
                    "{} [{health_icon}] {} ({}) — {}",
                    if s.enabled { "●" } else { "○" },
                    s.display_name,
                    s.id,
                    s.health.message
                );
                if let Some(scope) = &s.active_scope_name {
                    println!("    scope: {scope}");
                }
            }
        }
        KnowledgeCommands::Scopes { source } => {
            let scopes = runtime.list_scopes(&source).await?;
            for scope in scopes {
                println!("{} — {}", scope.id, scope.name);
            }
        }
    }
    Ok(())
}

async fn run_export_command(config: AppConfig, command: ExportCommands) -> anyhow::Result<()> {
    use desktopmax_conversations::{settings_from_config, ConversationStore, FeedbackExportFormat};

    match command {
        ExportCommands::Feedback { format, output } => {
            if !config.conversations.enabled {
                anyhow::bail!(
                    "conversations persistence is disabled — set [conversations] enabled = true in config"
                );
            }
            let export_format = FeedbackExportFormat::from_str_id(&format).ok_or_else(|| {
                anyhow::anyhow!("unknown format {format:?} — use kto, dpo, or sft")
            })?;
            let store =
                ConversationStore::connect(&settings_from_config(&config.conversations)).await?;
            let body = store.export_feedback(export_format).await?;
            if let Some(parent) = output.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&output, body)?;
            let lines = std::fs::read_to_string(&output)?
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count();
            println!("Exported {lines} {} row(s) to {}", format, output.display());
        }
    }
    Ok(())
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}...", s.chars().take(max).collect::<String>())
    }
}
