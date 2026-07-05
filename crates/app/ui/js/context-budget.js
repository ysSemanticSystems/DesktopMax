import { invoke } from "./tauri.js";
import { $ } from "./tauri.js";

const BUDGET_COLORS = {
  "System prompt": "system",
  Memory: "memory",
  Knowledge: "knowledge",
  History: "history",
};

export async function refreshContextBudget() {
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
      const prefix = seg.is_estimate === false ? "" : "~";
      const el = document.createElement("div");
      el.className = `budget-segment ${BUDGET_COLORS[seg.label] || "history"}`;
      el.style.width = `${Math.max(pct, 0.5)}%`;
      el.title = `${seg.label}: ${prefix}${seg.tokens.toLocaleString()} tokens${seg.is_estimate === false ? " (measured)" : " (estimated)"}`;
      bar.appendChild(el);
    }
    const anyEstimate = budget.segments.some((s) => s.is_estimate !== false);
    const totalPrefix = anyEstimate ? "~" : "";
    const pct = budget.percent_used.toFixed(1);
    label.textContent = `${totalPrefix}${budget.total_tokens.toLocaleString()} / ${budget.model_context_limit.toLocaleString()} tokens (${pct}%)`;
    label.classList.toggle("warn", budget.percent_used > 90);
  } catch (e) {
    wrap.classList.add("hidden");
  }
}
