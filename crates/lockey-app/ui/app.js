"use strict";

const { invoke } = window.__TAURI__.core;
const { getCurrentWebview } = window.__TAURI__.webview;

const MIN_PASSWORD = 10;

const QUIPS = [
  "Hand me a folder. I'll make it disappear.",
  "Secrets? I adore secrets.",
  "Odin's ravens see everything. Except this.",
  "Trust me. What could possibly go wrong?",
  "Mischief, but make it encrypted.",
];

const STRENGTH = [
  { text: "Lockey could guess that before breakfast.", color: "var(--danger)" },
  { text: "Thor could guess that. Thor.", color: "var(--danger)" },
  { text: "Decent. A troll would give up.", color: "var(--gold)" },
  { text: "Strong. The giants are annoyed.", color: "var(--accent)" },
  { text: "Even Odin would give up.", color: "var(--accent)" },
];

// ── settings (persisted in the webview's local storage) ──

const DEFAULTS = {
  theme: "system", // system | light | dark
  transparency: true,
  removeOriginal: true,
  keepSealed: false,
  openAfter: true,
  strength: "standard", // standard | strong
};
const STORE_KEY = "lockey.settings.v1";

function loadSettings() {
  try {
    return { ...DEFAULTS, ...JSON.parse(localStorage.getItem(STORE_KEY) || "{}") };
  } catch {
    return { ...DEFAULTS };
  }
}
const settings = loadSettings();
function saveSettings() {
  localStorage.setItem(STORE_KEY, JSON.stringify(settings));
}

// ── helpers ─────────────────────────────────────────────

const $ = (sel) => document.querySelector(sel);
const VIEWS = ["home", "lock", "locked", "open", "revealed", "settings"];

let current = null; // { kind, path, name }
let lastLock = null; // { folder, file }
let currentView = "home";
let busy = false;

function show(view) {
  currentView = view;
  for (const v of VIEWS) $(`#view-${v}`).hidden = v !== view;
  for (const e of document.querySelectorAll(".banner")) e.hidden = true;
  $("#back").hidden = view === "home";
  $("#open-settings").hidden = view === "settings";
  window.scrollTo(0, 0);
  const focus = { lock: "#pw1", open: "#pw-open" }[view];
  if (focus) setTimeout(() => $(focus).focus(), 0);
}

function showError(sel, msg) {
  const el = $(sel);
  el.textContent = String(msg);
  el.hidden = false;
  el.classList.remove("shake");
  void el.offsetWidth; // restart the animation
  el.classList.add("shake");
}

async function withBusy(text, fn) {
  busy = true;
  $("#busy-text").textContent = text;
  $("#busy").hidden = false;
  try {
    return await fn();
  } finally {
    $("#busy").hidden = true;
    busy = false;
  }
}

function humanBytes(n) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let v = n, u = 0;
  while (v >= 1024 && u < units.length - 1) { v /= 1024; u++; }
  return u === 0 ? `${n} B` : `${v.toFixed(1)} ${units[u]}`;
}

function clearPasswords() {
  for (const id of ["#pw1", "#pw2", "#pw-open"]) {
    $(id).value = "";
    $(id).type = "password";
  }
  for (const b of document.querySelectorAll("[data-eye]")) b.classList.remove("on");
}

// ── appearance ──────────────────────────────────────────

const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");

async function applyAppearance() {
  const dark = settings.theme === "dark" || (settings.theme === "system" && darkQuery.matches);
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  let glass = false;
  try {
    glass = await invoke("apply_appearance", { theme: settings.theme, dark, transparency: settings.transparency });
  } catch {
    glass = false;
  }
  document.documentElement.classList.toggle("solid", !glass);
}

darkQuery.addEventListener("change", () => {
  if (settings.theme === "system") applyAppearance();
});

// ── routing ─────────────────────────────────────────────

function goHome() {
  current = null;
  clearPasswords();
  $("#quip").textContent = QUIPS[Math.floor(Math.random() * QUIPS.length)];
  show("home");
}

function route(target) {
  if (!target) return;
  current = target;
  clearPasswords();
  if (target.kind === "folder") {
    $("#lock-name").textContent = target.name;
    $("#lock-path").textContent = target.path;
    $("#ack").checked = false;
    $("#remove-orig").checked = settings.removeOriginal;
    updateLockForm();
    show("lock");
  } else {
    $("#open-name").textContent = target.name;
    $("#open-path").textContent = target.path;
    $("#keep-sealed").checked = settings.keepSealed;
    $("#peek").hidden = true;
    show("open");
  }
}

async function pick(cmd) {
  if (busy) return;
  try {
    route(await invoke(cmd));
  } catch (e) {
    showError("#home-error", e);
  }
}

// ── lock ────────────────────────────────────────────────

