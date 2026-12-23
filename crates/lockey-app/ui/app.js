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
  { text: "Strong. The giants are annoyed.", color: "var(--aurora)" },
  { text: "Even Odin would give up.", color: "var(--aurora)" },
];

const $ = (sel) => document.querySelector(sel);
const VIEWS = ["home", "lock", "locked", "open", "revealed"];

let current = null; // { kind, path, name }
let lastLock = null; // { folder, file }
let busy = false;

// ── helpers ─────────────────────────────────────────────

function show(view) {
  for (const v of VIEWS) $(`#view-${v}`).hidden = v !== view;
  document.body.classList.toggle("compact", view !== "home");
  window.scrollTo(0, 0);
  for (const e of document.querySelectorAll(".error")) e.hidden = true;
  const focus = { lock: "#pw1", open: "#pw-open" }[view];
  if (focus) setTimeout(() => $(focus).focus(), 0);
}

function showError(sel, msg) {
  const el = $(sel);
  el.textContent = String(msg);
  el.hidden = false;
  el.classList.remove("shake");
  void el.offsetWidth; // restart animation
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
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let v = n, u = 0;
  while (v >= 1024 && u < units.length - 1) { v /= 1024; u++; }
  return u === 0 ? `${n} B` : `${v.toFixed(1)} ${units[u]}`;
}

function clearPasswords() {
  for (const id of ["#pw1", "#pw2", "#pw-open"]) {
    $(id).value = "";
    $(id).type = "password";
  }
  for (const b of document.querySelectorAll("[data-eye]")) b.textContent = "show";
}

// ── routing ─────────────────────────────────────────────

function goHome() {
  current = null;
  clearPasswords();
  $("#quip").textContent = QUIPS[Math.floor(Math.random() * QUIPS.length)];
  show("home");
  refreshAssoc();
}

function route(target) {
  if (!target) return;
  current = target;
  clearPasswords();
  if (target.kind === "folder") {
    $("#lock-name").textContent = target.name;
    $("#lock-path").textContent = target.path;
    $("#ack").checked = false;
    $("#remove-orig").checked = true;
    updateLockForm();
    show("lock");
  } else {
    $("#open-name").textContent = target.name;
    $("#open-path").textContent = target.path;
    $("#keep-sealed").checked = false;
    $("#peek").hidden = true;
    show("open");
  }
}

// ── home ────────────────────────────────────────────────

async function pick(cmd) {
  if (busy) return;
  try {
    route(await invoke(cmd));
  } catch (e) {
    showError("#home-error", e);
  }
}

async function refreshAssoc() {
  try {
    renderAssoc(await invoke("association_status"));
  } catch {
    $("#assoc-text").textContent = "";
    $("#assoc-btn").hidden = true;
  }
}

function renderAssoc(s) {
  const on = s.fileType && s.folderMenu;
  $("#assoc-text").textContent = on
    ? "✓ Double-click .lockey files, right-click folders → Hide with Lockey."
    : "Double-clicking .lockey files isn't set up yet.";
  const btn = $("#assoc-btn");
  btn.hidden = false;
  btn.textContent = on ? "Turn off" : "Set it up";
  btn.onclick = async () => {
    try {
      renderAssoc(await invoke("set_association", { enabled: !on }));
    } catch (e) {
      showError("#home-error", e);
    }
  };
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

  const meterText = $("#meter-text");
  if (!pw1) {
    $("#meter-bar").style.width = "0";
    meterText.innerHTML = "&nbsp;";
    meterText.className = "hint";
  } else {
    const s = strength(pw1);
    $("#meter-bar").style.width = `${(s + 1) * 20}%`;
    $("#meter-bar").style.background = STRENGTH[s].color;
    meterText.textContent = pw1.length < MIN_PASSWORD
      ? `${MIN_PASSWORD - pw1.length} more character${MIN_PASSWORD - pw1.length === 1 ? "" : "s"}. ${STRENGTH[0].text}`
      : STRENGTH[s].text;
    meterText.className = s >= 3 ? "hint ok" : "hint";
  }

  const match = $("#match-text");
  if (!pw2) {
    match.innerHTML = "&nbsp;";
    match.className = "hint";
  } else if (pw1 === pw2) {
    match.textContent = "They match.";
    match.className = "hint ok";
  } else {
    match.textContent = "Those don't match. Lockey isn't falling for that.";
    match.className = "hint bad";
  }

  $("#lock-go").disabled = !(pw1.length >= MIN_PASSWORD && pw1 === pw2 && $("#ack").checked);
}

