use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use uuid::Uuid;

use desktopmax_core::messages::Role;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConversationEvent {
    TurnStarted {
        conversation_id: Uuid,
        turn_id: Uuid,
    },
    MessagePersisted {
        conversation_id: Uuid,
        message_id: Uuid,
        role: Role,
    },
    TurnCompleted {
        conversation_id: Uuid,
        turn_id: Uuid,
    },
    PreferenceCandidateRecorded {
        conversation_id: Uuid,
        parent_id: Uuid,
        chosen_message_id: Uuid,
        rejected_message_ids: Vec<Uuid>,
        timestamp: chrono::DateTime<chrono::Utc>,
    },
    FeedbackRecorded {
        feedback_id: Uuid,
        conversation_id: Uuid,
        message_id: Option<Uuid>,
        rating: Option<i32>,
    },
    PreferencePairCreated {
        pair_id: Uuid,
        conversation_id: Uuid,
        source: String,
    },
}

#[derive(Clone)]
pub struct EventBus {
    sender: broadcast::Sender<ConversationEvent>,
}

impl EventBus {
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity);
        Self { sender }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ConversationEvent> {
        self.sender.subscribe()
    }

    pub fn emit(&self, event: ConversationEvent) {
        let _ = self.sender.send(event);
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(256)
    }
}
