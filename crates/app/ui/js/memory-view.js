import { invoke } from "./tauri.js";
import { $ } from "./tauri.js";
import { getDashboard } from "./state.js";
import { btn, escapeHtml, toast } from "./utils.js";
import { refreshDashboard } from "./main.js";

export async function refreshMemoryView() {
  await refreshPendingList();
  await refreshQuestionsList();
  await refreshSavedList();
}

export async function refreshPendingList() {
  const list = $("#pending-list");
  const empty = $("#pending-empty");
  const countEl = $("#pending-count");
  list.innerHTML = "";

  const dashboard = getDashboard();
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

export function renderPendingCard(item, compact) {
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

  const dashboard = getDashboard();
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

  const dashboard = getDashboard();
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

export function initMemoryView() {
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
}
