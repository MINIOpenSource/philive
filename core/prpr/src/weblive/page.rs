//! Embedded WebLive single-page HTML/JS/CSS frontend.

#[allow(unused_imports)]
use super::*;

pub(super) const INDEX_HTML: &str = r##"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>PhiLive WebLive</title>
<style>
  * { box-sizing: border-box; margin: 0; padding: 0; user-select: none; }
  html, body { width: 100%; height: 100%; overflow: hidden; background: #0c0f18; color: #f2f6ff; font-family: "Segoe UI", system-ui, sans-serif; }

  /* Full-screen blurred cover backdrop (GPU accelerated) */
  #bg-blur {
    position: fixed; inset: -32px; z-index: 0;
    background-color: #0d1220; background-size: cover; background-position: center;
    filter: blur(22px) brightness(0.55); transform: scale(1.06);
    transition: background-image 0.35s ease;
  }

  /* Unified full-screen Waiting Page (when not playing) */
  #waiting-view {
    position: fixed; inset: 0; z-index: 20;
    display: flex; flex-direction: column; align-items: center; justify-content: center;
    background: radial-gradient(circle at 50% 45%, rgba(18,26,44,0.35), rgba(8,11,18,0.72));
    gap: 16px; padding: 32px;
  }
  #waiting-view.hidden { display: none; }
  #wait-cover-wrap {
    display: none; border: 1px solid rgba(255,255,255,0.38);
    box-shadow: 0 14px 44px rgba(0,0,0,0.55); background: #0c101b;
    margin-bottom: 8px;
  }
  #wait-cover-wrap.show { display: block; }
  #wait-cover { display: block; max-height: 36vh; max-width: 58vw; width: auto; height: auto; }
  #wait-title-row { display: flex; align-items: center; gap: 14px; }
  #wait-accent {
    width: 6px; height: 34px; background: #42cdff; transform: skewX(-16deg);
    box-shadow: 0 0 18px rgba(66,205,255,0.65);
  }
  #wait-title { font-size: clamp(28px, 4.2vw, 52px); font-weight: 700; letter-spacing: 0.04em; text-shadow: 0 2px 12px rgba(0,0,0,0.75); }
  #wait-status-row { display: flex; align-items: baseline; gap: 10px; flex-wrap: wrap; justify-content: center; }
  #wait-status { font-size: clamp(16px, 2vw, 24px); font-weight: 600; color: #69f59b; text-shadow: 0 1px 6px rgba(0,0,0,0.8); }
  #wait-status.idle { color: #ffd669; }
  #wait-tag { font-size: clamp(14px, 1.6vw, 19px); font-weight: 600; color: #9aa6bc; text-shadow: 0 1px 6px rgba(0,0,0,0.8); }
  #wait-bar-track {
    position: fixed; left: 0; right: 0; bottom: 0; height: 2px; background: rgba(255,255,255,0.14);
  }
  #wait-bar-glow {
    position: absolute; bottom: 0; height: 2px; left: 50%; transform: translateX(-50%);
    width: 28%; background: linear-gradient(90deg, transparent, #64dcff, #ffffff, #64dcff, transparent);
    animation: breathe 2.8s ease-in-out infinite;
  }
  @keyframes breathe {
    0%, 100% { width: 18%; opacity: 0.55; }
    50% { width: 42%; opacity: 1.0; }
  }

  /* Split-screen Live View (upper WASM PLT + draggable splitter + lower real prpr WASM WebGL) */
  #split-view {
    position: fixed; inset: 0; z-index: 10;
    display: flex; flex-direction: column; width: 100vw; height: 100vh;
  }
  #split-view.hidden { opacity: 0; pointer-events: none; }
  #plt-pane { position: relative; width: 100%; min-height: 110px; overflow: hidden; flex: 0 0 auto; }
  #splitter {
    height: 6px; width: 100%; cursor: row-resize; flex: 0 0 6px;
    background: linear-gradient(90deg, rgba(80,200,255,0.22), rgba(255,255,255,0.28), rgba(80,200,255,0.22));
    position: relative; z-index: 15; transition: background 0.15s;
  }
  #splitter:hover, #splitter.dragging { background: rgba(96,216,255,0.85); }
  #prpr-pane { position: relative; width: 100%; flex: 1 1 auto; min-height: 160px; overflow: hidden; background: #080b12; }
  .layer { position: absolute; inset: 0; width: 100%; height: 100%; display: block; }
  #glcanvas { position: absolute; inset: 0; width: 100%; height: 100%; display: block; outline: none; }
