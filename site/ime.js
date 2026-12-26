"use strict";
// A local, illustrated example. No keyboard hooks, accessibility or IME access.
window.DeskIme = (() => {
  const section = document.querySelector("#ime");
  const stage = section.querySelector(".ime-stage");
  const mouse = section.querySelector(".ime-mouse");
  const text = section.querySelector("#ime-text");
  const status = section.querySelector(".ime-status");
  const language = section.querySelector("#ime-switch");
  const caps = section.querySelector("#ime-caps");
  const anchor = section.querySelector("#ime-anchor");
  let progress = 1, reduced = false;
  const clamp = value => Math.max(0, Math.min(1, value));

  function paint() {
    const english = section.classList.contains("english");
    const uppercase = section.classList.contains("caps");
    const line = english ? (uppercase ? "HELLO, ALPS" : "hello, Alps") : "早安，雪山";
    const visible = line.slice(0, Math.round(clamp((progress-.1)/.84)*line.length));
    if (text.textContent!==visible) text.textContent=visible;
    // Move the mouse across the photo as the caption is written, in either direction.
    stage.style.setProperty("--pitch",(1-progress)*19+"deg");
    stage.style.setProperty("--pointer-x",15+65*progress+"%");
    stage.style.setProperty("--pointer-y",40-17*Math.sin(progress*Math.PI)+7*progress+"%");
  }
  function update(still) {
    const box = stage.getBoundingClientRect();
    if (still!==reduced) stopTracking();
    reduced=still;
    if (!still && (box.top>=innerHeight || box.bottom<=0)) return;
    const t = still ? 1 : clamp((innerHeight-box.top)/Math.min(innerHeight*.44,box.height*.9));
    const next = t*t*(3-2*t);
    if (progress===next) return;
    progress=next;
    paint();
  }
  function stopTracking() {
    mouse.classList.remove("tracking");
    mouse.style.removeProperty("left");
    mouse.style.removeProperty("top");
  }
  function toggle(option) {
    const enabled = section.classList.toggle(option);
    if (option==="pointer") stopTracking();
    if (option==="english") language.setAttribute("aria-checked",!enabled);
    else (option==="caps" ? caps : anchor).setAttribute("aria-pressed",enabled);
    status.textContent = [
      section.classList.contains("english") ? "英文" : "中文",
      section.classList.contains("caps") ? "三角形" : "圆点",
      section.classList.contains("pointer") ? "鼠标旁" : "文本光标下方",
    ].join(" · ");
    paint();
  }
  language.addEventListener("click",()=>toggle("english"));
  caps.addEventListener("click",()=>toggle("caps"));
  anchor.addEventListener("click",()=>toggle("pointer"));
  stage.addEventListener("pointermove",event=>{
    if (reduced || event.pointerType!=="mouse" || !section.classList.contains("pointer")) return;
    const rect = stage.getBoundingClientRect();
    mouse.classList.add("tracking");
    mouse.style.left=event.clientX-rect.left+"px";
    mouse.style.top=event.clientY-rect.top+"px";
  });
  stage.addEventListener("pointerleave",stopTracking);
  return { update };
})();