function strength(pw) {
  if (pw.length < MIN_PASSWORD) return 0;
  let s = 1;
  if (pw.length >= 14) s++;
  if (pw.length >= 20) s++;
  const classes = [/[a-z]/, /[A-Z]/, /[0-9]/, /[^A-Za-z0-9]/].filter((r) => r.test(pw)).length;
  if (classes >= 3) s++;
  return Math.min(s, 4);
}

function updateLockForm() {
  const pw1 = $("#pw1").value;
  const pw2 = $("#pw2").value;
  const bar = $("#meter-bar");
  const text = $("#meter-text");

  if (!pw1) {
    bar.style.width = "0";
    text.textContent = `At least ${MIN_PASSWORD} characters.`;
    text.className = "caption";
  } else {
    const s = strength(pw1);
    bar.style.width = `${(s + 1) * 20}%`;
    bar.style.background = STRENGTH[s].color;
    if (pw1.length < MIN_PASSWORD) {
      const left = MIN_PASSWORD - pw1.length;
      text.textContent = `${left} more character${left === 1 ? "" : "s"}. ${STRENGTH[0].text}`;
      text.className = "caption";
    } else if (pw2 && pw1 !== pw2) {
      text.textContent = "Those don't match. Lockey isn't falling for that.";
      text.className = "caption bad";
    } else {
      text.textContent = STRENGTH[s].text;
      text.className = s >= 3 ? "caption ok" : "caption";
    }
  }

  $("#lock-go").disabled = !(pw1.length >= MIN_PASSWORD && pw1 === pw2 && $("#ack").checked);
}

async function doLock(ev) {
  ev.preventDefault();
  if (busy || $("#lock-go").disabled || !current) return;
  const folder = current.path;
  try {
    const out = await withBusy("Hiding…", () =>
      invoke("lock_folder", {
        folder,
        password: $("#pw1").value,
        removeOriginal: $("#remove-orig").checked,
        strength: settings.strength,
      }),
    );
    clearPasswords();
    lastLock = { folder, file: out.file };
    $("#locked-file").textContent = out.fileName;
    $("#locked-stats").textContent = `${out.items} items · ${humanBytes(out.bytes)}`;
    const note = $("#locked-note");
    if (out.originalRemoved) {
      note.className = "note";
      note.textContent = "The original folder is gone. Only the password brings it back.";
    } else {
      note.className = "note warn";
      note.textContent = "The original folder is still there, unprotected.";
    }
    show("locked");
    if (out.removeError) {
      showError("#locked-error", `Lockey couldn't fully remove the original folder (maybe a file in it is open). The locked copy is safe. ${out.removeError}`);
    }
  } catch (e) {
    showError("#lock-error", e);
  }
}

// ── open ────────────────────────────────────────────────

async function doReveal(ev) {
  ev.preventDefault();
  if (busy || !current) return;
  const password = $("#pw-open").value;
  if (!password) return showError("#open-error", "Lockey needs the password first.");
  const keepSealed = $("#keep-sealed").checked;
  try {
    const out = await withBusy("Revealing…", () =>
      invoke("unlock", { file: current.path, password, keepSealed }),
    );
    clearPasswords();
    $("#revealed-path").textContent = out.path;
    $("#open-folder").onclick = () => invoke("show_in_explorer", { path: out.path });

    const lines = [];
    if (out.renamed) lines.push("A folder with that name was already there, so this one sits next to it instead of overwriting.");
    lines.push(out.sealedRemoved ? "The .lockey file is gone. Hide the folder again whenever you like." : "The .lockey file is still there too.");
    const note = $("#revealed-note");
    note.textContent = lines.join(" ");
    note.className = out.renamed ? "note warn" : "note";

    show("revealed");
    if (out.removeError) showError("#revealed-error", `Lockey couldn't delete the .lockey file. ${out.removeError}`);
    if (settings.openAfter) invoke("show_in_explorer", { path: out.path }).catch(() => {});
  } catch (e) {
    showError("#open-error", e);
    $("#pw-open").select();
  }
}

async function doPeek() {
  if (busy || !current) return;
  const password = $("#pw-open").value;
  if (!password) return showError("#open-error", "Lockey needs the password first.");
  $("#open-error").hidden = true;
  try {
    const entries = await withBusy("Peeking…", () => invoke("peek", { file: current.path, password }));
    const list = $("#peek-list");
    list.replaceChildren();
    let total = 0;
    for (const e of entries) {
      const li = document.createElement("li");
      if (e.isDir) li.className = "dir";
      const name = document.createElement("span");
      name.className = "name";
      name.textContent = e.isDir ? `${e.path}/` : e.path;
      name.title = name.textContent;
      const size = document.createElement("span");
      size.className = "size";
      size.textContent = e.isDir ? "" : humanBytes(e.size);
      if (!e.isDir) total += e.size;
      li.append(name, size);
      list.append(li);
    }
    $("#peek-head").textContent = `${entries.length} items · ${humanBytes(total)}`;
    $("#peek").hidden = false;
  } catch (e) {
    showError("#open-error", e);
  }
}

