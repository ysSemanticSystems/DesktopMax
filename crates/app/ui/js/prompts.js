import { invoke } from "./tauri.js";
import { $ } from "./tauri.js";
import {
  getActiveConversationId,
  setActivePromptVersionId,
  getActivePromptTitle,
  setActivePromptTitle,
  getEditorPromptId,
  setEditorPromptId,
  getEditorVersionId,
  setEditorVersionId,
  getEditorVersions,
  setEditorVersions,
} from "./state.js";
import { escapeHtml, toast } from "./utils.js";
import { refreshContextBudget } from "./context-budget.js";

/** When set, picking a prompt from the switcher applies it and runs this callback (regenerate flow). */
let promptSelectCallback = null;

export function openPromptSwitcherWithCallback(callback) {
  promptSelectCallback = callback;
  openPromptSwitcher();
}

function openPromptSwitcher() {
  $("#prompt-switcher")?.classList.remove("hidden");
  $("#prompt-switcher-backdrop")?.classList.remove("hidden");
  $("#prompt-search-input")?.focus();
  refreshPromptSwitcherList();
}

function closePromptSwitcher() {
  promptSelectCallback = null;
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

export function updatePromptChip() {
  const chip = $("#prompt-chip");
  const text = $("#prompt-chip-text");
  const activePromptTitle = getActivePromptTitle();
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
      li.addEventListener("click", async () => {
        const id = p.prompt_id || p.id;
        if (promptSelectCallback) {
          const cb = promptSelectCallback;
          promptSelectCallback = null;
          closePromptSwitcher();
          try {
            await applyPromptQuick(id);
            await cb();
          } catch (e) {
            toast(String(e), true);
          }
        } else {
          selectPrompt(id);
        }
      });
      list.appendChild(li);
    }
  } catch (e) {
    list.innerHTML = `<li class="prompt-list-item"><div class="meta">${escapeHtml(String(e))}</div></li>`;
  }
}

async function applyPromptQuick(promptId) {
  const activeConversationId = getActiveConversationId();
  if (!activeConversationId) {
    throw new Error("Start or select a conversation first");
  }
  const data = await invoke("prompt_get", { id: promptId });
  await invoke("conversation_set_system_prompt", {
    payload: {
      conversation_id: activeConversationId,
      version_id: data.version.id,
      variable_values: null,
    },
  });
  setActivePromptVersionId(data.version.id);
  setActivePromptTitle(data.prompt.title || data.prompt.slug);
  updatePromptChip();
  refreshContextBudget();
}

async function selectPrompt(promptId) {
  try {
    const data = await invoke("prompt_get", { id: promptId });
    setEditorPromptId(data.prompt.id);
    setEditorVersionId(data.version.id);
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

async function openPromptEditorFor(data) {
  $("#prompt-editor-title").textContent = data.prompt.title;
  $("#prompt-editor-body").value = data.version.body;
  $("#prompt-fork-btn").classList.toggle("hidden", !data.prompt.is_vendored);
  renderVariablePanel(data.version.variables);
  setEditorVersions(await invoke("prompt_version_list", { prompt_id: data.prompt.id }));
  const editorVersions = getEditorVersions();
  const vlist = $("#prompt-version-list");
  if (vlist) {
    vlist.innerHTML = "<strong>Versions:</strong> ";
    for (const v of editorVersions) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.textContent = `v${v.version}${v.id === data.version.id ? " (current)" : ""}`;
      btn.addEventListener("click", async () => {
        setEditorVersionId(v.id);
        $("#prompt-editor-body").value = v.body;
        renderVariablePanel(v.variables);
      });
      vlist.appendChild(btn);
    }
  }
  openPromptEditor();
}

async function applyPromptToChat(versionId, variableValues = {}) {
  const activeConversationId = getActiveConversationId();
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
    setActivePromptVersionId(versionId);
    setActivePromptTitle($("#prompt-editor-title")?.textContent || "Custom prompt");
    updatePromptChip();
    refreshContextBudget();
    toast("System prompt applied");
    closePromptEditor();
  } catch (e) {
    toast(String(e), true);
  }
}

async function clearConversationPrompt() {
  const activeConversationId = getActiveConversationId();
  if (!activeConversationId) return;
  try {
    await invoke("conversation_set_system_prompt", {
      payload: { conversation_id: activeConversationId, version_id: null },
    });
    setActivePromptVersionId(null);
    setActivePromptTitle(null);
    updatePromptChip();
    refreshContextBudget();
    toast("Using default mode prompt");
    closePromptSwitcher();
  } catch (e) {
    toast(String(e), true);
  }
}

export function initPrompts() {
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
    await applyPromptToChat(getEditorVersionId(), values);
  });

  $("#prompt-save-version-btn")?.addEventListener("click", async () => {
    const editorPromptId = getEditorPromptId();
    if (!editorPromptId) return;
    try {
      const body = $("#prompt-editor-body").value;
      const current = await invoke("prompt_get", { id: editorPromptId });
      const version = await invoke("prompt_version_create", {
        payload: {
          prompt_id: editorPromptId,
          body,
          variables: current.version.variables,
          parent_version_id: getEditorVersionId(),
          note: "Edited in DesktopMax",
        },
      });
      setEditorVersionId(version.id);
      toast(`Saved version ${version.version}`);
      await openPromptEditorFor(await invoke("prompt_get", { id: editorPromptId }));
    } catch (e) {
      toast(String(e), true);
    }
  });

  $("#prompt-fork-btn")?.addEventListener("click", async () => {
    const editorPromptId = getEditorPromptId();
    if (!editorPromptId) return;
    try {
      const forked = await invoke("prompt_fork", { id: editorPromptId });
      setEditorPromptId(forked.prompt.id);
      setEditorVersionId(forked.version.id);
      await openPromptEditorFor(forked);
      toast("Fork created — you can edit and save");
    } catch (e) {
      toast(String(e), true);
    }
  });

  $("#prompt-rollback-btn")?.addEventListener("click", async () => {
    const editorPromptId = getEditorPromptId();
    const editorVersions = getEditorVersions();
    if (!editorPromptId || editorVersions.length < 2) {
      toast("No prior version to rollback to", true);
      return;
    }
    const prior = editorVersions.find((v) => v.id !== getEditorVersionId()) || editorVersions[1];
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
    const editorVersions = getEditorVersions();
    if (editorVersions.length < 2) {
      toast("Need at least two versions to diff", true);
      return;
    }
    const other = editorVersions.find((v) => v.id !== getEditorVersionId()) || editorVersions[1];
    try {
      const lines = await invoke("prompt_diff", {
        from_version_id: other.id,
        to_version_id: getEditorVersionId(),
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
}
