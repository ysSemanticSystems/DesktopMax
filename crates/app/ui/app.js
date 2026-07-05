const { invoke, Channel } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const shell = window.__TAURI__.plugin?.shell;

const $ = (sel) => document.querySelector(sel);
const $$ = (sel) => document.querySelectorAll(sel);

let dashboard = null;
let streaming = false;
let currentAssistantEl = null;
let memoryPollTimer = null;
let activeConversationId = null;
let historyFilter = "active";
let canContinue = false;
let activePromptVersionId = null;
let activePromptTitle = null;
let editorPromptId = null;
let editorVersionId = null;
let editorVersions = [];

// --- Navigation ---
$$(".nav-link").forEach((btn) => {
  btn.addEventListener("click", () => {
    const view = btn.dataset.view;
    showView(view);
  });
});

function showView(name) {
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

// --- Dashboard & connection ---
async function refreshDashboard() {
  try {
    dashboard = await invoke("get_dashboard");
    if (dashboard?.active_conversation_id) {
      activeConversationId = dashboard.active_conversation_id;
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
  if (!dashboard) return;
  if (dashboard.connected) {
    pill.textContent = `${dashboard.provider_label} · ${dashboard.mode_label}`;
    pill.className = "connection-pill ok";
  } else {
    pill.textContent = "Not connected — open Settings";
    pill.className = "connection-pill warn";
  }
}

function applyLocalDashboardAfterSave() {
  const provider = document.querySelector('input[name="provider"]:checked')?.value || "lmstudio";
  const mode = document.querySelector('input[name="mode"]:checked')?.value || "chat";
  const modeLabels = { chat: "Chat", code: "Code assistant", cowork: "Cowork" };
  dashboard = {
    ...(dashboard || {}),
    connected: true,
    provider_label: provider === "lmstudio" ? "Local model (LM Studio)" : "Claude (Anthropic)",
    mode,
    mode_label: modeLabels[mode] || "Chat",
    memory_enabled: $("#memory-enabled")?.checked ?? dashboard?.memory_enabled,
    knowledge_enabled: $("#knowledge-enabled")?.checked ?? dashboard?.knowledge_enabled,
  };
  updateConnectionPill();
  updateSendState();
}

function updateMemoryBadges() {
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
  if (!chip || !dashboard) return;
  if (dashboard.knowledge_enabled && dashboard.knowledge_scope_label) {
    chip.classList.remove("hidden");
    text.textContent = `📚 ${dashboard.knowledge_scope_label}`;
  } else {
    chip.classList.add("hidden");
  }
}

function updateChatHeader() {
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

function updateSendState() {
  const input = $("#chat-input");
  const canSend = dashboard?.connected && input.value.trim() && !streaming;
  $("#send-btn").disabled = !canSend;
  $("#stop-btn")?.classList.toggle("hidden", !streaming);
  $("#send-btn")?.classList.toggle("hidden", streaming);
  $("#continue-btn")?.classList.toggle("hidden", streaming || !canContinue);
}

// --- Chat ---
function hideWelcome() {
  const w = $("#welcome");
  if (w) w.remove();
}

function appendMessage(role, text, extraClass = "") {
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
  if (!text || streaming || !dashboard?.connected) return;

  streaming = true;
  canContinue = false;
  input.value = "";
  input.style.height = "auto";
  updateSendState();

  appendMessage("user", text);
  currentAssistantEl = appendMessage("assistant", "…");
  currentAssistantEl.dataset.streaming = "1";

  try {
    const channel = new Channel();
    channel.onmessage = handleChatEvent;
    await invoke("send_message", { message: text, onEvent: channel });
  } catch (e) {
    streaming = false;
    currentAssistantEl?.remove();
    appendMessage("error", String(e), "error");
    updateSendState();
  }
}

function handleChatEvent(payload) {
  const { kind, content, tool_name, is_error, citations } = payload ?? {};
  if (!kind) return;

  if (kind === "text_delta" && content) {
    if (!currentAssistantEl) {
      currentAssistantEl = appendMessage("assistant", "");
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
    streaming = false;
    if (currentAssistantEl?.dataset.streaming === "1") {
      currentAssistantEl.remove();
      currentAssistantEl = null;
    }
    appendMessage("error", content, "error");
    updateSendState();
  } else if (kind === "handled") {
    streaming = false;
    currentAssistantEl = null;
    appendMessage("assistant", content);
    updateSendState();
  } else if (kind === "done") {
    streaming = false;
    if (content && currentAssistantEl) {
      currentAssistantEl.textContent = content;
      delete currentAssistantEl.dataset.streaming;
    } else if (currentAssistantEl?.dataset.streaming === "1") {
      currentAssistantEl.remove();
      appendMessage("error", "No response received from the model.", "error");
      currentAssistantEl = null;
    }
    if (citations?.length && currentAssistantEl) {
      attachCitations(currentAssistantEl, citations);
    }
    currentAssistantEl = null;
    updateSendState();
    scheduleMemoryRefresh();
    refreshHistoryList();
    refreshContextBudget();
    if (activeConversationId) refreshBranchBar();
  }
}

function scheduleMemoryRefresh() {
  clearTimeout(memoryPollTimer);
  memoryPollTimer = setTimeout(async () => {
    await refreshDashboard();
    const drawer = $("#memory-drawer");
    if (!drawer.classList.contains("hidden")) await refreshDrawer();
  }, 4000);
}

$("#send-btn").addEventListener("click", sendMessage);
$("#stop-btn")?.addEventListener("click", async () => {
  try {
    await invoke("stop_generation");
    canContinue = true;
    updateSendState();
  } catch (e) {
    console.error(e);
  }
});

$("#continue-btn")?.addEventListener("click", async () => {
  canContinue = false;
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

// --- Memory drawer (non-blocking) ---
$("#memory-chip").addEventListener("click", openDrawer);
$("#close-drawer").addEventListener("click", closeDrawer);
$("#drawer-backdrop").addEventListener("click", closeDrawer);
$("#scope-chip")?.addEventListener("click", openScopeDrawer);
$("#close-scope-drawer")?.addEventListener("click", closeScopeDrawer);
$("#scope-drawer-backdrop")?.addEventListener("click", closeScopeDrawer);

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

async function openExternal(url) {
  if (shell?.open) await shell.open(url);
  else window.open(url, "_blank");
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

// --- Memory view ---
async function refreshMemoryView() {
  await refreshPendingList();
  await refreshQuestionsList();
  await refreshSavedList();
}

async function refreshPendingList() {
  const list = $("#pending-list");
  const empty = $("#pending-empty");
  const countEl = $("#pending-count");
  list.innerHTML = "";

  if (!dashboard?.memory_enabled) {
    empty.textContent = "Turn on memory in Settings to start saving things.";
    empty.classList.remove("hidden");
    countEl.textContent = "";
    return;
  }

  try {
    const pending = await invoke("memory_list_pending");
    countEl.textContent = pending.length ? `(${pending.length})` : "";
    if (!pending.length) {
      empty.classList.remove("hidden");
      return;
    }
    empty.classList.add("hidden");
    pending.forEach((item) => list.appendChild(renderPendingCard(item, false)));
  } catch (e) {
    empty.textContent = String(e);
    empty.classList.remove("hidden");
  }
}

function renderPendingCard(item, compact) {
  const card = document.createElement("div");
  card.className = "memory-card";
  card.dataset.id = item.id;

  const meta = document.createElement("div");
  meta.className = "meta";
  meta.textContent = item.category_label;

  const textEl = document.createElement("div");
  textEl.className = "text";
  textEl.textContent = item.text;

  const actions = document.createElement("div");
  actions.className = "actions";

  const approveBtn = btn("Approve", "primary small", () => approveMemory(item.id, card));
  const editBtn = btn("Edit", "secondary small", () => startEdit(item, card, textEl));
  const dismissBtn = btn("Not now", "ghost small", () => dismissMemory(item.id, card));

  actions.append(approveBtn, editBtn, dismissBtn);
  card.append(meta, textEl, actions);
  return card;
}

function startEdit(item, card, textEl) {
  const input = document.createElement("input");
  input.className = "edit-input";
  input.value = item.text;
  textEl.replaceWith(input);
  input.focus();

  const actions = card.querySelector(".actions");
  actions.innerHTML = "";
  actions.append(
    btn("Save", "primary small", async () => {
      try {
        await invoke("memory_update", { id: item.id, text: input.value.trim() });
        item.text = input.value.trim();
        const newText = document.createElement("div");
        newText.className = "text";
        newText.textContent = item.text;
        input.replaceWith(newText);
        restorePendingActions(item, card, newText);
        toast("Updated");
      } catch (e) {
        toast(String(e), true);
      }
    }),
    btn("Cancel", "ghost small", () => {
      const newText = document.createElement("div");
      newText.className = "text";
      newText.textContent = item.text;
      input.replaceWith(newText);
      restorePendingActions(item, card, newText);
    })
  );
}

function restorePendingActions(item, card, textEl) {
  const actions = card.querySelector(".actions");
  actions.innerHTML = "";
  actions.append(
    btn("Approve", "primary small", () => approveMemory(item.id, card)),
    btn("Edit", "secondary small", () => startEdit(item, card, textEl)),
    btn("Not now", "ghost small", () => dismissMemory(item.id, card))
  );
}

async function approveMemory(id, card) {
  try {
    await invoke("memory_approve", { id });
    card.remove();
    await onMemoryAction();
    toast("Saved to memory");
  } catch (e) {
    toast(String(e), true);
  }
}

async function dismissMemory(id, card) {
  try {
    await invoke("memory_dismiss", { id });
    card.remove();
    await onMemoryAction();
  } catch (e) {
    toast(String(e), true);
  }
}

async function onMemoryAction() {
  await refreshDashboard();
  refreshPendingEmpty();
  const drawerList = $("#drawer-list");
  if (drawerList && !$("#memory-drawer").classList.contains("hidden")) {
    if (!drawerList.querySelector(".memory-card")) {
      drawerList.innerHTML = '<p class="empty-note">All caught up!</p>';
    }
  }
}

function refreshPendingEmpty() {
  const list = $("#pending-list");
  const empty = $("#pending-empty");
  if (list && !list.children.length) empty?.classList.remove("hidden");
}

async function refreshQuestionsList() {
  const list = $("#questions-list");
  const empty = $("#questions-empty");
  list.innerHTML = "";

  if (!dashboard?.memory_enabled) {
    empty.classList.remove("hidden");
    return;
  }

  try {
    const questions = await invoke("memory_list_questions");
    if (!questions.length) {
      empty.classList.remove("hidden");
      return;
    }
    empty.classList.add("hidden");
    questions.forEach((q) => {
      const card = document.createElement("div");
      card.className = "memory-card";
      const text = document.createElement("div");
      text.className = "text";
      text.textContent = q.text;
      const opts = document.createElement("div");
      opts.className = "question-options";
      q.options.forEach((o) => {
        const ob = document.createElement("button");
        ob.type = "button";
        ob.className = "option-btn";
        ob.innerHTML = `<strong>${escapeHtml(o.label)}</strong>${o.description ? `<small>${escapeHtml(o.description)}</small>` : ""}`;
        ob.addEventListener("click", async () => {
          try {
            await invoke("memory_resolve", { question_id: q.id, option_id: o.id });
            card.remove();
            await refreshDashboard();
            refreshQuestionsEmpty();
            toast("Thanks — memory updated");
          } catch (e) {
            toast(String(e), true);
          }
        });
        opts.appendChild(ob);
      });
      card.append(text, opts);
      list.appendChild(card);
    });
  } catch {
    empty.classList.remove("hidden");
  }
}

function refreshQuestionsEmpty() {
  const list = $("#questions-list");
  if (list && !list.children.length) $("#questions-empty")?.classList.remove("hidden");
}

async function refreshSavedList() {
  const list = $("#saved-list");
  const empty = $("#saved-empty");
  list.innerHTML = "";

  if (!dashboard?.memory_enabled) {
    empty.classList.remove("hidden");
    return;
  }

  try {
    const saved = await invoke("memory_list_saved");
    if (!saved.length) {
      empty.classList.remove("hidden");
      return;
    }
    empty.classList.add("hidden");
    saved.forEach((item) => {
      const card = document.createElement("div");
      card.className = "memory-card";
      card.innerHTML = `
        <div class="meta">${escapeHtml(item.category_label)} · since ${escapeHtml(item.since)}</div>
        <div class="text">${escapeHtml(item.text)}</div>
      `;
      const actions = document.createElement("div");
      actions.className = "actions";
      actions.append(
        btn("Remove", "danger small", async () => {
          if (!confirm("Remove this memory?")) return;
          try {
            await invoke("memory_delete", { id: item.id });
            card.remove();
            await refreshDashboard();
            if (!list.children.length) empty.classList.remove("hidden");
            toast("Memory removed");
          } catch (e) {
            toast(String(e), true);
          }
        })
      );
      card.appendChild(actions);
      list.appendChild(card);
    });
  } catch (e) {
    empty.textContent = String(e);
    empty.classList.remove("hidden");
  }
}

$("#add-memory-btn").addEventListener("click", async () => {
  const text = $("#add-text").value.trim();
  const category = $("#add-category").value;
  if (!text) return;
  try {
    await invoke("memory_add", { payload: { category, text } });
    $("#add-text").value = "";
    await refreshSavedList();
    await refreshDashboard();
    toast("Memory added");
  } catch (e) {
    toast(String(e), true);
  }
});

// --- Settings ---
let savedModelId = "";

async function loadModels(preferredId) {
  const select = $("#model-select");
  const help = $("#model-help");
  if (!select) return;

  select.innerHTML = `<option value="">Loading models…</option>`;
  select.disabled = true;

  try {
    const models = await invoke("list_models", { payload: getSettingsPayload() });
    select.innerHTML = "";
    if (!models.length) {
      select.innerHTML = `<option value="">No models found</option>`;
      help.textContent = "Connect your provider, then click Refresh.";
      return;
    }
    const target = preferredId || savedModelId;
    models.forEach((m) => {
      const opt = document.createElement("option");
      opt.value = m.id;
      opt.textContent = m.name || m.id;
      if (target && m.id === target) opt.selected = true;
      select.appendChild(opt);
    });
    if (!select.value && models[0]) {
      select.value = models[0].id;
    }
    help.textContent = `${models.length} model${models.length === 1 ? "" : "s"} available`;
  } catch (e) {
    select.innerHTML = `<option value="">Could not load models</option>`;
    help.textContent = String(e);
  } finally {
    select.disabled = false;
  }
}

async function loadSettings() {
  try {
    const s = await invoke("get_settings");
    $$(`input[name="provider"][value="${s.provider}"]`).forEach((r) => (r.checked = true));
    $$(`input[name="mode"][value="${s.mode}"]`).forEach((r) => (r.checked = true));
    $("#memory-enabled").checked = s.memory_enabled;
    $("#knowledge-enabled").checked = s.knowledge_enabled;
    if ($("#conversations-enabled")) $("#conversations-enabled").checked = s.conversations_enabled ?? true;
    if ($("#conversations-encrypt")) $("#conversations-encrypt").checked = s.conversations_encrypt ?? false;
    if (s.lmstudio_url) $("#lmstudio-url").value = s.lmstudio_url;
    savedModelId = s.model || "";
    toggleProviderFields(s.provider);
    await loadModels(savedModelId);
  } catch (e) {
    console.error(e);
  }
}

function getSettingsPayload() {
  const provider = document.querySelector('input[name="provider"]:checked')?.value ?? "anthropic";
  const mode = document.querySelector('input[name="mode"]:checked')?.value ?? "chat";
  const apiKey = $("#api-key").value.trim();
  const model = $("#model-select")?.value || undefined;
  return {
    provider,
    mode,
    model,
    memory_enabled: $("#memory-enabled").checked,
    knowledge_enabled: $("#knowledge-enabled").checked,
    conversations_enabled: $("#conversations-enabled")?.checked ?? true,
    conversations_encrypt: $("#conversations-encrypt")?.checked ?? false,
    lmstudio_url: provider === "lmstudio" ? $("#lmstudio-url").value.trim() : undefined,
    api_key: provider === "anthropic" && apiKey ? apiKey : undefined,
  };
}

function toggleProviderFields(provider) {
  const isLocal = provider === "lmstudio";
  $("#field-api-key").classList.toggle("hidden", isLocal);
  $("#field-lmstudio-url").classList.toggle("hidden", !isLocal);
}

function setSaveButtonState(state, message) {
  const btn = $("#save-settings-btn");
  const status = $("#save-status");
  btn.classList.remove("saving", "saved");
  status?.classList.add("hidden");
  status?.classList.remove("error");

  if (state === "idle") {
    btn.disabled = false;
    btn.textContent = "Save settings";
  } else if (state === "saving") {
    btn.disabled = true;
    btn.classList.add("saving");
    btn.textContent = "Saving…";
  } else if (state === "saved") {
    btn.disabled = false;
    btn.classList.add("saved");
    btn.textContent = "✓ Saved";
    if (status) {
      status.textContent = message || "Settings saved successfully";
      status.classList.remove("hidden", "error");
    }
  } else if (state === "error") {
    btn.disabled = false;
    btn.textContent = "Save settings";
    if (status) {
      status.textContent = message || "Could not save settings";
      status.classList.remove("hidden");
      status.classList.add("error");
    }
  }
}

$$('input[name="provider"]').forEach((r) => {
  r.addEventListener("change", async () => {
    toggleProviderFields(r.value);
    savedModelId = "";
    await loadModels();
  });
});

$("#refresh-models-btn")?.addEventListener("click", () => loadModels());

$("#test-btn").addEventListener("click", async () => {
  const result = $("#test-result");
  result.textContent = "Testing…";
  result.className = "status-line";
  try {
    const msg = await invoke("test_connection", { payload: getSettingsPayload() });
    result.textContent = msg || "Connected successfully";
    result.className = "status-line ok";
    void loadModels();
  } catch (e) {
    result.textContent = String(e);
    result.className = "status-line err";
  }
});

$("#save-settings-btn").addEventListener("click", async () => {
  setSaveButtonState("saving");
  try {
    await invoke("save_settings", { payload: getSettingsPayload() });
    savedModelId = $("#model-select")?.value || "";
    $("#api-key").value = "";
    applyLocalDashboardAfterSave();
    setSaveButtonState("saved", "Settings saved — you're ready to chat");
    setTimeout(() => setSaveButtonState("idle"), 3000);
    void refreshDashboard();
  } catch (e) {
    setSaveButtonState("error", String(e));
    toast(String(e), true);
  }
});

// --- Knowledge view ---
async function refreshKnowledgeView() {
  const list = $("#knowledge-sources-list");
  const empty = $("#knowledge-empty");
  if (!list) return;
  list.innerHTML = "";

  if (!dashboard?.knowledge_enabled) {
    empty?.classList.remove("hidden");
    return;
  }
  empty?.classList.add("hidden");

  try {
    const sources = await invoke("knowledge_list_sources");
    if (!sources.length) {
      empty.textContent = "No sources configured in desktopmax.toml.";
      empty.classList.remove("hidden");
      return;
    }
    for (const src of sources) {
      list.appendChild(renderKnowledgeSourceCard(src));
    }
  } catch (e) {
    empty.textContent = String(e);
    empty.classList.remove("hidden");
  }
}

function renderKnowledgeSourceCard(src) {
  const card = document.createElement("div");
  card.className = "knowledge-source-card";
  const healthClass = src.health_status === "healthy" ? "ok" : src.health_status === "degraded" ? "warn" : "err";
  card.innerHTML = `
    <div class="source-head">
      <span class="health-dot ${healthClass}"></span>
      <div>
        <strong>${escapeHtml(src.display_name)}</strong>
        <div class="source-meta">${escapeHtml(src.health_message)}</div>
      </div>
      <label class="toggle-inline"><input type="checkbox" ${src.enabled ? "checked" : ""} data-source="${src.id}" class="source-toggle" /> On</label>
    </div>
  `;
  const scopeRow = document.createElement("div");
  scopeRow.className = "scope-row";
  const label = document.createElement("label");
  label.textContent = "Active project";
  const select = document.createElement("select");
  select.dataset.source = src.id;
  select.innerHTML = `<option value="">Loading…</option>`;
  scopeRow.append(label, select);
  card.appendChild(scopeRow);

  loadScopesForSelect(src.id, select, src.active_scope_id);

  const actions = document.createElement("div");
  actions.className = "source-actions";
  if (src.manage_url) {
    const link = btn("Manage pipeline →", "ghost small", () => openExternal(src.manage_url));
    actions.appendChild(link);
  }
  card.appendChild(actions);

  card.querySelector(".source-toggle")?.addEventListener("change", async (e) => {
    try {
      await invoke("knowledge_set_source_enabled", { source_id: src.id, enabled: e.target.checked });
      await refreshDashboard();
      toast("Source updated");
    } catch (err) {
      toast(String(err), true);
    }
  });

  select.addEventListener("change", async () => {
    const opt = select.selectedOptions[0];
    if (!opt?.value) return;
    try {
      await invoke("knowledge_set_scope", {
        payload: { source_id: src.id, scope_id: opt.value, scope_name: opt.textContent },
      });
      await refreshDashboard();
      toast(`Project set to ${opt.textContent}`);
    } catch (err) {
      toast(String(err), true);
    }
  });

  return card;
}

async function loadScopesForSelect(sourceId, select, activeId) {
  try {
    const scopes = await invoke("knowledge_list_scopes", { source_id: sourceId });
    select.innerHTML = `<option value="">— Select a project —</option>`;
    scopes.forEach((s) => {
      const opt = document.createElement("option");
      opt.value = s.id;
      opt.textContent = s.name;
      if (s.id === activeId) opt.selected = true;
      select.appendChild(opt);
    });
  } catch (e) {
    select.innerHTML = `<option value="">Unavailable</option>`;
  }
}

function openScopeDrawer() {
  $("#scope-drawer")?.classList.remove("hidden");
  $("#scope-drawer-backdrop")?.classList.remove("hidden");
  showView("knowledge");
}

function closeScopeDrawer() {
  $("#scope-drawer")?.classList.add("hidden");
  $("#scope-drawer-backdrop")?.classList.add("hidden");
}

// --- Helpers ---
function btn(label, cls, onClick) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = `btn ${cls}`;
  b.textContent = label;
  b.addEventListener("click", onClick);
  return b;
}

function escapeHtml(s) {
  const d = document.createElement("div");
  d.textContent = s;
  return d.innerHTML;
}

let toastTimer;
function toast(msg, isError = false) {
  const el = $("#toast");
  el.textContent = msg;
  el.style.borderColor = isError ? "var(--danger)" : "var(--border)";
  el.classList.remove("hidden");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.add("hidden"), 2800);
}

// --- History sidebar ---
function relativeTime(iso) {
  const d = new Date(iso);
  const diff = Date.now() - d.getTime();
  const mins = Math.floor(diff / 60000);
  if (mins < 1) return "just now";
  if (mins < 60) return `${mins}m ago`;
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return `${hrs}h ago`;
  const days = Math.floor(hrs / 24);
  if (days < 7) return `${days}d ago`;
  return d.toLocaleDateString();
}

async function refreshHistoryList() {
  const list = $("#history-list");
  if (!list) return;
  try {
    const includeArchived = historyFilter === "archived";
    const items = await invoke("conversation_list", { includeArchived });
    list.innerHTML = "";
    for (const c of items) {
      if (historyFilter === "pinned" && !c.pinned) continue;
      if (historyFilter === "active" && c.archived) continue;
      const li = document.createElement("li");
      li.className = "history-item" + (activeConversationId === c.id ? " active" : "");
      li.dataset.id = c.id;
      const title = c.title || "Untitled chat";
      li.innerHTML = `
        <div class="history-item-title">${escapeHtml(title)}</div>
        <div class="history-item-meta">
          ${c.pinned ? "📌" : ""}
          ${c.archived ? "📦" : ""}
          <span>${relativeTime(c.updated_at)}</span>
        </div>
        ${c.tags?.length ? `<div class="history-item-tags">${c.tags.map((t) => `<span class="tag-chip">${escapeHtml(t)}</span>`).join("")}</div>` : ""}
        <div class="history-item-actions">
          <button type="button" data-action="pin">${c.pinned ? "Unpin" : "Pin"}</button>
          <button type="button" data-action="archive">${c.archived ? "Unarchive" : "Archive"}</button>
          <button type="button" data-action="tag">Tag</button>
        </div>
      `;
      li.querySelector(".history-item-title")?.addEventListener("click", () => loadConversation(c.id));
      li.querySelector(".history-item-meta")?.addEventListener("click", () => loadConversation(c.id));
      li.querySelector('[data-action="pin"]')?.addEventListener("click", async (e) => {
        e.stopPropagation();
        try {
          await invoke("conversation_update_meta", { payload: { id: c.id, pinned: !c.pinned } });
          await refreshHistoryList();
        } catch (err) {
          toast(String(err), true);
        }
      });
      li.querySelector('[data-action="archive"]')?.addEventListener("click", async (e) => {
        e.stopPropagation();
        try {
          await invoke("conversation_update_meta", { payload: { id: c.id, archived: !c.archived } });
          await refreshHistoryList();
        } catch (err) {
          toast(String(err), true);
        }
      });
      li.querySelector('[data-action="tag"]')?.addEventListener("click", async (e) => {
        e.stopPropagation();
        const tag = prompt("Add tag:");
        if (!tag?.trim()) return;
        try {
          await invoke("conversation_add_tag", { conversation_id: c.id, tag: tag.trim() });
          await refreshHistoryList();
        } catch (err) {
          toast(String(err), true);
        }
      });
      list.appendChild(li);
    }
  } catch (e) {
    console.error("history list", e);
  }
}

async function refreshBranchBar() {
  const bar = $("#branch-bar");
  if (!bar || !activeConversationId) {
    bar?.classList.add("hidden");
    return;
  }
  try {
    const forks = await invoke("conversation_branches", { conversation_id: activeConversationId });
    if (!forks?.length) {
      bar.classList.add("hidden");
      bar.innerHTML = "";
      return;
    }
    bar.classList.remove("hidden");
    bar.innerHTML = "";
    for (const fork of forks) {
      const group = document.createElement("div");
      group.className = "branch-group";
      const label = document.createElement("div");
      label.className = "branch-group-label";
      label.textContent = `${fork.role} fork`;
      group.appendChild(label);
      const options = document.createElement("div");
      options.className = "branch-options";
      for (const sib of fork.siblings) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "branch-option" + (sib.is_active ? " active" : "");
        btn.textContent = sib.preview || "(empty)";
        btn.title = sib.preview || "";
        btn.addEventListener("click", async () => {
          if (sib.is_active) return;
          try {
            const data = await invoke("conversation_set_active_branch", { message_id: sib.message_id });
            renderConversationMessages(data.messages);
            refreshBranchBar();
            refreshContextBudget();
          } catch (err) {
            toast(String(err), true);
          }
        });
        options.appendChild(btn);
      }
      group.appendChild(options);
      bar.appendChild(group);
    }
  } catch (e) {
    bar.classList.add("hidden");
    console.error("branch bar", e);
  }
}

async function loadConversation(id) {
  try {
    const data = await invoke("conversation_switch", { id });
    activeConversationId = data.conversation.id;
    canContinue = false;
    activePromptVersionId = data.conversation.system_prompt_version_id || null;
    if (activePromptVersionId) {
      try {
        const pv = await invoke("prompt_get_version", { version_id: activePromptVersionId });
        activePromptTitle = pv.prompt.title;
      } catch {
        activePromptTitle = "Custom prompt";
      }
    } else {
      activePromptTitle = null;
    }
    updatePromptChip();
    renderConversationMessages(data.messages);
    refreshHistoryList();
    refreshContextBudget();
    refreshBranchBar();
  } catch (e) {
    toast(String(e), true);
  }
}

function renderConversationMessages(messages) {
  const container = $("#messages");
  container.innerHTML = "";
  if (!messages.length) {
    container.innerHTML = `<div class="welcome" id="welcome"><h2>Empty conversation</h2><p>Send a message to continue.</p></div>`;
    return;
  }
  for (const m of messages) {
    appendMessage(m.role, m.content);
  }
}

$("#new-chat-btn")?.addEventListener("click", async () => {
  try {
    const data = await invoke("conversation_create", { payload: { title: null, mode: null } });
    activeConversationId = data.id;
    $("#messages").innerHTML = `<div class="welcome" id="welcome"><h2>Welcome back</h2><p>Start a new conversation.</p></div>`;
    refreshHistoryList();
  } catch (e) {
    toast(String(e), true);
  }
});

$$(".filter-chip").forEach((btn) => {
  btn.addEventListener("click", () => {
    historyFilter = btn.dataset.filter;
    $$(".filter-chip").forEach((b) => b.classList.toggle("active", b === btn));
    refreshHistoryList();
  });
});

let searchTimer = null;
$("#history-search")?.addEventListener("input", (e) => {
  clearTimeout(searchTimer);
  const q = e.target.value.trim();
  if (!q) {
    refreshHistoryList();
    return;
  }
  searchTimer = setTimeout(async () => {
    const semantic = $("#semantic-search-toggle")?.checked;
    try {
      const hits = await invoke(semantic ? "conversation_semantic_search" : "conversation_search", {
        query: q,
        limit: 30,
      });
      const list = $("#history-list");
      list.innerHTML = "";
      for (const h of hits) {
        const li = document.createElement("li");
        li.className = "history-item";
        li.innerHTML = `
          <div class="history-item-title">${escapeHtml(h.snippet)}</div>
          <div class="history-item-meta"><span>${h.role}</span></div>
        `;
        li.addEventListener("click", () => loadConversation(h.conversation_id));
        list.appendChild(li);
      }
    } catch (err) {
      console.error(err);
    }
  }, 300);
});

// --- Context budget ---
const BUDGET_COLORS = {
  "System prompt": "system",
  Memory: "memory",
  Knowledge: "knowledge",
  History: "history",
};

async function refreshContextBudget() {
  const wrap = $("#context-budget");
  const bar = $("#budget-bar");
  const label = $("#budget-label");
  if (!wrap || !bar) return;
  try {
    const budget = await invoke("get_context_budget");
    if (!budget?.segments?.length) {
      wrap.classList.add("hidden");
      return;
    }
    wrap.classList.remove("hidden");
    bar.innerHTML = "";
    for (const seg of budget.segments) {
      if (seg.tokens === 0) continue;
      const pct = (seg.tokens / budget.model_context_limit) * 100;
      const el = document.createElement("div");
      el.className = `budget-segment ${BUDGET_COLORS[seg.label] || "history"}`;
      el.style.width = `${Math.max(pct, 0.5)}%`;
      el.title = `${seg.label}: ~${seg.tokens.toLocaleString()} tokens`;
      bar.appendChild(el);
    }
    const pct = budget.percent_used.toFixed(1);
    label.textContent = `~${budget.total_tokens.toLocaleString()} / ${budget.model_context_limit.toLocaleString()} tokens (${pct}%)`;
    label.classList.toggle("warn", budget.percent_used > 90);
  } catch (e) {
    wrap.classList.add("hidden");
  }
}

// --- Export ---
$("#export-btn")?.addEventListener("click", () => {
  $("#export-dropdown")?.classList.toggle("hidden");
});

$$("#export-dropdown button").forEach((btn) => {
  btn.addEventListener("click", async () => {
    $("#export-dropdown")?.classList.add("hidden");
    if (!activeConversationId) {
      toast("No conversation to export");
      return;
    }
    try {
      const text = await invoke("conversation_export", {
        id: activeConversationId,
        format: btn.dataset.format,
      });
      await navigator.clipboard.writeText(text);
      toast(`Copied ${btn.dataset.format} to clipboard`);
    } catch (e) {
      toast(String(e), true);
    }
  });
});

document.addEventListener("click", (e) => {
  if (!e.target.closest(".export-menu-wrap")) {
    $("#export-dropdown")?.classList.add("hidden");
  }
});

// --- Prompt library (Cmd/Ctrl-K) ---
function openPromptSwitcher() {
  $("#prompt-switcher")?.classList.remove("hidden");
  $("#prompt-switcher-backdrop")?.classList.remove("hidden");
  $("#prompt-search-input")?.focus();
  refreshPromptSwitcherList();
}

function closePromptSwitcher() {
  $("#prompt-switcher")?.classList.add("hidden");
  $("#prompt-switcher-backdrop")?.classList.add("hidden");
}

function openPromptEditor() {
  $("#prompt-editor")?.classList.remove("hidden");
  $("#prompt-editor-backdrop")?.classList.remove("hidden");
}

function closePromptEditor() {
  $("#prompt-editor")?.classList.add("hidden");
  $("#prompt-editor-backdrop")?.classList.add("hidden");
  $("#prompt-diff-view")?.classList.add("hidden");
}

function updatePromptChip() {
  const chip = $("#prompt-chip");
  const text = $("#prompt-chip-text");
  if (!chip || !text) return;
  if (activePromptTitle) {
    chip.classList.remove("hidden");
    text.textContent = `📝 ${activePromptTitle}`;
  } else {
    chip.classList.add("hidden");
  }
}

async function refreshPromptSwitcherList(query = "") {
  const list = $("#prompt-switcher-list");
  if (!list) return;
  try {
    const items = query.trim()
      ? await invoke("prompt_search", { query: query.trim(), limit: 40 })
      : await invoke("prompt_list", { includeArchived: false });
    list.innerHTML = "";
    for (const p of items) {
      const li = document.createElement("li");
      li.className = "prompt-list-item";
      const title = p.title || p.slug;
      const slug = p.slug || "";
      const snippet = p.snippet || slug;
      li.innerHTML = `
        <div class="title">${escapeHtml(title)}</div>
        <div class="meta">${escapeHtml(slug)}${p.is_vendored ? " · vendored" : ""}${p.tags?.length ? ` · ${p.tags.map((t) => escapeHtml(t)).join(", ")}` : ""}</div>
        ${query ? `<div class="meta">${escapeHtml(snippet)}</div>` : ""}
      `;
      li.addEventListener("click", () => selectPrompt(p.prompt_id || p.id));
      list.appendChild(li);
    }
  } catch (e) {
    list.innerHTML = `<li class="prompt-list-item"><div class="meta">${escapeHtml(String(e))}</div></li>`;
  }
}

async function selectPrompt(promptId) {
  try {
    const data = await invoke("prompt_get", { id: promptId });
    editorPromptId = data.prompt.id;
    editorVersionId = data.version.id;
    await openPromptEditorFor(data);
    closePromptSwitcher();
  } catch (e) {
    toast(String(e), true);
  }
}

function renderVariablePanel(variables) {
  const panel = $("#prompt-variable-panel");
  if (!panel) return {};
  panel.innerHTML = "";
  if (!variables?.length) {
    panel.classList.add("hidden");
    return {};
  }
  panel.classList.remove("hidden");
  const inputs = {};
  for (const v of variables) {
    const wrap = document.createElement("div");
    const label = document.createElement("label");
    label.textContent = v.name;
    wrap.appendChild(label);
    if (v.type === "enum") {
      const sel = document.createElement("select");
      for (const opt of v.options || []) {
        const o = document.createElement("option");
        o.value = opt;
        o.textContent = opt;
        if (opt === v.default) o.selected = true;
        sel.appendChild(o);
      }
      wrap.appendChild(sel);
      inputs[v.name] = sel;
    } else {
      const inp = document.createElement("input");
      inp.type = "text";
      inp.value = v.default || "";
      wrap.appendChild(inp);
      inputs[v.name] = inp;
    }
    panel.appendChild(wrap);
  }
  return inputs;
}

function collectVariableValues(inputs) {
  const values = {};
  for (const [name, el] of Object.entries(inputs)) {
    values[name] = el.value;
  }
  return values;
}

async function openPromptEditorFor(data) {
  $("#prompt-editor-title").textContent = data.prompt.title;
  $("#prompt-editor-body").value = data.version.body;
  $("#prompt-fork-btn").classList.toggle("hidden", !data.prompt.is_vendored);
  renderVariablePanel(data.version.variables);
  editorVersions = await invoke("prompt_version_list", { prompt_id: data.prompt.id });
  const vlist = $("#prompt-version-list");
  if (vlist) {
    vlist.innerHTML = "<strong>Versions:</strong> ";
    for (const v of editorVersions) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.textContent = `v${v.version}${v.id === data.version.id ? " (current)" : ""}`;
      btn.addEventListener("click", async () => {
        editorVersionId = v.id;
        $("#prompt-editor-body").value = v.body;
        renderVariablePanel(v.variables);
      });
      vlist.appendChild(btn);
    }
  }
  openPromptEditor();
}

async function applyPromptToChat(versionId, variableValues = {}) {
  if (!activeConversationId) {
    toast("Start or select a conversation first", true);
    return;
  }
  try {
    await invoke("conversation_set_system_prompt", {
      payload: {
        conversation_id: activeConversationId,
        version_id: versionId,
        variable_values: Object.keys(variableValues).length ? variableValues : null,
      },
    });
    activePromptVersionId = versionId;
    activePromptTitle = $("#prompt-editor-title")?.textContent || "Custom prompt";
    updatePromptChip();
    refreshContextBudget();
    toast("System prompt applied");
    closePromptEditor();
  } catch (e) {
    toast(String(e), true);
  }
}

async function clearConversationPrompt() {
  if (!activeConversationId) return;
  try {
    await invoke("conversation_set_system_prompt", {
      payload: { conversation_id: activeConversationId, version_id: null },
    });
    activePromptVersionId = null;
    activePromptTitle = null;
    updatePromptChip();
    refreshContextBudget();
    toast("Using default mode prompt");
    closePromptSwitcher();
  } catch (e) {
    toast(String(e), true);
  }
}

$("#prompt-chip")?.addEventListener("click", openPromptSwitcher);
$("#close-prompt-switcher")?.addEventListener("click", closePromptSwitcher);
$("#prompt-switcher-backdrop")?.addEventListener("click", closePromptSwitcher);
$("#close-prompt-editor")?.addEventListener("click", closePromptEditor);
$("#prompt-editor-backdrop")?.addEventListener("click", closePromptEditor);
$("#prompt-clear-btn")?.addEventListener("click", clearConversationPrompt);

$("#prompt-search-input")?.addEventListener("input", (e) => {
  clearTimeout(window._promptSearchTimer);
  window._promptSearchTimer = setTimeout(() => refreshPromptSwitcherList(e.target.value), 200);
});

$("#prompt-apply-btn")?.addEventListener("click", async () => {
  const values = {};
  $("#prompt-variable-panel")?.querySelectorAll("label").forEach((label) => {
    const field = label.nextElementSibling;
    if (field) values[label.textContent] = field.value;
  });
  await applyPromptToChat(editorVersionId, values);
});

$("#prompt-save-version-btn")?.addEventListener("click", async () => {
  if (!editorPromptId) return;
  try {
    const body = $("#prompt-editor-body").value;
    const current = await invoke("prompt_get", { id: editorPromptId });
    const version = await invoke("prompt_version_create", {
      payload: {
        prompt_id: editorPromptId,
        body,
        variables: current.version.variables,
        parent_version_id: editorVersionId,
        note: "Edited in DesktopMax",
      },
    });
    editorVersionId = version.id;
    toast(`Saved version ${version.version}`);
    await openPromptEditorFor(await invoke("prompt_get", { id: editorPromptId }));
  } catch (e) {
    toast(String(e), true);
  }
});

$("#prompt-fork-btn")?.addEventListener("click", async () => {
  if (!editorPromptId) return;
  try {
    const forked = await invoke("prompt_fork", { id: editorPromptId });
    editorPromptId = forked.prompt.id;
    editorVersionId = forked.version.id;
    await openPromptEditorFor(forked);
    toast("Fork created — you can edit and save");
  } catch (e) {
    toast(String(e), true);
  }
});

$("#prompt-rollback-btn")?.addEventListener("click", async () => {
  if (!editorPromptId || editorVersions.length < 2) {
    toast("No prior version to rollback to", true);
    return;
  }
  const prior = editorVersions.find((v) => v.id !== editorVersionId) || editorVersions[1];
  try {
    await invoke("prompt_set_current_version", {
      prompt_id: editorPromptId,
      version_id: prior.id,
    });
    toast(`Rolled back to v${prior.version}`);
    await openPromptEditorFor(await invoke("prompt_get", { id: editorPromptId }));
  } catch (e) {
    toast(String(e), true);
  }
});

$("#prompt-diff-btn")?.addEventListener("click", async () => {
  if (editorVersions.length < 2) {
    toast("Need at least two versions to diff", true);
    return;
  }
  const other = editorVersions.find((v) => v.id !== editorVersionId) || editorVersions[1];
  try {
    const lines = await invoke("prompt_diff", {
      from_version_id: other.id,
      to_version_id: editorVersionId,
    });
    const view = $("#prompt-diff-view");
    view.classList.remove("hidden");
    view.innerHTML = lines
      .map((l) => {
        const cls = l.kind === "added" ? "added" : l.kind === "removed" ? "removed" : "";
        const prefix = l.kind === "added" ? "+ " : l.kind === "removed" ? "- " : "  ";
        return `<div class="${cls}">${escapeHtml(prefix + l.text)}</div>`;
      })
      .join("");
  } catch (e) {
    toast(String(e), true);
  }
});

document.addEventListener("keydown", (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
    e.preventDefault();
    const chatView = $("#view-chat");
    if (chatView?.classList.contains("active")) openPromptSwitcher();
  }
  if (e.key === "Escape") {
    closePromptSwitcher();
    closePromptEditor();
  }
});

// --- Init ---
(async () => {
  try {
    await listen("memory-queue-updated", async () => {
      await refreshDashboard();
      scheduleMemoryRefresh();
    });
  } catch (e) {
    console.error("Failed to register memory listener", e);
  }
  refreshDashboard().then(async () => {
    if (activeConversationId) {
      try {
        await loadConversation(activeConversationId);
      } catch (e) {
        console.error("load active conversation", e);
      }
    }
  });
  loadSettings();
  refreshHistoryList();
  updateSendState();
})();