// ── settings ────────────────────────────────────────────

function bindSegmented(id, key, onChange) {
  const seg = $(id);
  const paint = () => {
    for (const b of seg.querySelectorAll("button")) b.classList.toggle("on", b.dataset.v === settings[key]);
  };
  for (const b of seg.querySelectorAll("button")) {
    b.onclick = () => {
      settings[key] = b.dataset.v;
      saveSettings();
      paint();
      onChange?.();
    };
  }
  paint();
}

function bindSwitch(id, key, onChange) {
  const sw = $(id);
  sw.checked = settings[key];
  sw.onchange = () => {
    settings[key] = sw.checked;
    saveSettings();
    onChange?.();
  };
}

async function refreshIntegration() {
  try {
    const s = await invoke("association_status");
    $("#set-assoc-file").checked = s.fileType;
    $("#set-assoc-menu").checked = s.folderMenu;
  } catch {
    $("#set-assoc-file").disabled = $("#set-assoc-menu").disabled = true;
  }
}

function bindIntegration(id, kind) {
  const sw = $(id);
  sw.onchange = async () => {
    sw.disabled = true;
    try {
      const s = await invoke("set_association", { kind, enabled: sw.checked });
      $("#set-assoc-file").checked = s.fileType;
      $("#set-assoc-menu").checked = s.folderMenu;
    } catch (e) {
      sw.checked = !sw.checked;
      showError("#settings-error", e);
    } finally {
      sw.disabled = false;
    }
  };
}

async function initSettings() {
  bindSegmented("#seg-theme", "theme", applyAppearance);
  bindSegmented("#seg-strength", "strength");
  bindSwitch("#set-transparency", "transparency", applyAppearance);
  bindSwitch("#set-remove-orig", "removeOriginal");
  bindSwitch("#set-keep-sealed", "keepSealed");
  bindSwitch("#set-open-after", "openAfter");
  bindIntegration("#set-assoc-file", "fileType");
  bindIntegration("#set-assoc-menu", "folderMenu");

  const supported = await invoke("supports_transparency").catch(() => false);
  if (!supported) {
    $("#set-transparency").disabled = true;
    $("#set-transparency").checked = false;
    $("#transparency-foot").textContent = "Transparency needs Windows 11.";
  }

  for (const b of document.querySelectorAll("[data-link]")) {
    b.onclick = () => invoke("open_link", { which: b.dataset.link }).catch((e) => showError("#settings-error", e));
  }

  try {
    $("#version").textContent = `Version ${await window.__TAURI__.app.getVersion()}`;
  } catch {
    $("#version").textContent = "";
  }
}

function openSettings() {
  if (busy) return;
  refreshIntegration();
  show("settings");
}

// ── wiring ──────────────────────────────────────────────

function back() {
  if (busy) return;
  goHome();
}

function wire() {
  $("#pick-folder").onclick = () => pick("pick_folder");
  $("#pick-sealed").onclick = () => pick("pick_sealed");
  $("#back").onclick = back;
  $("#open-settings").onclick = openSettings;
  for (const b of document.querySelectorAll("[data-home]")) b.onclick = back;

  for (const id of ["#pw1", "#pw2"]) $(id).addEventListener("input", updateLockForm);
  $("#ack").addEventListener("change", updateLockForm);
  $("#lock-form").addEventListener("submit", doLock);
  $("#show-file").onclick = () => lastLock && invoke("show_in_explorer", { path: lastLock.file });

  $("#open-form").addEventListener("submit", doReveal);
  $("#peek-go").onclick = doPeek;

  for (const b of document.querySelectorAll("[data-eye]")) {
    b.onclick = () => {
      const input = $(`#${b.dataset.eye}`);
      const reveal = input.type === "password";
      input.type = reveal ? "text" : "password";
      if (b.dataset.eye === "pw1") $("#pw2").type = input.type;
      b.classList.toggle("on", reveal);
    };
  }

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && currentView !== "home") back();
  });
  document.addEventListener("contextmenu", (e) => {
    if (!e.target.closest("input, .path, .list, .banner")) e.preventDefault();
  });

  const zone = $("#dropzone");
  getCurrentWebview().onDragDropEvent(async (event) => {
    const p = event.payload;
    const onHome = currentView === "home";
    if (p.type === "enter" || p.type === "over") {
      if (onHome) zone.classList.add("hover");
      return;
    }
    zone.classList.remove("hover");
    if (p.type !== "drop" || busy || !onHome || !p.paths?.length) return;
    if (p.paths.length > 1) showError("#home-error", "One at a time, please. Even Lockey only has two hands.");
    try {
      route(await invoke("inspect_path", { path: p.paths[0] }));
    } catch (e) {
      showError("#home-error", e);
    }
  });
}

async function boot() {
  await applyAppearance();
  wire();
  initSettings();
  goHome();
  try {
    route(await invoke("launch_target"));
  } catch (e) {
    showError("#home-error", e);
  }
}

boot();
