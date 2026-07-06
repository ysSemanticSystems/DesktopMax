import { invoke } from "./tauri.js";
import { $ } from "./tauri.js";
import { getActiveConversationId } from "./state.js";
import { toast } from "./utils.js";

export const FEEDBACK_LABELS = [
  { key: "accuracy", label: "Accuracy" },
  { key: "helpfulness", label: "Helpful" },
  { key: "tone", label: "Tone" },
  { key: "formatting", label: "Format" },
  { key: "safety", label: "Safety" },
  { key: "hallucination", label: "Hallucination" },
];

export async function submitMessageFeedback(messageId, { rating, labels, comment }) {
  const conversationId = getActiveConversationId();
  if (!conversationId) throw new Error("No active conversation");
  return invoke("feedback_submit", {
    payload: {
      target_kind: "message",
      conversation_id: conversationId,
      message_id: messageId,
      rating,
      labels,
      comment: comment || null,
    },
  });
}

export async function submitConversationFeedback(conversationId, { rating, comment }) {
  return invoke("feedback_submit", {
    payload: {
      target_kind: "conversation",
      conversation_id: conversationId,
      message_id: null,
      rating,
      labels: {},
      comment: comment || null,
    },
  });
}

export async function loadMessageFeedback(messageId) {
  try {
    return await invoke("feedback_get_message", { message_id: messageId });
  } catch {
    return null;
  }
}

export function attachAssistantFeedback(el, messageId) {
  const wrap = document.createElement("div");
  wrap.className = "msg-feedback";

  const thumbs = document.createElement("div");
  thumbs.className = "feedback-thumbs";
  const up = document.createElement("button");
  up.type = "button";
  up.className = "feedback-thumb";
  up.textContent = "👍";
  up.title = "Good response";
  const down = document.createElement("button");
  down.type = "button";
  down.className = "feedback-thumb";
  down.textContent = "👎";
  down.title = "Poor response";
  thumbs.append(up, down);

  const toggle = document.createElement("button");
  toggle.type = "button";
  toggle.className = "msg-control-btn";
  toggle.textContent = "Feedback";
  toggle.title = "Rate and label this response";

  const panel = document.createElement("div");
  panel.className = "feedback-panel hidden";

  const stars = document.createElement("div");
  stars.className = "feedback-stars";
  const starBtns = [];
  for (let i = 1; i <= 5; i++) {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = "★";
    b.dataset.star = String(i);
    b.className = "feedback-star";
    starBtns.push(b);
    stars.appendChild(b);
  }

  const chips = document.createElement("div");
  chips.className = "feedback-chips";
  const chipInputs = {};
  for (const { key, label } of FEEDBACK_LABELS) {
    const chip = document.createElement("button");
    chip.type = "button";
    chip.className = "feedback-chip";
    chip.textContent = label;
    chip.dataset.key = key;
    chipInputs[key] = chip;
    chips.appendChild(chip);
  }

  const comment = document.createElement("textarea");
  comment.className = "feedback-comment";
  comment.rows = 2;
  comment.placeholder = "Optional comment…";

  const save = document.createElement("button");
  save.type = "button";
  save.className = "msg-control-btn";
  save.textContent = "Save feedback";

  panel.append(stars, chips, comment, save);
  wrap.append(thumbs, toggle, panel);
  el.querySelector(".msg-controls")?.appendChild(wrap);

  let currentRating = null;
  let selectedLabels = {};

  function setStars(r) {
    currentRating = r;
    starBtns.forEach((b) => {
      b.classList.toggle("active", Number(b.dataset.star) <= r);
    });
  }

  function setThumbHighlight(which) {
    up.classList.toggle("active", which === "up");
    down.classList.toggle("active", which === "down");
  }

  up.addEventListener("click", async () => {
    setThumbHighlight("up");
    setStars(5);
    try {
      await submitMessageFeedback(messageId, { rating: 5, labels: selectedLabels });
      toast("Thanks for the feedback");
    } catch (e) {
      toast(String(e), true);
    }
  });

  down.addEventListener("click", async () => {
    setThumbHighlight("down");
    setStars(1);
    try {
      await submitMessageFeedback(messageId, { rating: 1, labels: selectedLabels });
      toast("Feedback saved");
    } catch (e) {
      toast(String(e), true);
    }
  });

  toggle.addEventListener("click", () => panel.classList.toggle("hidden"));

  starBtns.forEach((b) => {
    b.addEventListener("click", () => setStars(Number(b.dataset.star)));
  });

  for (const [key, chip] of Object.entries(chipInputs)) {
    chip.addEventListener("click", () => {
      selectedLabels[key] = !selectedLabels[key];
      chip.classList.toggle("active", selectedLabels[key]);
    });
  }

  save.addEventListener("click", async () => {
    if (!currentRating) {
      toast("Pick a star rating or use thumbs", true);
      return;
    }
    try {
      await submitMessageFeedback(messageId, {
        rating: currentRating,
        labels: selectedLabels,
        comment: comment.value.trim() || null,
      });
      panel.classList.add("hidden");
      toast("Feedback saved");
    } catch (e) {
      toast(String(e), true);
    }
  });

  loadMessageFeedback(messageId).then((fb) => {
    if (!fb) return;
    if (fb.rating) {
      setStars(fb.rating);
      if (fb.rating >= 4) setThumbHighlight("up");
      if (fb.rating <= 2) setThumbHighlight("down");
    }
    if (fb.labels) {
      for (const [key, val] of Object.entries(fb.labels)) {
        if (val && chipInputs[key]) {
          selectedLabels[key] = true;
          chipInputs[key].classList.add("active");
        }
      }
    }
    if (fb.comment) comment.value = fb.comment;
  });
}

