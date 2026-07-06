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
  setActiveConversationId,
} from "./state.js";
import { escapeHtml, openExternal } from "./utils.js";
import { renderPendingCard } from "./memory-view.js";
import { refreshHistoryList, refreshBranchBar, renderConversationMessages } from "./history.js";
import { refreshContextBudget } from "./context-budget.js";
import { refreshDashboard, updateSendState } from "./main.js";
import { openScopeDrawer } from "./knowledge-view.js";

function hideWelcome() {
  const w = $("#welcome");
  if (w) w.remove();
}

export function appendMessage(role, text, extraClass = "", messageId = null) {
  hideWelcome();
  const el = document.createElement("div");
  el.className = `msg ${role} ${extraClass}`.trim();
  if (messageId) el.dataset.messageId = messageId;
  const body = document.createElement("div");
  body.className = "msg-body";
  body.textContent = text;
  el.appendChild(body);
  if (messageId && (role === "assistant" || role === "user")) {
    attachMessageControls(el, messageId, role);
  }
  $("#messages").appendChild(el);
  el.scrollIntoView({ behavior: "smooth", block: "end" });
  return el;
}

async function attachMessageControls(el, messageId, role) {
  const bar = document.createElement("div");
  bar.className = "msg-controls";
  if (role === "assistant") {
    const regen = document.createElement("button");
    regen.type = "button";
    regen.className = "msg-control-btn";
    regen.textContent = "Regenerate ▾";
    regen.title = "Create a new assistant variant";
    regen.addEventListener("click", (e) => showRegenerateMenu(messageId, e.currentTarget));
    bar.appendChild(regen);
  }
  if (role === "user") {
    const edit = document.createElement("button");
    edit.type = "button";
    edit.className = "msg-control-btn";
    edit.textContent = "Edit";
    edit.addEventListener("click", () => editUserTurn(el, messageId));
    bar.appendChild(edit);
  }
  const branch = document.createElement("span");
  branch.className = "msg-branch-nav hidden";
  bar.appendChild(branch);
  el.appendChild(bar);
  await refreshMessageBranchNav(messageId, branch);
  if (role === "assistant") {
    const { attachAssistantFeedback } = await import("./feedback.js");
    attachAssistantFeedback(el, messageId);
  }
}

async function refreshMessageBranchNav(messageId, branchEl) {
  try {
    const data = await invoke("conversation_message_siblings", { message_id: messageId });
    if (!data || data.total < 2) {
      branchEl.classList.add("hidden");
      return;
    }
    branchEl.classList.remove("hidden");
    branchEl.innerHTML = "";
    const prev = document.createElement("button");
    prev.type = "button";
    prev.textContent = "‹";
    prev.disabled = data.active_index <= 0;
    const label = document.createElement("span");
    label.textContent = `${data.active_index + 1}/${data.total}`;
    const next = document.createElement("button");
    next.type = "button";
    next.textContent = "›";
    next.disabled = data.active_index >= data.total - 1;
    prev.addEventListener("click", async () => {
      const sib = data.siblings[data.active_index - 1];
      if (sib) await switchToSibling(sib.message_id);
    });
    next.addEventListener("click", async () => {
      const sib = data.siblings[data.active_index + 1];
      if (sib) await switchToSibling(sib.message_id);
    });
    branchEl.append(prev, label, next);
  } catch {
    branchEl.classList.add("hidden");
  }
}

async function switchToSibling(messageId) {
  const { loadConversation, renderConversationMessages } = await import("./history.js");
  const data = await invoke("conversation_set_active_branch", { message_id: messageId });
  renderConversationMessages(data.messages);
  const { refreshBranchBar } = await import("./history.js");
  refreshBranchBar();
  const { refreshContextBudget } = await import("./context-budget.js");
  refreshContextBudget();
}

async function triggerRegenerateSend() {
  const input = $("#chat-input");
  input.value = "Please regenerate your previous response.";
  await sendMessage();
}

async function runRegenerateFork(messageId, opts = {}) {
  const data = await invoke("conversation_regenerate", {
    payload: {
      message_id: messageId,
      model: opts.model ?? null,
      provider: opts.provider ?? null,
    },
  });
  const { renderConversationMessages } = await import("./history.js");
  renderConversationMessages(data.messages);
  return data;
}

