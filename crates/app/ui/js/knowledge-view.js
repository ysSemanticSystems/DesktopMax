import { invoke } from "./tauri.js";
import { $ } from "./tauri.js";
import { getDashboard } from "./state.js";
import { btn, escapeHtml, toast } from "./utils.js";
import { refreshDashboard, showView } from "./main.js";
import { openExternal } from "./utils.js";

export async function refreshKnowledgeView() {
  const list = $("#knowledge-sources-list");
  const empty = $("#knowledge-empty");
  if (!list) return;
  list.innerHTML = "";

  const dashboard = getDashboard();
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

export function openScopeDrawer() {
  $("#scope-drawer")?.classList.remove("hidden");
  $("#scope-drawer-backdrop")?.classList.remove("hidden");
  showView("knowledge");
}

export function closeScopeDrawer() {
  $("#scope-drawer")?.classList.add("hidden");
  $("#scope-drawer-backdrop")?.classList.add("hidden");
}

export function initKnowledgeView() {
  $("#close-scope-drawer")?.addEventListener("click", closeScopeDrawer);
  $("#scope-drawer-backdrop")?.addEventListener("click", closeScopeDrawer);
}
