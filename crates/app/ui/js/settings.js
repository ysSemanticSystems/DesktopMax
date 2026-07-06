import { invoke } from "./tauri.js";
import { $, $$ } from "./tauri.js";
import { getSavedModelId, setSavedModelId } from "./state.js";
import { toast } from "./utils.js";
import { applyLocalDashboardAfterSave, refreshDashboard } from "./main.js";
import { refreshFeedbackAnalytics } from "./feedback.js";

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
    const target = preferredId || getSavedModelId();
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

export async function loadSettings() {
  try {
    const s = await invoke("get_settings");
    $$(`input[name="provider"][value="${s.provider}"]`).forEach((r) => (r.checked = true));
    $$(`input[name="mode"][value="${s.mode}"]`).forEach((r) => (r.checked = true));
    $("#memory-enabled").checked = s.memory_enabled;
    $("#knowledge-enabled").checked = s.knowledge_enabled;
    if ($("#conversations-enabled")) $("#conversations-enabled").checked = s.conversations_enabled ?? true;
    if ($("#conversations-encrypt")) $("#conversations-encrypt").checked = s.conversations_encrypt ?? false;
    if (s.lmstudio_url) $("#lmstudio-url").value = s.lmstudio_url;
    setSavedModelId(s.model || "");
    toggleProviderFields(s.provider);
    await loadModels(getSavedModelId());
  } catch (e) {
    console.error(e);
  }
}

export function getSettingsPayload() {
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

export function initSettings() {
  $$('input[name="provider"]').forEach((r) => {
    r.addEventListener("change", async () => {
      toggleProviderFields(r.value);
      setSavedModelId("");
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
      setSavedModelId($("#model-select")?.value || "");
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

  $("#refresh-feedback-analytics")?.addEventListener("click", () => refreshFeedbackAnalytics());
  refreshFeedbackAnalytics();
}
