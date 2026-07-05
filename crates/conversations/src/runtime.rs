use std::sync::Arc;

use desktopmax_core::config::ConversationsSection;
use desktopmax_core::messages::{ContentBlock, Message, Role};
use desktopmax_core::session::Session;
use desktopmax_core::ProviderKind;
use uuid::Uuid;

use crate::error::Result;
use crate::events::{ConversationEvent, EventBus};
use crate::store::ConversationStore;
use crate::types::{AppendMessageInput, ConversationsSettings, CreateConversationInput};

pub fn settings_from_config(section: &ConversationsSection) -> ConversationsSettings {
    ConversationsSettings {
        enabled: section.enabled,
        database_path: section.database_path.clone(),
        encrypt_content: section.encrypt_content,
    }
}

pub struct ConversationRuntime {
    store: ConversationStore,
    #[allow(dead_code)]
    settings: ConversationsSettings,
    events: Arc<EventBus>,
}

impl ConversationRuntime {
    pub async fn connect(settings: &ConversationsSettings, events: Arc<EventBus>) -> Result<Self> {
        let store = ConversationStore::connect(settings).await?;
        Ok(Self {
            store,
            settings: settings.clone(),
            events,
        })
    }

    pub fn store(&self) -> &ConversationStore {
        &self.store
    }

    pub fn events(&self) -> &EventBus {
        &self.events
    }

    pub async fn ensure_conversation(
        &self,
        active_id: &mut Option<Uuid>,
        title: Option<String>,
        mode: &str,
    ) -> Result<Uuid> {
        if let Some(id) = *active_id {
            return Ok(id);
        }
        let conv = self
            .store
            .create_conversation(&CreateConversationInput {
                title,
                project_id: None,
                mode: mode.to_string(),
                system_prompt_version_id: None,
            })
            .await?;
        *active_id = Some(conv.id);
        Ok(conv.id)
    }

    pub fn begin_turn(&self, conversation_id: Uuid) -> Uuid {
        let turn_id = Uuid::new_v4();
        self.events.emit(ConversationEvent::TurnStarted {
            conversation_id,
            turn_id,
        });
        turn_id
    }

    pub async fn persist_message(
        &self,
        conversation_id: Uuid,
        message: &Message,
        model: Option<&str>,
        provider: Option<&str>,
        token_in: Option<i64>,
        token_out: Option<i64>,
    ) -> Result<Uuid> {
        let record = self
            .store
            .append_message(&AppendMessageInput {
                conversation_id,
                role: message.role,
                content: message.content.clone(),
                parent_id: None,
                model: model.map(str::to_string),
                provider: provider.map(str::to_string),
                prompt_version_id: None,
                token_in,
                token_out,
            })
            .await?;
        self.events.emit(ConversationEvent::MessagePersisted {
            conversation_id,
            message_id: record.id,
            role: message.role,
        });
        Ok(record.id)
    }

    pub fn complete_turn(&self, conversation_id: Uuid, turn_id: Uuid) {
        self.events.emit(ConversationEvent::TurnCompleted {
            conversation_id,
            turn_id,
        });
    }

    pub fn provider_label(kind: ProviderKind) -> &'static str {
        match kind {
            ProviderKind::Anthropic => "anthropic",
            ProviderKind::Lmstudio => "lmstudio",
        }
    }

    pub fn message_from_core(message: &Message) -> Vec<ContentBlock> {
        message.content.clone()
    }

    pub fn load_session_messages(session: &mut Session, messages: &[crate::types::MessageRecord]) {
        session.messages.clear();
        for record in messages {
            session.messages.push(record.to_core_message());
        }
        if session.title.is_none() {
            if let Some(first_user) = messages.iter().find(|m| m.role == Role::User) {
                session.title = Some(first_user.searchable_text());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ConversationsSettings;
    use desktopmax_core::messages::Message;
    use std::sync::Arc;
    use tempfile::TempDir;

    #[tokio::test]
    async fn turn_lifecycle_emits_events() {
        let dir = TempDir::new().unwrap();
        let settings = ConversationsSettings {
            enabled: true,
            database_path: dir.path().join("events.db").display().to_string(),
            encrypt_content: false,
        };
        let bus = Arc::new(EventBus::default());
        let mut rx = bus.subscribe();
        let rt = ConversationRuntime::connect(&settings, bus.clone())
            .await
            .unwrap();
        let mut active_id = None;
        let cid = rt
            .ensure_conversation(&mut active_id, Some("Event test".into()), "chat")
            .await
            .unwrap();
        let turn_id = rt.begin_turn(cid);

        let started = rx.try_recv().unwrap();
        assert!(matches!(
            started,
            ConversationEvent::TurnStarted { conversation_id, turn_id: tid }
            if conversation_id == cid && tid == turn_id
        ));

        let msg = Message::user("hello");
        rt.persist_message(cid, &msg, None, None, None, None)
            .await
            .unwrap();
        let persisted = rx.try_recv().unwrap();
        assert!(matches!(
            persisted,
            ConversationEvent::MessagePersisted {
                conversation_id,
                role: Role::User,
                ..
            } if conversation_id == cid
        ));

        rt.complete_turn(cid, turn_id);
        let completed = rx.try_recv().unwrap();
        assert!(matches!(
            completed,
            ConversationEvent::TurnCompleted { conversation_id, turn_id: tid }
            if conversation_id == cid && tid == turn_id
        ));
    }
}
