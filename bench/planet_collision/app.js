const canvas = document.getElementById("space");
const ctx = canvas.getContext("2d");
const chartCanvas = document.getElementById("telemetry-chart");
const chartCtx = chartCanvas.getContext("2d");

const PRESETS = {
  canup2004: { gamma: 140, angle: 45, vratio: 1020, core: 325, ksil: 26, kfe: 46, n: 180, steps: 110 },
  canup2012: { gamma: 450, angle: 35, vratio: 1080, core: 300, ksil: 26, kfe: 46, n: 200, steps: 120 },
  cuk2012:   { gamma: 80,  angle: 17, vratio: 1950, core: 325, ksil: 28, kfe: 50, n: 180, steps: 100 },
  headon:    { gamma: 250, angle: 8,  vratio: 1250, core: 350, ksil: 24, kfe: 44, n: 190, steps: 110 },
};

const state = {
  sim: null,
  playing: true,
  frameFloat: 0,
  speed: 1,
  colorMode: "material",
  camX: 0,
  camY: 0,
  zoom: 0.145,
  dragging: false,
  lastMx: 0,
  lastMy: 0,
  stars: [],
  lastTick: performance.now(),
};

function initStars() {
  state.stars = [];
  for (let i = 0; i < 240; i++) {
    state.stars.push({
      x: Math.random(),
      y: Math.random(),
      r: Math.random() < 0.14 ? 1.7 : Math.random() * 1.1 + 0.3,
      a: Math.random() * 0.65 + 0.2,
    });
  }
}

function resize() {
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  canvas.width = Math.floor(window.innerWidth * dpr);
  canvas.height = Math.floor(window.innerHeight * dpr);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
}
window.addEventListener("resize", resize);
resize();
initStars();

// Sliders binding
const el = (id) => document.getElementById(id);
function syncOutputs() {
  el("out-gamma").textContent = (Number(el("in-gamma").value) / 1000).toFixed(2);
  el("out-angle").textContent = el("in-angle").value + "°";
  el("out-vratio").textContent = (Number(el("in-vratio").value) / 1000).toFixed(2) + "×";
  el("out-core").textContent = (Number(el("in-core").value) / 10).toFixed(1) + "%";
  el("out-ksil").textContent = el("in-ksil").value;
  el("out-kfe").textContent = el("in-kfe").value;
  el("out-n").textContent = el("in-n").value;
  el("out-steps").textContent = el("in-steps").value;
}
["in-gamma","in-angle","in-vratio","in-core","in-ksil","in-kfe","in-n","in-steps"].forEach((id) => {
  el(id).addEventListener("input", syncOutputs);
});
syncOutputs();

function updateLegend() {
  const box = el("legend");
  if (state.colorMode === "material") {
    box.innerHTML = [
      ["#38bdf8", "Manteau Terre"],
      ["#fbbf24", "Noyau fer Terre"],
      ["#fb7185", "Manteau Théia"],
      ["#ff9f1c", "Noyau fer Théia"],
    ].map(([c, t]) => `<span class="legend-item"><i class="swatch" style="background:${c}"></i>${t}</span>`).join("");
  } else if (state.colorMode === "temp") {
    box.innerHTML = [
      ["#3b82f6", "1 600 K"],
      ["#f59e0b", "4 800 K"],
      ["#ef4444", "7 500 K"],
      ["#fff7ed", ">10 000 K"],
    ].map(([c, t]) => `<span class="legend-item"><i class="swatch" style="background:${c}"></i>${t}</span>`).join("");
  } else {
    box.innerHTML = [
      ["#1d4ed8", "Lent"],
      ["#06b6d4", "Orbital"],
      ["#facc15", "Éjecta"],
      ["#ff4d6d", "Hyper-vitesse"],
    ].map(([c, t]) => `<span class="legend-item"><i class="swatch" style="background:${c}"></i>${t}</span>`).join("");
  }
}
updateLegend();

document.querySelectorAll(".mode-btn").forEach((btn) => {
  btn.addEventListener("click", () => {
    document.querySelectorAll(".mode-btn").forEach((b) => b.classList.remove("active"));
    btn.classList.add("active");
    state.colorMode = btn.dataset.mode;
    updateLegend();
  });
});

document.querySelectorAll(".preset-btn").forEach((btn) => {
  btn.addEventListener("click", () => {
    document.querySelectorAll(".preset-btn").forEach((b) => b.classList.remove("active"));
    btn.classList.add("active");
    const p = PRESETS[btn.dataset.preset];
    el("in-gamma").value = p.gamma;
    el("in-angle").value = p.angle;
    el("in-vratio").value = p.vratio;
    el("in-core").value = p.core;
    el("in-ksil").value = p.ksil;
    el("in-kfe").value = p.kfe;
    el("in-n").value = p.n;
    el("in-steps").value = p.steps;
    syncOutputs();
    runSimulation();
  });
});