</style>
</head>
<body>
<div id="bg-blur"></div>

<div id="waiting-view">
  <div id="wait-cover-wrap"><img id="wait-cover" alt=""></div>
  <div id="wait-title-row">
    <div id="wait-accent"></div>
    <div id="wait-title">PhiLive</div>
  </div>
  <div id="wait-status-row">
    <span id="wait-status" class="idle">等待选歌</span>
    <span id="wait-tag"></span>
  </div>
  <div id="wait-bar-track"><div id="wait-bar-glow"></div></div>
</div>

<div id="split-view" class="hidden">
  <div id="plt-pane">
    <canvas id="pltWasm" class="layer"></canvas>
    <canvas id="pltText" class="layer"></canvas>
  </div>
  <div id="splitter" title="拖动调节 PLT 与主画面高度（双击重置）"></div>
  <div id="prpr-pane">
    <canvas id="glcanvas" tabindex="1"></canvas>
  </div>
</div>

<script src="/gl.js"></script>
<script>
pub(super) const bgBlur = document.getElementById('bg-blur');
pub(super) const waitingView = document.getElementById('waiting-view');
pub(super) const waitCoverWrap = document.getElementById('wait-cover-wrap');
pub(super) const waitCover = document.getElementById('wait-cover');
pub(super) const waitStatus = document.getElementById('wait-status');
pub(super) const waitTag = document.getElementById('wait-tag');

pub(super) const splitView = document.getElementById('split-view');
pub(super) const pltPane = document.getElementById('plt-pane');
pub(super) const prprPane = document.getElementById('prpr-pane');
pub(super) const splitter = document.getElementById('splitter');

pub(super) const pltWasmCanvas = document.getElementById('pltWasm');
pub(super) const pltTextCanvas = document.getElementById('pltText');

pub(super) const pltWasmCtx = pltWasmCanvas.getContext('2d');
pub(super) const pltTextCtx = pltTextCanvas.getContext('2d');

let splitRatio = parseFloat(localStorage.getItem('philive_weblive_split') || '0.22');
if (!isFinite(splitRatio) || splitRatio < 0.10 || splitRatio > 0.55) splitRatio = 0.22;

function resizeCanvases() {
  // 1x native CSS pixel resolution (no supersampling!)
  const pw = Math.max(1, pltPane.clientWidth), ph = Math.max(1, pltPane.clientHeight);
  if (pltWasmCanvas.width !== pw || pltWasmCanvas.height !== ph) {
    pltWasmCanvas.width = pw; pltWasmCanvas.height = ph;
    pltTextCanvas.width = pw; pltTextCanvas.height = ph;
  }
  if (typeof window.onresize === 'function') {
    window.onresize();
  }
}

// Launch the genuine prpr engine compiled to WebAssembly on #glcanvas
load('/prpr-weblive.wasm');

function applySplit() {
  const h = Math.round(window.innerHeight * splitRatio);
  pltPane.style.height = Math.max(110, Math.min(window.innerHeight - 170, h)) + 'px';
  resizeCanvases();
}

let dragging = false;
splitter.addEventListener('pointerdown', (e) => {
  dragging = true;
  splitter.classList.add('dragging');
  splitter.setPointerCapture(e.pointerId);
});
window.addEventListener('pointermove', (e) => {
  if (!dragging) return;
  splitRatio = Math.max(0.10, Math.min(0.55, e.clientY / window.innerHeight));
  localStorage.setItem('philive_weblive_split', splitRatio.toFixed(4));
  applySplit();
});
window.addEventListener('pointerup', () => {
  dragging = false;
  splitter.classList.remove('dragging');
});
splitter.addEventListener('dblclick', () => {
  splitRatio = 0.22;
  localStorage.setItem('philive_weblive_split', '0.22');
  applySplit();
});
window.addEventListener('resize', applySplit);
applySplit();

