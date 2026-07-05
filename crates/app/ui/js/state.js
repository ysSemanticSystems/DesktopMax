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
let savedModelId = "";

export function getDashboard() {
  return dashboard;
}

export function setDashboard(value) {
  dashboard = value;
}

export function isStreaming() {
  return streaming;
}

export function setStreaming(value) {
  streaming = value;
}

export function getCurrentAssistantEl() {
  return currentAssistantEl;
}

export function setCurrentAssistantEl(value) {
  currentAssistantEl = value;
}

export function getMemoryPollTimer() {
  return memoryPollTimer;
}

export function setMemoryPollTimer(value) {
  memoryPollTimer = value;
}

export function getActiveConversationId() {
  return activeConversationId;
}

export function setActiveConversationId(value) {
  activeConversationId = value;
}

export function getHistoryFilter() {
  return historyFilter;
}

export function setHistoryFilter(value) {
  historyFilter = value;
}

export function getCanContinue() {
  return canContinue;
}

export function setCanContinue(value) {
  canContinue = value;
}

export function getActivePromptVersionId() {
  return activePromptVersionId;
}

export function setActivePromptVersionId(value) {
  activePromptVersionId = value;
}

export function getActivePromptTitle() {
  return activePromptTitle;
}

export function setActivePromptTitle(value) {
  activePromptTitle = value;
}

export function getEditorPromptId() {
  return editorPromptId;
}

export function setEditorPromptId(value) {
  editorPromptId = value;
}

export function getEditorVersionId() {
  return editorVersionId;
}

export function setEditorVersionId(value) {
  editorVersionId = value;
}

export function getEditorVersions() {
  return editorVersions;
}

export function setEditorVersions(value) {
  editorVersions = value;
}

export function getSavedModelId() {
  return savedModelId;
}

export function setSavedModelId(value) {
  savedModelId = value;
}
