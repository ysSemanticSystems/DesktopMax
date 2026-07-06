import { invoke } from "./tauri.js";
import { $, $$ } from "./tauri.js";
import {
  getActiveConversationId,
  setActiveConversationId,
  getHistoryFilter,
  setHistoryFilter,
  setCanContinue,
  setActivePromptVersionId,
  setActivePromptTitle,
} from "./state.js";
import { escapeHtml, toast } from "./utils.js";
import { appendMessage } from "./chat.js";
import { refreshContextBudget } from "./context-budget.js";
import { updatePromptChip } from "./prompts.js";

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

export async function refreshHistoryList() {
  const list = $("#history-list");
  if (!list) return;
  const activeConversationId = getActiveConversationId();
  const historyFilter = getHistoryFilter();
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

export async function refreshBranchBar() {
  const bar = $("#branch-bar");
  const activeConversationId = getActiveConversationId();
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

export async function loadConversation(id) {
  try {
    const data = await invoke("conversation_switch", { id });
    setActiveConversationId(data.conversation.id);
    setCanContinue(false);
    setActivePromptVersionId(data.conversation.system_prompt_version_id || null);
    if (data.conversation.system_prompt_version_id) {
      try {
        const pv = await invoke("prompt_get_version", { version_id: data.conversation.system_prompt_version_id });
        setActivePromptTitle(pv.prompt.title);
      } catch {
        setActivePromptTitle("Custom prompt");
      }
    } else {
      setActivePromptTitle(null);
    }
    updatePromptChip();
    renderConversationMessages(data.messages);
    refreshHistoryList();
    refreshContextBudget();
    refreshBranchBar();
    const { initConversationRating } = await import("./feedback.js");
    await initConversationRating(data.conversation.id);
  } catch (e) {
    toast(String(e), true);
  }
}

export function renderConversationMessages(messages) {
  const container = $("#messages");
  container.innerHTML = "";
  if (!messages.length) {
    container.innerHTML = `<div class="welcome" id="welcome"><h2>Empty conversation</h2><p>Send a message to continue.</p></div>`;
    return;
  }
  for (const m of messages) {
    appendMessage(m.role, m.content, "", m.id);
  }
}

let searchTimer = null;

export function initHistory() {
  $("#new-chat-btn")?.addEventListener("click", async () => {
    try {
      const data = await invoke("conversation_create", { payload: { title: null, mode: null } });
      setActiveConversationId(data.id);
      $("#messages").innerHTML = `<div class="welcome" id="welcome"><h2>Welcome back</h2><p>Start a new conversation.</p></div>`;
      refreshHistoryList();
    } catch (e) {
      toast(String(e), true);
    }
  });

  $$(".filter-chip").forEach((btn) => {
    btn.addEventListener("click", () => {
      setHistoryFilter(btn.dataset.filter);
      $$(".filter-chip").forEach((b) => b.classList.toggle("active", b === btn));
      refreshHistoryList();
    });
  });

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

  $("#export-btn")?.addEventListener("click", () => {
    $("#export-dropdown")?.classList.toggle("hidden");
  });

  $$("#export-dropdown button").forEach((btn) => {
    btn.addEventListener("click", async () => {
      $("#export-dropdown")?.classList.add("hidden");
      const activeConversationId = getActiveConversationId();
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
}