// ===== Load Rust WebAssembly Renderer (/weblive.wasm) =====
let wasm = null;
let wasmMem = null;
let scratchPtr = 0;
let scratchCap = 0;

function ensureScratch(bytes) {
  if (bytes <= scratchCap && scratchPtr !== 0) return scratchPtr;
  if (scratchPtr !== 0) wasm.dealloc(scratchPtr, scratchCap);
  scratchCap = Math.max(bytes, 65536);
  scratchPtr = wasm.alloc(scratchCap);
  return scratchPtr;
}

(async () => {
  try {
    const resp = await fetch('/weblive.wasm');
    const bytes = await resp.arrayBuffer();
    const { instance } = await WebAssembly.instantiate(bytes, {});
    wasm = instance.exports;
    wasmMem = wasm.memory;
  } catch (err) {
    console.error('Failed to load /weblive.wasm:', err);
  }
})();

let state = null;
let coverImg = null;
let lastCoverVer = -1;
let wasActive = null;

function loadCover(ver) {
  const url = '/api/cover?v=' + ver + '&t=' + Date.now();
  const img = new Image();
  img.onload = () => {
    coverImg = img;
    bgBlur.style.backgroundImage = `url("${url}")`;
    waitCover.src = url;
  };
  img.src = url;
}

pub(super) const textEncoder = new TextEncoder();
function pushSseToPrprWasm(rawJson) {
  if (typeof wasm_exports === 'undefined' || !wasm_exports || !wasm_exports.weblive_alloc || !wasm_exports.weblive_push_sse) {
    return;
  }
  const bytes = textEncoder.encode(rawJson);
  if (!bytes.length) return;
  const ptr = wasm_exports.weblive_alloc(bytes.length);
  if (!ptr) return;
  new Uint8Array(wasm_memory.buffer, ptr, bytes.length).set(bytes);
  wasm_exports.weblive_push_sse(ptr, bytes.length);
}

function connectSSE() {
  const es = new EventSource('/events');
  es.onmessage = (ev) => {
    try {
      pushSseToPrprWasm(ev.data);
      state = JSON.parse(ev.data);
      if (state.cover_ver !== lastCoverVer) {
        lastCoverVer = state.cover_ver;
        loadCover(lastCoverVer);
      }
      updateModeUI();
    } catch (_) {}
  };
  es.onerror = () => {
    es.close();
    setTimeout(connectSSE, 1000);
  };
}
connectSSE();

function updateModeUI() {
  const active = !!(state && state.active);
  if (active !== wasActive) {
    wasActive = active;
    if (active) {
      waitingView.classList.add('hidden');
      splitView.classList.remove('hidden');
      applySplit();
    } else {
      splitView.classList.add('hidden');
      waitingView.classList.remove('hidden');
    }
  }
  if (!active) {
    const hasSelected = !!(state && state.status && state.status.startsWith('当前选择'));
    if (hasSelected) {
      waitStatus.textContent = state.status;
      waitStatus.classList.remove('idle');
      waitTag.textContent = state.status_tag || '';
      if (coverImg && coverImg.width > 0) waitCoverWrap.classList.add('show');
    } else {
      waitStatus.textContent = '等待选歌';
      waitStatus.classList.add('idle');
      waitTag.textContent = '';
      waitCoverWrap.classList.remove('show');
    }
  }
}

function fmtTime(sec) {
  const s = Math.max(0, sec || 0);
  const m = Math.floor(s / 60);
  const rem = (s - m * 60).toFixed(2).padStart(5, '0');
  return `${m}:${rem}`;
}

