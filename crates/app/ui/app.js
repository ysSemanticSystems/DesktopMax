const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const shell = window.__TAURI__.plugin?.shell;

const $ = (sel) => document.querySelector(sel);
const $$ = (sel) => document.querySelectorAll(sel);

let dashboard = null;
let streaming = false;
let currentAssistantEl = null;
let memoryPollTimer = null;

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
  if (name === "chat") updateChatHeader();
}

// --- Dashboard & connection ---
async function refreshDashboard() {
  try {
    dashboard = await invoke("get_dashboard");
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
  input.value = "";
  input.style.height = "auto";
  updateSendState();

  appendMessage("user", text);
  currentAssistantEl = appendMessage("assistant", "…");
  currentAssistantEl.dataset.streaming = "1";

  try {
    await invoke("send_message", { message: text });
  } catch (e) {
    streaming = false;
    currentAssistantEl?.remove();
    appendMessage("error", String(e), "error");
    updateSendState();
  }
}

function handleChatEvent(ev) {
  const { kind, content, tool_name, is_error } = ev.payload;

  if (kind === "text_delta") {
    if (currentAssistantEl?.dataset.streaming === "1") {
      currentAssistantEl.textContent = "";
      delete currentAssistantEl.dataset.streaming;
    }
    currentAssistantEl.textContent += content;
    currentAssistantEl.scrollIntoView({ behavior: "smooth", block: "end" });
  } else if (kind === "turn_complete" && content) {
    if (currentAssistantEl) currentAssistantEl.textContent = content;
  } else if (kind === "tool_use") {
    appendMessage("tool", `Using ${tool_name}…`, "tool");
  } else if (kind === "tool_result") {
    const prefix = is_error ? "Tool error" : "Tool result";
    appendMessage("tool", `${prefix} (${tool_name}): ${content.slice(0, 200)}${content.length > 200 ? "…" : ""}`, "tool");
  } else if (kind === "error") {
    if (currentAssistantEl) currentAssistantEl.remove();
    appendMessage("error", content, "error");
  } else if (kind === "handled") {
    streaming = false;
    currentAssistantEl = null;
    appendMessage("assistant", content);
    updateSendState();
  } else if (kind === "done") {
    streaming = false;
    if (ev.payload.citations?.length) {
      attachCitations(currentAssistantEl, ev.payload.citations);
    }
    currentAssistantEl = null;
    updateSendState();
    scheduleMemoryRefresh();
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
async function loadSettings() {
  try {
    const s = await invoke("get_settings");
    $$(`input[name="provider"][value="${s.provider}"]`).forEach((r) => (r.checked = true));
    $$(`input[name="mode"][value="${s.mode}"]`).forEach((r) => (r.checked = true));
    $("#memory-enabled").checked = s.memory_enabled;
    $("#knowledge-enabled").checked = s.knowledge_enabled;
    if (s.lmstudio_url) $("#lmstudio-url").value = s.lmstudio_url;
    toggleProviderFields(s.provider);
  } catch (e) {
    console.error(e);
  }
}

function toggleProviderFields(provider) {
  const isLocal = provider === "lmstudio";
  $("#field-api-key").classList.toggle("hidden", isLocal);
  $("#field-lmstudio-url").classList.toggle("hidden", !isLocal);
  $("#field-api-key label").textContent = isLocal ? "API key (if required)" : "API key";
}

$$('input[name="provider"]').forEach((r) => {
  r.addEventListener("change", () => toggleProviderFields(r.value));
});

$("#test-btn").addEventListener("click", async () => {
  const result = $("#test-result");
  result.textContent = "Testing…";
  result.className = "status-line";
  try {
    const msg = await invoke("test_connection");
    result.textContent = msg || "Connected successfully";
    result.className = "status-line ok";
  } catch (e) {
    result.textContent = String(e);
    result.className = "status-line err";
  }
});

$("#save-settings-btn").addEventListener("click", async () => {
  const provider = document.querySelector('input[name="provider"]:checked')?.value ?? "anthropic";
  const mode = document.querySelector('input[name="mode"]:checked')?.value ?? "chat";
  const apiKey = $("#api-key").value.trim();
  const payload = {
    provider,
    mode,
    memory_enabled: $("#memory-enabled").checked,
    knowledge_enabled: $("#knowledge-enabled").checked,
    lmstudio_url: provider === "lmstudio" ? $("#lmstudio-url").value.trim() : undefined,
    api_key: apiKey || undefined,
  };
  try {
    await invoke("save_settings", { payload });
    $("#api-key").value = "";
    await refreshDashboard();
    toast("Settings saved");
  } catch (e) {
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

// --- Init ---
listen("chat-event", handleChatEvent);
listen("memory-queue-updated", async () => {
  await refreshDashboard();
  scheduleMemoryRefresh();
});

refreshDashboard();
loadSettings();
updateSendState();