function showRegenerateMenu(messageId, anchor) {
  document.querySelectorAll(".regenerate-menu").forEach((m) => m.remove());
  const menu = document.createElement("div");
  menu.className = "regenerate-menu";
  const items = [
    { label: "Same model & prompt", action: () => regenerateMessage(messageId) },
    {
      label: "Different model…",
      action: () => regenerateWithModel(messageId),
    },
    {
      label: "Different prompt (⌘K)…",
      action: () => regenerateWithPrompt(messageId),
    },
  ];
  for (const item of items) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.textContent = item.label;
    btn.addEventListener("click", () => {
      menu.remove();
      item.action();
    });
    menu.appendChild(btn);
  }
  anchor.after(menu);
  const dismiss = (e) => {
    if (!menu.contains(e.target) && e.target !== anchor) {
      menu.remove();
      document.removeEventListener("click", dismiss);
    }
  };
  setTimeout(() => document.addEventListener("click", dismiss), 0);
}

async function regenerateWithModel(messageId) {
  try {
    const model = prompt("Model ID (empty = keep current):", "")?.trim();
    const provider = prompt("Provider: anthropic or lmstudio (empty = keep current):", "")?.trim();
    await runRegenerateFork(messageId, {
      model: model || null,
      provider: provider || null,
    });
    await triggerRegenerateSend();
  } catch (e) {
    const { toast } = await import("./utils.js");
    toast(String(e), true);
  }
}

async function regenerateWithPrompt(messageId) {
  try {
    await runRegenerateFork(messageId);
    const { openPromptSwitcherWithCallback } = await import("./prompts.js");
    openPromptSwitcherWithCallback(async () => {
      await triggerRegenerateSend();
    });
  } catch (e) {
    const { toast } = await import("./utils.js");
    toast(String(e), true);
  }
}

async function regenerateMessage(messageId) {
  try {
    await runRegenerateFork(messageId);
    await triggerRegenerateSend();
  } catch (e) {
    const { toast } = await import("./utils.js");
    toast(String(e), true);
  }
}

async function editUserTurn(el, messageId) {
  const body = el.querySelector(".msg-body");
  const current = body?.textContent || "";
  const updated = prompt("Edit message:", current);
  if (updated == null || updated.trim() === current.trim()) return;
  try {
    const data = await invoke("conversation_edit_turn", {
      payload: { message_id: messageId, new_content: updated.trim() },
    });
    const { renderConversationMessages } = await import("./history.js");
    renderConversationMessages(data.messages);
    const input = $("#chat-input");
    input.value = "Please respond to my edited message.";
    await sendMessage();
  } catch (e) {
    const { toast } = await import("./utils.js");
    toast(String(e), true);
  }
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

function msgBody(el) {
  return el?.querySelector(".msg-body") ?? el;
}

function setMsgText(el, text) {
  const body = msgBody(el);
  if (body) body.textContent = text;
}

function appendMsgText(el, text) {
  const body = msgBody(el);
  if (body) body.textContent += text;
}

async function refreshLiveThread(payload) {
  await refreshDashboard();
  const convId = payload?.conversation_id || getActiveConversationId();
  if (!convId) return;
  if (payload?.conversation_id) {
    setActiveConversationId(payload.conversation_id);
  }
  try {
    const data = await invoke("conversation_get", { id: convId });
    renderConversationMessages(data.messages);
    if (payload?.citations?.length) {
      const msgs = $("#messages").querySelectorAll(".msg.assistant");
      const last = msgs[msgs.length - 1];
      if (last) attachCitations(last, payload.citations);
    }
    refreshHistoryList();
    refreshBranchBar();
    refreshContextBudget();
    const { initConversationRating } = await import("./feedback.js");
    await initConversationRating(convId);
  } catch (e) {
    console.error("refresh live thread", e);
  }
}

function handleChatEvent(payload) {
  const { kind, content, tool_name, is_error, citations, conversation_id } = payload ?? {};
  if (!kind) return;

  let currentAssistantEl = getCurrentAssistantEl();

  if (kind === "text_delta" && content) {
    if (!currentAssistantEl) {
      currentAssistantEl = appendMessage("assistant", "");
      setCurrentAssistantEl(currentAssistantEl);
    }
    if (currentAssistantEl.dataset.streaming === "1") {
      setMsgText(currentAssistantEl, "");
      delete currentAssistantEl.dataset.streaming;
    }
    appendMsgText(currentAssistantEl, content);
    currentAssistantEl.scrollIntoView({ behavior: "smooth", block: "end" });
  } else if (kind === "turn_complete" && content) {
    if (!currentAssistantEl) {
      currentAssistantEl = appendMessage("assistant", content);
      setCurrentAssistantEl(currentAssistantEl);
    } else {
      setMsgText(currentAssistantEl, content);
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
      setMsgText(currentAssistantEl, content);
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
    void refreshLiveThread({ conversation_id, citations });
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