function drawTextShadow(ctx, txt, x, y, color, align = 'left') {
  ctx.textAlign = align;
  ctx.fillStyle = 'rgba(6, 9, 15, 0.85)';
  ctx.fillText(txt, x + 1, y + 1);
  ctx.fillStyle = color;
  ctx.fillText(txt, x, y);
}

function renderPLTWasm() {
  if (!wasm || !state || !state.active) return;
  const w = pltWasmCanvas.width, h = pltWasmCanvas.height;
  if (w <= 8 || h <= 8) return;

  const notes = state.plt_notes || [];
  const marks = state.plt_marks || [];
  const hist = state.hist || [];

  const notesBytes = notes.length * 4 * 4;
  const marksBytes = marks.length * 3 * 4;
  const histBytes = 32 * 4;
  const base = ensureScratch(notesBytes + marksBytes + histBytes + 64);

  const notesOff = base;
  const marksOff = notesOff + notesBytes;
  const histOff = marksOff + marksBytes;

  const f32 = new Float32Array(wasmMem.buffer);
  const u32 = new Uint32Array(wasmMem.buffer);
  let ni = notesOff >> 2;
  for (let i = 0; i < notes.length; i++) {
    const n = notes[i];
    f32[ni++] = n.t; f32[ni++] = n.et; f32[ni++] = n.k; f32[ni++] = n.m ? 1.0 : 0.0;
  }
  let mi = marksOff >> 2;
  for (let i = 0; i < marks.length; i++) {
    const m = marks[i];
    f32[mi++] = m.t; f32[mi++] = m.k; f32[mi++] = m.d;
  }
  let hi = histOff >> 2;
  for (let i = 0; i < 32; i++) u32[hi++] = hist[i] || 0;

  wasm.render_plt_wasm(w, h, state.time, state.length, state.nps, notesOff, notes.length, marksOff, marks.length, histOff);
  const fbPtr = wasm.fb_ptr();
  const pixels = new Uint8ClampedArray(wasmMem.buffer, fbPtr, w * h * 4);
  pltWasmCtx.putImageData(new ImageData(pixels, w, h), 0, 0);

  // Crisp ClearType text overlay
  const ctx = pltTextCtx;
  ctx.clearRect(0, 0, w, h);
  const headerH = Math.max(32, Math.round(h * 0.20));
  let lx = 16;
  if (coverImg && coverImg.width > 0) {
    const th = headerH - 6;
    const tw = Math.max(th, Math.min(th * 2.4, Math.round(th * (coverImg.width / coverImg.height))));
    ctx.drawImage(coverImg, lx, 3, tw, th);
    ctx.strokeStyle = 'rgba(255,255,255,0.6)';
    ctx.strokeRect(lx + 0.5, 3.5, tw - 1, th - 1);
    lx += tw + 12;
  }
  const fH = Math.max(12, Math.min(20, Math.round(headerH * 0.46)));
  ctx.font = `700 ${fH}px "Segoe UI", sans-serif`;
  ctx.textBaseline = 'middle';
  const ty = headerH / 2;
  if (state.chart_id != null) {
    const idStr = `#${state.chart_id}`;
    drawTextShadow(ctx, idStr, lx, ty, '#9ca8bc');
    lx += ctx.measureText(idStr).width + 10;
  }
  drawTextShadow(ctx, state.chart_name, lx, ty, '#f8faff');
  lx += ctx.measureText(state.chart_name).width + 12;
  const diffStr = state.chart_level ? `${state.chart_level} (${state.chart_diff.toFixed(1)})` : state.chart_diff.toFixed(1);
  drawTextShadow(ctx, diffStr, lx, ty, '#8ed6ff');
  lx += ctx.measureText(diffStr).width + 12;
  drawTextShadow(ctx, `${fmtTime(state.time)} / ${fmtTime(state.length)}`, lx, ty, '#d8e2f2');

  const c = state.counts, e = state.early, l = state.late;
  const totalJ = c[0] + c[1] + c[2] + c[3];
  const acc = totalJ > 0 ? (c[0] + c[1] * 0.65) / totalJ : 1.0;
  const stdScore = totalJ > 0 ? Math.round(1000000 * acc * Math.exp(-Math.pow(state.std_ms / 80, 2) * 0.15)) : 0;
  const segs = [
    [`P ${c[0]} (-${e[0]}/+${l[0]})`, '#ffe05c'],
    [`G ${c[1]} (-${e[1]}/+${l[1]})`, '#54daff'],
    [`B ${c[2]}`, '#ca7eff'],
    [`M ${c[3]}`, '#ff6060'],
    [`ACC ${(acc * 100).toFixed(2)}%`, '#f0f6ff'],
    [`STD ±${state.std_ms.toFixed(1)}ms (${state.avg_ms >= 0 ? '+' : ''}${state.avg_ms.toFixed(1)})`, '#96dcff'],
    [`PTS ${String(stdScore).padStart(7, '0')}`, '#ffe882'],
    [`SCR ${String(state.score).padStart(7, '0')}`, '#ffffff'],
  ];
  let rx = w - 16;
  for (let i = segs.length - 1; i >= 0; i--) {
    const [txt, col] = segs[i];
    const tw = ctx.measureText(txt).width;
    rx -= tw;
    if (rx > lx + 20) drawTextShadow(ctx, txt, rx, ty, col);
    rx -= 14;
  }

  const leftPad = 62, histW = 40, histGap = 8, rightPad = 14;
  const plotRight = Math.max(leftPad + 120, w - rightPad - histW - histGap);
  const plotW = plotRight - leftPad;
  const gapY = 5, midBarH = 16, botPad = 6;
  const availH = Math.max(60, h - headerH - gapY * 2 - midBarH - botPad);
  const noteTop = headerH + gapY;
  const noteH = Math.round(availH * 0.48);
  const noteBot = noteTop + noteH;
  const errTop = noteBot + midBarH;
  const errBot = h - botPad;
  const errMid = errTop + Math.max(36, errBot - errTop) / 2;
  const laneH = Math.max(8, Math.floor(noteH / 4));
  const laneColors = ['#3ac8ff', '#4da6ff', '#ffe055', '#ff4d8d'];
  const laneNames = ['TAP', 'HOLD', 'DRAG', 'FLICK'];
  ctx.font = '600 11px "Segoe UI", sans-serif';
  for (let i = 0; i < 4; i++) {
    drawTextShadow(ctx, laneNames[i], 20, noteTop + i * laneH + laneH / 2, laneColors[i]);
  }
  drawTextShadow(ctx, '-160', 14, errTop + 6, '#81d4fa');
  drawTextShadow(ctx, '0ms', 18, errMid, '#ffe05c');
  drawTextShadow(ctx, '+160', 14, errBot - 6, '#ffab91');

  const hx = plotRight + histGap;
  drawTextShadow(ctx, state.nps.toFixed(1), hx + histW / 2, noteTop + noteH * 0.36, '#f2f8ff', 'center');
  drawTextShadow(ctx, 'NPS', hx + histW / 2, noteTop + noteH * 0.68, '#9bc8eb', 'center');

  const totalSec = 7.0, cruisePast = 4.48;
  const winStart = state.length <= totalSec ? 0 : Math.max(0, Math.min(state.length - totalSec, state.time - cruisePast));
  const winEnd = winStart + Math.max(totalSec, state.length <= totalSec ? state.length : totalSec);
  for (let s = Math.floor(winStart); s <= Math.ceil(winEnd); s++) {
    const gx = leftPad + ((s - winStart) / Math.max(0.001, winEnd - winStart)) * plotW;
    if (gx > leftPad + 4 && gx < plotRight - 4 && s >= 0) {
      drawTextShadow(ctx, fmtTime(s), gx, noteBot + midBarH / 2, '#c3d2ee', 'center');
    }
  }
}

function tick() {
  if (state && state.active) {
    renderPLTWasm();
  }
  requestAnimationFrame(tick);
}
requestAnimationFrame(tick);
</script>
</body>
</html>
"##;