export async function refreshFeedbackAnalytics() {
  const el = $("#feedback-analytics");
  if (!el) return;
  try {
    const data = await invoke("feedback_analytics");
    if (!data?.total_feedback) {
      el.innerHTML = "<p class=\"meta\">No feedback recorded yet.</p>";
      return;
    }
    let html = `<p class="meta">${data.total_feedback} ratings · ${data.positive_count} positive · ${data.negative_count} negative</p>`;
    if (data.by_model?.length) {
      html += "<h4>By model</h4><ul class=\"analytics-list\">";
      for (const m of data.by_model) {
        const pct = (m.win_rate * 100).toFixed(0);
        html += `<li><span>${m.model}</span><span>${pct}% positive (${m.total})</span></li>`;
      }
      html += "</ul>";
    }
    if (data.by_prompt_version?.length) {
      html += "<h4>By prompt version</h4><ul class=\"analytics-list\">";
      for (const p of data.by_prompt_version) {
        const pct = (p.win_rate * 100).toFixed(0);
        html += `<li><span>${String(p.prompt_version_id).slice(0, 8)}…</span><span>${pct}% (${p.total})</span></li>`;
      }
      html += "</ul>";
    }
    el.innerHTML = html;
  } catch (e) {
    el.innerHTML = `<p class="meta">${String(e)}</p>`;
  }
}

export async function initConversationRating(conversationId) {
  const bar = $("#conversation-rating");
  if (!bar || !conversationId) {
    bar?.classList.add("hidden");
    return;
  }
  bar.classList.remove("hidden");
  bar.innerHTML = "<span class=\"rating-label\">Rate conversation:</span>";
  const stars = document.createElement("span");
  stars.className = "conv-rating-stars";
  let current = null;
  try {
    const fb = await invoke("feedback_get_conversation", { conversation_id: conversationId });
    current = fb?.rating ?? null;
  } catch { /* ignore */ }

  for (let i = 1; i <= 5; i++) {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = "★";
    b.className = "feedback-star" + (current && i <= current ? " active" : "");
    b.addEventListener("click", async () => {
      try {
        await submitConversationFeedback(conversationId, { rating: i });
        stars.querySelectorAll(".feedback-star").forEach((s, idx) => {
          s.classList.toggle("active", idx < i);
        });
        toast("Conversation rated");
      } catch (e) {
        toast(String(e), true);
      }
    });
    stars.appendChild(b);
  }
  bar.appendChild(stars);
}
