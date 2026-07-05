export const { invoke, Channel } = window.__TAURI__.core;
export const { listen } = window.__TAURI__.event;
export const shell = window.__TAURI__.plugin?.shell;

export const $ = (sel) => document.querySelector(sel);
export const $$ = (sel) => document.querySelectorAll(sel);
