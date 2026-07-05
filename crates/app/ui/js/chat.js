import { invoke, Channel } from "./tauri.js";
import { $ } from "./tauri.js";
import {
  getDashboard,
  isStreaming,
  setStreaming,
  getCurrentAssistantEl,
  setCurrentAssistantEl,
  getMemoryPollTimer,
  setMemoryPollTimer,
  getActiveConversationId,
  setCanContinue,
} from "./state.js";
import { escapeHtml, openExternal } from "./utils.js";
import { renderPendingCard } from "./memory-view.js";
import { refreshHistoryList, refreshBranchBar } from "./history.js";
import { refreshContextBudget } from "./context-budget.js";
import { refreshDashboard, updateSendState } from "./main.js";
import { openScopeDrawer } from "./knowledge-view.js";

function hideWelcome() {
  const w = $("#welcome");
  if (w) w.remove();
}

export function appendMessage(role, text, extraClass = "") {
  hideWelcome();
  const el = document.createElement("div");
  el.className = `msg ${role} ${extraClass}`.trim();
  el.textContent = text;
  $("#messages").appendChild(el);
  el.scrollIntoView({ behavior: "smooth", block: "end" });
  return el;
}

async function sendMessage() {
  const input = $("#chat-input");
  const text = input.value.trim();
  const dashboard = getDashboard();
  if (!text || isStreaming() || !dashboard?.connected) return;

  setStreaming(true);
  setCanContinue(false);
  input.value = "";
  input.style.height = "auto";
  updateSendState();

  appendMessage("user", text);
  setCurrentAssistantEl(appendMessage("assistant", "…"));
  getCurrentAssistantEl().dataset.streaming = "1";

  try {
    const channel = new Channel();
    channel.onmessage = handleChatEvent;
    await invoke("send_message", { message: text, onEvent: channel });
  } catch (e) {
    setStreaming(false);
    getCurrentAssistantEl()?.remove();
    appendMessage("error", String(e), "error");
    setCurrentAssistantEl(null);
    updateSendState();
  }
}

function handleChatEvent(payload) {
  const { kind, content, tool_name, is_error, citations } = payload ?? {};
  if (!kind) return;

  let currentAssistantEl = getCurrentAssistantEl();

  if (kind === "text_delta" && content) {
    if (!currentAssistantEl) {
      currentAssistantEl = appendMessage("assistant", "");
      setCurrentAssistantEl(currentAssistantEl);
    }
    if (currentAssistantEl.dataset.streaming === "1") {
      currentAssistantEl.textContent = "";
      delete currentAssistantEl.dataset.streaming;
    }
    currentAssistantEl.textContent += content;
    currentAssistantEl.scrollIntoView({ behavior: "smooth", block: "end" });
  } else if (kind === "turn_complete" && content) {
    if (!currentAssistantEl) {
      currentAssistantEl = appendMessage("assistant", content);
      setCurrentAssistantEl(currentAssistantEl);
    } else {
      currentAssistantEl.textContent = content;
    }
    delete currentAssistantEl?.dataset.streaming;
  } else if (kind === "tool_use") {
    appendMessage("tool", `Using ${tool_name}…`, "tool");
  } else if (kind === "tool_result") {
    const prefix = is_error ? "Tool error" : "Tool result";
    appendMessage("tool", `${prefix} (${tool_name}): ${content.slice(0, 200)}${content.length > 200 ? "…" : ""}`, "tool");
  } else if (kind === "error") {
    setStreaming(false);
    if (currentAssistantEl?.dataset.streaming === "1") {
      currentAssistantEl.remove();
      setCurrentAssistantEl(null);
    }
    appendMessage("error", content, "error");
    updateSendState();
  } else if (kind === "handled") {
    setStreaming(false);
    setCurrentAssistantEl(null);
    appendMessage("assistant", content);
    updateSendState();
  } else if (kind === "done") {
    setStreaming(false);
    currentAssistantEl = getCurrentAssistantEl();
    if (content && currentAssistantEl) {
      currentAssistantEl.textContent = content;
      delete currentAssistantEl.dataset.streaming;
    } else if (currentAssistantEl?.dataset.streaming === "1") {
      currentAssistantEl.remove();
      appendMessage("error", "No response received from the model.", "error");
      setCurrentAssistantEl(null);
      currentAssistantEl = null;
    }
    if (citations?.length && currentAssistantEl) {
      attachCitations(currentAssistantEl, citations);
    }
    setCurrentAssistantEl(null);
    updateSendState();
    scheduleMemoryRefresh();
    refreshHistoryList();
    refreshContextBudget();
    if (getActiveConversationId()) refreshBranchBar();
  }
}