async function doLock(ev) {
  ev.preventDefault();
  if (busy || $("#lock-go").disabled || !current) return;
  const folder = current.path;
  const removeOriginal = $("#remove-orig").checked;
  try {
    const out = await withBusy("Weaving the trick…", () =>
      invoke("lock_folder", { folder, password: $("#pw1").value, removeOriginal }),
    );
    clearPasswords();
    lastLock = { folder, file: out.file };
    $("#locked-file").textContent = out.fileName;
    $("#locked-stats").textContent = `${out.items} items · ${humanBytes(out.bytes)} · ${out.file}`;
    const note = $("#locked-note");
    if (out.originalRemoved) {
      note.className = "note center";
      note.textContent = "The original folder is gone. Only the password brings it back.";
    } else {
      note.className = "note warn center";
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
    const out = await withBusy("Coaxing it back out…", () =>
      invoke("unlock", { file: current.path, password, keepSealed }),
    );
    clearPasswords();
    $("#revealed-path").textContent = out.path;
    $("#open-folder").onclick = () => invoke("show_in_explorer", { path: out.path });

    const lines = [];
    if (out.renamed) lines.push("A folder with that name was already there, so Lockey put this one next to it instead of overwriting.");
    lines.push(out.sealedRemoved
      ? "The .lockey file is gone. To hide the folder again, just lock it again."
      : "The .lockey file is still there too.");
    const note = $("#revealed-note");
    note.textContent = lines.join(" ");
    note.className = out.renamed ? "note warn center" : "note center";

    show("revealed");
    if (out.removeError) showError("#revealed-error", `Lockey couldn't delete the .lockey file. ${out.removeError}`);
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
    const entries = await withBusy("Peeking through the keyhole…", () =>
      invoke("peek", { file: current.path, password }),
    );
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
    $("#peek-head").textContent = `${entries.length} items · ${humanBytes(total)} · nothing was restored`;
    $("#peek").hidden = false;
  } catch (e) {
    showError("#open-error", e);
  }
}

// ── wiring ──────────────────────────────────────────────

function wire() {
  $("#pick-folder").onclick = () => pick("pick_folder");
  $("#pick-sealed").onclick = () => pick("pick_sealed");
  for (const b of document.querySelectorAll("[data-home]")) b.onclick = () => !busy && goHome();

  for (const id of ["#pw1", "#pw2"]) $(id).addEventListener("input", updateLockForm);
  $("#ack").addEventListener("change", updateLockForm);
  $("#lock-form").addEventListener("submit", doLock);

  $("#show-file").onclick = () => lastLock && invoke("show_in_explorer", { path: lastLock.file });

  $("#open-form").addEventListener("submit", doReveal);
  $("#peek-go").onclick = doPeek;

  for (const b of document.querySelectorAll("[data-eye]")) {
    b.onclick = () => {
      const input = $(`#${b.dataset.eye}`);
      const hidden = input.type === "password";
      input.type = hidden ? "text" : "password";
      b.textContent = hidden ? "hide" : "show";
      if (b.dataset.eye === "pw1") $("#pw2").type = input.type;
    };
  }

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !busy && $("#view-home").hidden) goHome();
  });
  // No browser context menu: this is an app, not a web page.
  document.addEventListener("contextmenu", (e) => {
    if (!e.target.closest("input, .path, .peek, .error")) e.preventDefault();
  });

  const zone = $("#dropzone");
  getCurrentWebview().onDragDropEvent(async (event) => {
    const p = event.payload;
    const onHome = !$("#view-home").hidden;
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
  wire();
  goHome();
  try {
    route(await invoke("launch_target"));
  } catch (e) {
    showError("#home-error", e);
  }
}

boot();