// Camera pan & zoom
canvas.addEventListener("mousedown", (e) => {
  state.dragging = true;
  state.lastMx = e.clientX;
  state.lastMy = e.clientY;
});
window.addEventListener("mouseup", () => { state.dragging = false; });
window.addEventListener("mousemove", (e) => {
  if (!state.dragging) return;
  state.camX += (e.clientX - state.lastMx) / state.zoom;
  state.camY += (e.clientY - state.lastMy) / state.zoom;
  state.lastMx = e.clientX;
  state.lastMy = e.clientY;
});
canvas.addEventListener("wheel", (e) => {
  e.preventDefault();
  const factor = e.deltaY < 0 ? 1.12 : 0.89;
  state.zoom = Math.max(0.03, Math.min(0.9, state.zoom * factor));
}, { passive: false });

// Playback controls
el("btn-play").addEventListener("click", () => {
  state.playing = !state.playing;
  el("btn-play").textContent = state.playing ? "⏸" : "▶";
});
el("btn-reset").addEventListener("click", () => {
  state.frameFloat = 0;
  state.camX = 0;
  state.camY = 0;
});
el("scrub").addEventListener("input", () => {
  state.frameFloat = Number(el("scrub").value);
  state.playing = false;
  el("btn-play").textContent = "▶";
});
el("speed-sel").addEventListener("change", () => {
  state.speed = Number(el("speed-sel").value);
});
el("btn-run").addEventListener("click", runSimulation);