export function scheduleMemoryRefresh() {
  clearTimeout(getMemoryPollTimer());
  setMemoryPollTimer(
    setTimeout(async () => {
      await refreshDashboard();
      const drawer = $("#memory-drawer");
      if (!drawer.classList.contains("hidden")) await refreshDrawer();
    }, 4000)
  );
}

function attachCitations(msgEl, citations) {
  if (!msgEl || !citations?.length) return;
  const wrap = document.createElement("details");
  wrap.className = "citations";
  const summary = document.createElement("summary");
  summary.textContent = `Sources (${citations.length})`;
  wrap.appendChild(summary);
  const list = document.createElement("div");
  list.className = "citation-list";
  citations.forEach((c) => {
    const item = document.createElement("div");
    item.className = "citation-item";
    const badge = c.source_kind === "wiki" ? "wiki" : "transcription";
    item.innerHTML = `<div class="citation-head"><span class="kind-badge ${badge}">${escapeHtml(c.source_kind)}</span> <strong>${escapeHtml(c.title)}</strong> <span class="score">${Math.round(c.score * 100)}%</span></div><p>${escapeHtml(c.excerpt)}</p>`;
    const links = document.createElement("div");
    links.className = "citation-links";
    (c.links || []).forEach((l) => {
      if (l.url) {
        const a = document.createElement("a");
        a.href = "#";
        a.textContent = l.label;
        a.addEventListener("click", (e) => {
          e.preventDefault();
          openExternal(l.url);
        });
        links.appendChild(a);
      } else {
        const span = document.createElement("span");
        span.textContent = l.label;
        links.appendChild(span);
      }
    });
    item.appendChild(links);
    list.appendChild(item);
  });
  wrap.appendChild(list);
  msgEl.after(wrap);
}

function openDrawer() {
  $("#memory-drawer").classList.remove("hidden");
  $("#drawer-backdrop").classList.remove("hidden");
  refreshDrawer();
}

function closeDrawer() {
  $("#memory-drawer").classList.add("hidden");
  $("#drawer-backdrop").classList.add("hidden");
}

async function refreshDrawer() {
  const list = $("#drawer-list");
  list.innerHTML = "";
  try {
    const pending = await invoke("memory_list_pending");
    if (!pending.length) {
      list.innerHTML = '<p class="empty-note">All caught up — nothing to review.</p>';
      return;
    }
    pending.forEach((item) => list.appendChild(renderPendingCard(item, true)));
  } catch (e) {
    list.innerHTML = `<p class="empty-note">${escapeHtml(String(e))}</p>`;
  }
}

export function initChat() {
  $("#send-btn").addEventListener("click", sendMessage);
  $("#stop-btn")?.addEventListener("click", async () => {
    try {
      await invoke("stop_generation");
      setCanContinue(true);
      updateSendState();
    } catch (e) {
      console.error(e);
    }
  });

  $("#continue-btn")?.addEventListener("click", async () => {
    setCanContinue(false);
    updateSendState();
    const input = $("#chat-input");
    input.value = "Please continue your previous response from where you left off.";
    await sendMessage();
  });

  $("#chat-input").addEventListener("input", () => {
    const ta = $("#chat-input");
    ta.style.height = "auto";
    ta.style.height = Math.min(ta.scrollHeight, 160) + "px";
    updateSendState();
  });

  $("#chat-input").addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      sendMessage();
    }
  });

  $("#memory-chip").addEventListener("click", openDrawer);
  $("#close-drawer").addEventListener("click", closeDrawer);
  $("#drawer-backdrop").addEventListener("click", closeDrawer);
  $("#scope-chip")?.addEventListener("click", openScopeDrawer);
}
