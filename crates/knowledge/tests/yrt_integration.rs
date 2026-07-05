//! Optional live YRT integration test.
//! Run: YRT_INTEGRATION=1 cargo test -p desktopmax-knowledge -- --ignored

use desktopmax_core::config::{KnowledgeSection, KnowledgeSourceEntry};
use desktopmax_knowledge::source::KnowledgeSource;
use desktopmax_knowledge::{KnowledgeRuntime, RetrieveRequest};

#[tokio::test]
#[ignore]
async fn live_yrt_health_and_search() {
    if std::env::var("YRT_INTEGRATION").ok().as_deref() != Some("1") {
        return;
    }

    let section = KnowledgeSection {
        enabled: true,
        sources: vec![KnowledgeSourceEntry {
            id: "youtube-recordings".into(),
            source_type: "yrt".into(),
            enabled: true,
            display_name: "YouTube Recordings".into(),
            base_url: std::env::var("DESKTOPMAX_YRT_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:8787".into()),
            default_scope_id: std::env::var("DESKTOPMAX_YRT_PROJECT").ok(),
            health_check_on_startup: false,
            ..Default::default()
        }],
        ..Default::default()
    };

    let runtime = KnowledgeRuntime::from_config(&section);
    let session = desktopmax_core::Session::new(
        desktopmax_core::prompts::ModeId::Chat,
        std::env::current_dir().unwrap(),
    );
    let sources = runtime.list_sources(&session).await.unwrap();
    assert!(!sources.is_empty());

    let source = runtime.registry().get("youtube-recordings").unwrap();
    let scopes = source.list_scopes().await.unwrap();
    if scopes.is_empty() {
        return;
    }
    let response = source
        .retrieve(RetrieveRequest {
            query: "test".into(),
            scope_id: Some(scopes[0].id.clone()),
            limit: 3,
            source_kinds: None,
        })
        .await
        .unwrap();
    assert!(!response.prompt_block.is_empty() || response.chunks.is_empty());
}
