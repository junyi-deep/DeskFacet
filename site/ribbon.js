// Canvas counterpart of snip-core's trail and click painters. This layer never
// captures the pointer or reads from the desktop.
(() => {
  "use strict";

  const colors = {
    silk: ["#62b3ff", "#f89ccb"],
    rainbow: ["#38bdf8", "#4c7dfa", "#8c65f6", "#d960e2", "#ff5a8a"],
    blue: ["#62b3ff", "#62b3ff"],
  };
  const life = 300;
  const ringLife = 450;
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const settings = { enabled: true, clicks: true, mode: "silk" };
  const points = [];
  const rings = [];
  const dirty = [];
  let ctx, controller, demoRun, frame = 0;
  const canDraw = () => ctx && !document.hidden && !reduced.matches;
  const schedule = () => { if (!frame) frame = requestAnimationFrame(paint); };

  function clear() {
    for (const rect of dirty) ctx.clearRect(...rect);
    dirty.length = 0;
  }

  function reset() {
    cancelAnimationFrame(frame);
    frame = 0;
    points.length = 0;
    rings.length = 0;
    demoRun = null;
    clear();
  }

  function resize() {
    reset();
    const { clientWidth: w, clientHeight: h } = ctx.canvas;
    if (!w || !h) return;
    // Cap both density and total memory on very large external displays.
    const ratio = Math.min(devicePixelRatio || 1, 2, Math.sqrt(5000000 / (w * h)));
    ctx.canvas.width = Math.round(w * ratio);
    ctx.canvas.height = Math.round(h * ratio);
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  }

  function move(e) {
    if (!canDraw() || !settings.enabled || !e.isPrimary) return;
    const { clientX: x, clientY: y } = e;
    const now = performance.now();
    const last = points.at(-1);
    if (last) {
      if (now - last.t > life || e.pointerId !== last.id) points.length = 0;
      else if (Math.hypot(x - last.x, y - last.y) < 1) return;
    }
    points.push({ x, y, t: now, id: e.pointerId });
    if (points.length > 72) points.shift();
    if (points.length > 1) schedule();
  }

  function ripple(x, y, t) {
    if (!canDraw() || !settings.clicks) return;
    rings.push({ x, y, t });
    if (rings.length > 8) rings.shift();
    schedule();
  }

  // Sample the same Catmull–Rom curve as the app. Subdivide long jumps while
  // keeping an upper bound on the number of vertices used during fast motion.
  function curve(samples) {
    const path = [samples[0]];
    const budget = Math.floor(380 / samples.length);
    for (let i = 1; i < samples.length; i++) {
      const a = samples[i - 2] ?? samples[0], b = samples[i - 1];
      const c = samples[i], d = samples[i + 1] ?? c;
      const steps = Math.max(2, Math.min(budget, Math.ceil(Math.hypot(c.x - b.x, c.y - b.y) / 6)));
      for (let j = 1; j < steps; j++) {
        const u = j / steps, v = 1 - u;
        const k = u * u * (3 - 2 * u), m = u * v * v / 2, n = u * u * v / 2;
        path.push({
          x: b.x + k * (c.x - b.x) + m * (c.x - a.x) - n * (d.x - b.x),
          y: b.y + k * (c.y - b.y) + m * (c.y - a.y) - n * (d.y - b.y),
          t: b.t + u * (c.t - b.t),
        });
      }
      path.push(c);
    }
    return path;
  }

  function ribbon(samples, now, duration, width) {
    if (samples.length < 2) return;
    const path = curve(samples);
    const head = path.at(-1);
    let left = head.x, right = left, top = head.y, bottom = top;
    let distance = 0, farthest = 0, end = head;
    for (let i = path.length - 1; i >= 0; i--) {
      const p = path[i], a = path[i - 1] ?? p, b = path[i + 1] ?? p;
      left = Math.min(left, p.x);
      top = Math.min(top, p.y);
      right = Math.max(right, p.x);
      bottom = Math.max(bottom, p.y);
      distance += Math.hypot(p.x - b.x, p.y - b.y);
      // When a stroke doubles back its endpoints can coincide.
      const radius = Math.hypot(head.x - p.x, head.y - p.y);
      if (radius > farthest) { farthest = radius; end = p; }
      const dx = b.x - a.x, dy = b.y - a.y;
      const age = Math.max(0, (now - p.t) / duration);
      const taper = Math.min(1, distance / 6, i / 2) * Math.max(0, 1 - age);
      const scale = width * Math.sqrt(taper) / Math.max(1, Math.hypot(dx, dy));
      p.nx = -dy * scale;
      p.ny = dx * scale;
    }
    if (farthest < 2) return;
    dirty.push([left - 16, top - 16, right - left + 32, bottom - top + 32]);

    // One closed surface per glow layer avoids dots at joins and hairline
    // seams between adjacent segments, even at fractional display scales.
    const gradient = ctx.createLinearGradient(head.x, head.y, end.x, end.y);
    const palette = colors[settings.mode];
    palette.forEach((color, i) => gradient.addColorStop(0.85 * i / (palette.length - 1), color));
    gradient.addColorStop(1, palette.at(-1) + "00");
    ctx.fillStyle = gradient;
    const fade = Math.pow(Math.min(1, Math.max(0, 1 - (now - head.t) / duration)), 0.75);
    for (const [size, alpha] of [[2.4, 0.06], [1.55, 0.14], [1, 0.78]]) {
      ctx.globalAlpha = alpha * fade * Math.min(1, farthest / 28);
      ctx.beginPath();
      for (const p of path) ctx.lineTo(p.x + p.nx * size, p.y + p.ny * size);
      for (let i = path.length - 1; i >= 0; i--) {
        const p = path[i];
        ctx.lineTo(p.x - p.nx * size, p.y - p.ny * size);
      }
      ctx.closePath();
      ctx.fill();
    }
  }

  function drawRing({ x, y, t }, now) {
    const progress = (now - t) / ringLife;
    dirty.push([x - 33, y - 33, 66, 66]);
    ctx.strokeStyle = "#1688ff";
    for (const delay of [0, 0.18]) {
      const p = (progress - delay) / (1 - delay);
      if (p < 0) continue;
      ctx.globalAlpha = (1 - p * p) * (delay ? 0.38 : 0.65);
      ctx.lineWidth = 2 - p;
      ctx.beginPath();
      ctx.arc(x, y, 30 * (1 - 0.82 * (1 - p) ** 2), 0, 2 * Math.PI);
      ctx.stroke();
    }
  }

  function drawDemo(now) {
    const { element, start } = demoRun;
    const { left, top, width, height } = element.getBoundingClientRect();
    const elapsed = now - start;
    const sweep = 820, fade = 560;
    if (!element.isConnected || !width || !height || elapsed > sweep + fade) {
      demoRun = null;
      return;
    }
    const samples = [];
    const end = Math.min(sweep, elapsed);
    const begin = Math.max(0, elapsed - fade);
    const count = Math.max(1, Math.ceil((end - begin) / 8));
    for (let i = 0; i <= count; i++) {
      const time = begin + (end - begin) * i / count;
      const u = (1 - Math.cos(Math.PI * time / sweep)) / 2;
      samples.push({
        x: left + width * (0.09 + 0.82 * u),
        y: top + height * (0.5 + 0.25 * Math.sin(2.4 * Math.PI * u - 0.7)),
        t: start + time,
      });
    }
    ribbon(samples, now, fade, 4.5);
    if (settings.clicks && elapsed >= sweep && elapsed < sweep + ringLife) {
      drawRing({ ...samples.at(-1), t: start + sweep }, now);
    }
  }

  function paint() {
    frame = 0;
    clear();
    if (!canDraw()) return;
    const now = performance.now();
    while (points.length && now - points[0].t >= life) points.shift();
    while (rings.length && now - rings[0].t >= ringLife) rings.shift();
    if (demoRun) drawDemo(now);
    ribbon(points, now, life, 3.2);
    for (const ring of rings) drawRing(ring, now);
    if (dirty.length || demoRun) schedule();
  }

  function init(canvas) {
    controller?.abort();
    reset();
    ctx = canvas?.getContext("2d");
    if (!ctx) return;
    resize();
    controller = new AbortController();
    const options = { passive: true, signal: controller.signal };
    window.addEventListener("pointermove", move, options);
    window.addEventListener("pointerdown", e => {
      if (e.isPrimary) ripple(e.clientX, e.clientY, performance.now());
    }, options);
    window.addEventListener("resize", resize, options);
    window.addEventListener("blur", reset, options);
    document.addEventListener("visibilitychange", reset, options);
    document.addEventListener("pointerleave", () => { points.length = 0; }, options);
    reduced.addEventListener("change", reset, options);
  }

  function configure({ enabled, clicks, mode } = {}) {
    if (Object.hasOwn(colors, mode)) settings.mode = mode;
    if (typeof enabled === "boolean") settings.enabled = enabled;
    if (typeof clicks === "boolean") settings.clicks = clicks;
    if (!settings.enabled) {
      points.length = 0;
      demoRun = null;
    }
    if (!settings.clicks) rings.length = 0;
    if (dirty.length) schedule();
  }

  function demo(element) {
    if (!canDraw() || !element?.isConnected) return;
    const start = performance.now();
    if (settings.enabled) {
      demoRun = { element, start };
      schedule();
    } else if (settings.clicks) {
      const { left, top, width, height } = element.getBoundingClientRect();
      ripple(left + width / 2, top + height / 2, start);
    }
  }

  window.DeskEffects = { init, configure, demo };
})();
