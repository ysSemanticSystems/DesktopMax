import { invoke, listen } from "./tauri.js";
import { $, $$ } from "./tauri.js";
import {
  getDashboard,
  setDashboard,
  getActiveConversationId,
  setActiveConversationId,
  isStreaming,
  getCanContinue,
} from "./state.js";
import { refreshMemoryView } from "./memory-view.js";
import { refreshKnowledgeView } from "./knowledge-view.js";
import { loadSettings } from "./settings.js";
import { refreshHistoryList, loadConversation } from "./history.js";
import { refreshContextBudget } from "./context-budget.js";
import { initChat, scheduleMemoryRefresh } from "./chat.js";
import { initHistory } from "./history.js";
import { initPrompts } from "./prompts.js";
import { initSettings } from "./settings.js";
import { initMemoryView } from "./memory-view.js";
import { initKnowledgeView } from "./knowledge-view.js";

export function showView(name) {
  $$(".nav-link").forEach((b) => b.classList.toggle("active", b.dataset.view === name));
  $$(".view").forEach((v) => v.classList.toggle("active", v.id === `view-${name}`));
  if (name === "memory") refreshMemoryView();
  if (name === "knowledge") refreshKnowledgeView();
  if (name === "chat") {
    updateChatHeader();
    refreshHistoryList();
    refreshContextBudget();
  }
  if (name === "settings") loadSettings();
}

export async function refreshDashboard() {
  try {
    const dashboard = await invoke("get_dashboard");
    setDashboard(dashboard);
    if (dashboard?.active_conversation_id) {
      setActiveConversationId(dashboard.active_conversation_id);
    }
    updateConnectionPill();
    updateMemoryBadges();
    updateScopeChip();
    updateChatHeader();
    updateSendState();
  } catch (e) {
    console.error(e);
  }
}

function updateConnectionPill() {
  const pill = $("#connection-pill");
  const dashboard = getDashboard();
  if (!dashboard) return;
  if (dashboard.connected) {
    pill.textContent = `${dashboard.provider_label} · ${dashboard.mode_label}`;
    pill.className = "connection-pill ok";
  } else {
    pill.textContent = "Not connected — open Settings";
    pill.className = "connection-pill warn";
  }
}

export function applyLocalDashboardAfterSave() {
  const provider = document.querySelector('input[name="provider"]:checked')?.value || "lmstudio";
  const mode = document.querySelector('input[name="mode"]:checked')?.value || "chat";
  const modeLabels = { chat: "Chat", code: "Code assistant", cowork: "Cowork" };
  const dashboard = getDashboard();
  setDashboard({
    ...(dashboard || {}),
    connected: true,
    provider_label: provider === "lmstudio" ? "Local model (LM Studio)" : "Claude (Anthropic)",
    mode,
    mode_label: modeLabels[mode] || "Chat",
    memory_enabled: $("#memory-enabled")?.checked ?? dashboard?.memory_enabled,
    knowledge_enabled: $("#knowledge-enabled")?.checked ?? dashboard?.knowledge_enabled,
  });
  updateConnectionPill();
  updateSendState();
}

function updateMemoryBadges() {
  const dashboard = getDashboard();
  const count = dashboard?.pending_memory_count ?? 0;
  const badge = $("#nav-memory-badge");
  const chip = $("#memory-chip");
  const chipText = $("#memory-chip-text");

  if (count > 0 && dashboard?.memory_enabled) {
    badge.textContent = count;
    badge.classList.remove("hidden");
    chip.classList.remove("hidden");
    chipText.textContent =
      count === 1 ? "1 memory to review" : `${count} memories to review`;
  } else {
    badge.classList.add("hidden");
    chip.classList.add("hidden");
  }
}

function updateScopeChip() {
  const chip = $("#scope-chip");
  const text = $("#scope-chip-text");
  const dashboard = getDashboard();
  if (!chip || !dashboard) return;
  if (dashboard.knowledge_enabled && dashboard.knowledge_scope_label) {
    chip.classList.remove("hidden");
    text.textContent = `📚 ${dashboard.knowledge_scope_label}`;
  } else {
    chip.classList.add("hidden");
  }
}

function updateChatHeader() {
  const dashboard = getDashboard();
  if (!dashboard) return;
  $("#chat-title").textContent = dashboard.mode_label;
  let sub = dashboard.connected
    ? "Ask anything — memories need your approval before they're saved."
    : "Connect your AI in Settings to start chatting.";
  if (dashboard.knowledge_enabled) {
    sub += " External knowledge is searched automatically when a project is selected.";
  }
  $("#chat-subtitle").textContent = sub;
}

export function updateSendState() {
  const dashboard = getDashboard();
  const input = $("#chat-input");
  const canSend = dashboard?.connected && input.value.trim() && !isStreaming();
  $("#send-btn").disabled = !canSend;
  $("#stop-btn")?.classList.toggle("hidden", !isStreaming());
  $("#send-btn")?.classList.toggle("hidden", isStreaming());
  $("#continue-btn")?.classList.toggle("hidden", isStreaming() || !getCanContinue());
}

function initNavigation() {
  $$(".nav-link").forEach((btn) => {
    btn.addEventListener("click", () => {
      const view = btn.dataset.view;
      showView(view);
    });
  });
}

async function init() {
  initNavigation();
  initChat();
  initHistory();
  initPrompts();
  initSettings();
  initMemoryView();
  initKnowledgeView();

  try {
    await listen("memory-queue-updated", async () => {
      await refreshDashboard();
      scheduleMemoryRefresh();
    });
  } catch (e) {
    console.error("Failed to register memory listener", e);
  }

  refreshDashboard().then(async () => {
    if (getActiveConversationId()) {
      try {
        await loadConversation(getActiveConversationId());
      } catch (e) {
        console.error("load active conversation", e);
      }
    }
  });
  loadSettings();
  refreshHistoryList();
  updateSendState();
}

init();