async function runSimulation() {
  const status = el("status-badge");
  const matchBadge = el("match-badge");
  const btn = el("btn-run");
  status.className = "badge badge-busy";
  status.textContent = "Compilation & calcul Kora…";
  matchBadge.classList.add("hidden");
  btn.disabled = true;

  const gamma = Number(el("in-gamma").value);
  const totalN = Number(el("in-n").value);
  const fracTheia = gamma / (1000 + gamma);
  const nTheia = Math.max(16, Math.round(totalN * fracTheia));
  const nEarth = Math.max(40, totalN - nTheia);

  const body = {
    n_earth: nEarth,
    n_theia: nTheia,
    steps: Number(el("in-steps").value),
    stride: 2,
    gamma_pm: gamma,
    angle_deg: Number(el("in-angle").value),
    v_ratio_pm: Number(el("in-vratio").value),
    core_frac_pm: Number(el("in-core").value),
    k_eos_silicate: Number(el("in-ksil").value),
    k_eos_iron: Number(el("in-kfe").value),
    verify_rust: el("in-verify").checked,
  };

  try {
    const res = await fetch("/api/simulate", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    const data = await res.json();
    if (!res.ok) throw new Error(data.error || "Erreur serveur");

    state.sim = data;
    state.frameFloat = 0;
    state.playing = true;
    el("btn-play").textContent = "⏸";
    el("scrub").max = Math.max(0, data.frames.length - 1);
    el("scrub").value = 0;

    // Benchmark table
    const bk = data.bench.kora;
    el("b-k-comp").textContent = bk.compile_ms.toFixed(1) + " ms";
    el("b-k-run").textContent = bk.run_ms.toFixed(1) + " ms";
    el("b-k-ram").textContent = bk.ram_mb.toFixed(2) + " Mo";
    el("b-k-size").textContent = (bk.size_bytes / 1024).toFixed(1) + " Ko";

    if (data.bench.rust) {
      const br = data.bench.rust;
      el("b-r-comp").textContent = br.compile_ms.toFixed(1) + " ms";
      el("b-r-run").textContent = br.run_ms.toFixed(1) + " ms";
      el("b-r-ram").textContent = br.ram_mb.toFixed(2) + " Mo";
      el("b-r-size").textContent = (br.size_bytes / 1024).toFixed(1) + " Ko";
      matchBadge.classList.remove("hidden");
      if (data.bench.exact_match) {
        matchBadge.className = "badge badge-match";
        matchBadge.textContent = `EXACT MATCH (${bk.lines.toLocaleString("fr-FR")} lignes)`;
      } else {
        matchBadge.className = "badge badge-err";
        matchBadge.textContent = "MISMATCH DÉTECTÉ";
      }
    } else {
      el("b-r-comp").textContent = "—";
      el("b-r-run").textContent = "—";
      el("b-r-ram").textContent = "—";
      el("b-r-size").textContent = "—";
    }

    drawTelemetryChart(data.frames);
    status.className = "badge badge-idle";
    status.textContent = `Simulé · ${data.meta.n} corps · ${data.frames.length} frames`;
  } catch (err) {
    status.className = "badge badge-err";
    status.textContent = "Erreur : " + err.message;
  } finally {
    btn.disabled = false;
  }
}

function drawTelemetryChart(frames) {
  const w = chartCanvas.width;
  const h = chartCanvas.height;
  chartCtx.clearRect(0, 0, w, h);
  if (!frames || frames.length < 2) return;

  const tmaxVals = frames.map((f) => f.tmax);
  const minT = Math.min(...tmaxVals);
  const maxT = Math.max(...tmaxVals, minT + 100);

  const diskVals = frames.map((f) => f.m_disk);
  const maxD = Math.max(...diskVals, 100);

  // Subtle grid
  chartCtx.strokeStyle = "rgba(255,255,255,0.06)";
  chartCtx.lineWidth = 1;
  for (let i = 1; i < 4; i++) {
    const y = (h / 4) * i;
    chartCtx.beginPath();
    chartCtx.moveTo(0, y);
    chartCtx.lineTo(w, y);
    chartCtx.stroke();
  }

  // Temperature curve (orange)
  chartCtx.strokeStyle = "#ff8e47";
  chartCtx.lineWidth = 2;
  chartCtx.beginPath();
  frames.forEach((f, i) => {
    const x = (i / (frames.length - 1)) * (w - 8) + 4;
    const y = h - 10 - ((f.tmax - minT) / (maxT - minT)) * (h - 22);
    if (i === 0) chartCtx.moveTo(x, y); else chartCtx.lineTo(x, y);
  });
  chartCtx.stroke();

  // Disk mass curve (cyan)
  chartCtx.strokeStyle = "#4cc9f0";
  chartCtx.lineWidth = 1.8;
  chartCtx.beginPath();
  frames.forEach((f, i) => {
    const x = (i / (frames.length - 1)) * (w - 8) + 4;
    const y = h - 10 - (f.m_disk / maxD) * (h - 22);
    if (i === 0) chartCtx.moveTo(x, y); else chartCtx.lineTo(x, y);
  });
  chartCtx.stroke();

  chartCtx.font = "10px system-ui";
  chartCtx.fillStyle = "#ff8e47";
  chartCtx.fillText(`Tmax ${maxT.toLocaleString("fr-FR")} K`, 6, 12);
  chartCtx.fillStyle = "#4cc9f0";
  chartCtx.fillText("Disque", w - 42, 12);
}

function tempColor(t) {
  const k = Math.max(0, Math.min(1, (t - 1600) / 8000));
  if (k < 0.35) {
    const u = k / 0.35;
    return `rgb(${Math.round(59 + 186 * u)}, ${Math.round(130 + 28 * u)}, ${Math.round(246 - 235 * u)})`;
  }
  if (k < 0.72) {
    const u = (k - 0.35) / 0.37;
    return `rgb(${Math.round(245 - 6 * u)}, ${Math.round(158 - 90 * u)}, ${Math.round(11 + 57 * u)})`;
  }
  const u = (k - 0.72) / 0.28;
  return `rgb(${Math.round(239 + 16 * u)}, ${Math.round(68 + 182 * u)}, ${Math.round(68 + 169 * u)})`;
}

function speedColor(spd) {
  const k = Math.max(0, Math.min(1, spd / 2200));
  if (k < 0.33) return `rgb(30, ${Math.round(90 + k * 3 * 130)}, 240)`;
  if (k < 0.66) return `rgb(${Math.round((k - 0.33) * 3 * 250)}, 210, ${Math.round(240 - (k - 0.33) * 3 * 210)})`;
  return `rgb(255, ${Math.round(210 - (k - 0.66) * 3 * 135)}, ${Math.round(30 + (k - 0.66) * 3 * 80)})`;
}

function matColor(m) {
  if (m === 0) return "#38bdf8"; // Earth mantle
  if (m === 1) return "#fbbf24"; // Earth core
  if (m === 2) return "#fb7185"; // Theia mantle
  return "#ff9f1c";              // Theia core
}

function fmtCompact(v) {
  const av = Math.abs(v);
  if (av >= 1e6) return (v / 1e6).toFixed(2) + "M";
  if (av >= 1e3) return (v / 1e3).toFixed(1) + "k";
  return String(v);
}

function render(now) {
  const dt = Math.min(0.05, (now - state.lastTick) / 1000);
  state.lastTick = now;

  const w = window.innerWidth;
  const h = window.innerHeight;
  ctx.fillStyle = "#04060c";
  ctx.fillRect(0, 0, w, h);

  // Subtle nebula backdrop
  const grad = ctx.createRadialGradient(w * 0.5, h * 0.5, 40, w * 0.5, h * 0.5, Math.max(w, h) * 0.65);
  grad.addColorStop(0, "rgba(24, 38, 72, 0.32)");
  grad.addColorStop(0.55, "rgba(8, 12, 26, 0.14)");
  grad.addColorStop(1, "rgba(4, 6, 12, 0)");
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, w, h);

  // Starfield
  ctx.fillStyle = "#ffffff";
  for (const s of state.stars) {
    ctx.globalAlpha = s.a;
    ctx.beginPath();
    ctx.arc(s.x * w, s.y * h, s.r, 0, Math.PI * 2);
    ctx.fill();
  }
  ctx.globalAlpha = 1;

  if (state.sim && state.sim.frames.length > 0) {
    const frames = state.sim.frames;
    const maxF = frames.length - 1;
    if (state.playing) {
      state.frameFloat += dt * 11 * state.speed;
      if (state.frameFloat > maxF) state.frameFloat = 0;
    }

    const i0 = Math.floor(state.frameFloat);
    const i1 = Math.min(maxF, i0 + 1);
    const t = state.frameFloat - i0;
    const f0 = frames[i0];
    const f1 = frames[i1];
    const { n, r_roche, total_mass } = state.sim.meta;
    const mats = state.sim.mats;
    const masses = state.sim.masses;

    const cx = w * 0.5 + state.camX * state.zoom;
    const cy = h * 0.5 + state.camY * state.zoom;

    // Roche limit ring (2.9 R_earth)
    const rochePx = r_roche * state.zoom;
    ctx.save();
    ctx.strokeStyle = "rgba(76, 201, 240, 0.24)";
    ctx.setLineDash([7, 7]);
    ctx.lineWidth = 1.4;
    ctx.beginPath();
    ctx.arc(cx, cy, rochePx, 0, Math.PI * 2);
    ctx.stroke();
    ctx.setLineDash([]);
    ctx.fillStyle = "rgba(76, 201, 240, 0.65)";
    ctx.font = "11px system-ui";
    ctx.fillText("Limite de Roche (2.9 R⊕)", cx + rochePx * 0.72, cy - rochePx * 0.72);

    // 1 R_earth reference circle
    ctx.strokeStyle = "rgba(255, 255, 255, 0.08)";
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.arc(cx, cy, 950 * state.zoom, 0, Math.PI * 2);
    ctx.stroke();
    ctx.restore();

    // Draw particles with additive glow pass for hot shocked matter
    const p0 = f0.pts;
    const p1 = f1.pts;
    for (let i = 0; i < n; i++) {
      const b = i * 5;
      const x = p0[b] + (p1[b] - p0[b]) * t;
      const y = p0[b + 1] + (p1[b + 1] - p0[b + 1]) * t;
      const vx = p0[b + 2] + (p1[b + 2] - p0[b + 2]) * t;
      const vy = p0[b + 3] + (p1[b + 3] - p0[b + 3]) * t;
      const temp = p0[b + 4] + (p1[b + 4] - p0[b + 4]) * t;

      const sx = cx + x * state.zoom;
      const sy = cy + y * state.zoom;
      const rad = Math.max(2.6, (masses[i] > 15 ? 4.8 : 3.9) * Math.pow(state.zoom / 0.145, 0.55));

      let col;
      if (state.colorMode === "material") col = matColor(mats[i]);
      else if (state.colorMode === "temp") col = tempColor(temp);
      else col = speedColor(Math.hypot(vx, vy));

      if (temp > 5200) {
        ctx.fillStyle = "rgba(255, 145, 70, 0.18)";
        ctx.beginPath();
        ctx.arc(sx, sy, rad * 2.6, 0, Math.PI * 2);
        ctx.fill();
      }

      ctx.fillStyle = col;
      ctx.beginPath();
      ctx.arc(sx, sy, rad, 0, Math.PI * 2);
      ctx.fill();
    }

    // Update HUD telemetry
    el("scrub").value = i0;
    el("lbl-frame").textContent = `Frame ${i0} / ${maxF}`;
    el("lbl-step").textContent = `Pas ${f0.step}`;
    el("lbl-time").textContent = `t = ${(f0.step * 0.45).toFixed(1)} min · Limite de Roche : 2.9 R⊕`;
    el("tel-ek").textContent = fmtCompact(f0.ek);
    el("tel-ep").textContent = fmtCompact(f0.ep);
    el("tel-lz").textContent = fmtCompact(f0.lz);
    el("tel-tmax").textContent = f0.tmax.toLocaleString("fr-FR") + " K";
    const diskPct = total_mass > 0 ? ((f0.m_disk / total_mass) * 100).toFixed(1) : "0.0";
    el("tel-disk").textContent = `${diskPct}% Mₜₒₜ`;
    const corePct = f0.m_disk > 0 ? ((f0.core_disk / f0.m_disk) * 100).toFixed(1) : "0.0";
    el("tel-cdisk").textContent = `${corePct}% Fe`;
  }

  requestAnimationFrame(render);
}

requestAnimationFrame(render);
runSimulation();
