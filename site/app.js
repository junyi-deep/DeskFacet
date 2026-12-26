"use strict";
(() => {
  const $ = selector => document.querySelector(selector);
  const all = selector => Array.from(document.querySelectorAll(selector));
  const root = document.documentElement;
  const hero = $(".hero");
  const header = $("header");
  const featureArea = $("#features");
  const features = all(".feature");
  const samples = all(".showcase");
  const stage = $(".stage");
  const effects = $("#effects");
  const systemReduced = matchMedia("(prefers-reduced-motion: reduce)");
  const wide = matchMedia("(min-width: 821px) and (min-height: 680px)");
  // The small viewport height does not change as a mobile browser hides its bars.
  const viewport = document.createElement("div");
  viewport.style.cssText="position:fixed;visibility:hidden;width:0;height:100svh;pointer-events:none";
  document.body.append(viewport);
  const limit = value => Math.max(0, Math.min(1, value));
  const motion = $("#motion");
  let reduced = systemReduced.matches;
  let active = -1;
  let frame = 0;
  const state = { enabled:true, clicks:true, mode:"silk" };
  DeskEffects.init($("#effects-layer"));

  function icon(node, name) {
    node.querySelector("use").setAttribute("href", "#df-icon-" + name);
  }
  function label(node,text,tip=text) {
    node.setAttribute("aria-label", text);
    node.dataset.tip = tip;
  }
  function setExpanded(trigger,open) {
    trigger.setAttribute("aria-expanded",open);
  }
  function animate(node, frames, duration=380) {
    if (!reduced) node.animate(frames,{duration,easing:"cubic-bezier(.22,.75,.16,1)"});
  }

  // One tooltip layer for every labelled control, including those inside the modal.
  const tip = $("#tip");
  let owner, timer;
  function hideTip() {
    clearTimeout(timer);
    tip.hidden = true;
    owner = null;
  }
  function showTip(event) {
    const control = event.target.closest("[data-tip]");
    if (!control || control===owner || event.pointerType==="touch") return;
    if (event.type==="focusin" && !control.matches(":focus-visible")) return;
    hideTip();
    owner = control;
    timer = setTimeout(() => {
      if (!control.isConnected) return hideTip();
      const container = control.closest("dialog") || document.body;
      if (tip.parentElement!==container) container.append(tip);
      const b = control.getBoundingClientRect();
      tip.textContent = control.dataset.tip;
      tip.hidden = false;
      const left = b.left+(b.width-tip.offsetWidth)/2;
      tip.style.left = Math.min(innerWidth-tip.offsetWidth-8, Math.max(8,left))+"px";
      tip.style.top = (b.top>tip.offsetHeight+16 ? b.top-tip.offsetHeight-9 : b.bottom+9)+"px";
    },event.type==="focusin" ? 100 : 320);
  }
  document.addEventListener("pointerover",showTip);
  document.addEventListener("focusin",showTip);
  document.addEventListener("pointerout",e=>{ if (owner && !owner.contains(e.relatedTarget)) hideTip(); });
  for(const event of ["pointerdown","focusout","click"]) document.addEventListener(event,hideTip);
  window.addEventListener("blur",hideTip);

  const menu = $(".menu"), choose = $("#choose-os"), osList = $("#os-list");
  function setMenu(open) {
    header.classList.toggle("expanded",open);
    setExpanded(menu,open);
    label(menu,open ? "收起导航" : "展开导航");
    icon(menu,open ? "close" : "menu");
  }
  function setList(open) {
    osList.hidden = !open;
    setExpanded(choose,open);
  }
  menu.addEventListener("click",()=>setMenu(!header.classList.contains("expanded")));
  choose.addEventListener("click",()=>setList(osList.hidden));
  document.addEventListener("click", e=>{
    if (!choose.contains(e.target)) setList(false);
    if (!menu.contains(e.target)) setMenu(false);
  });
  document.addEventListener("focusin", e=>{
    if (!e.target.closest(".download-group")) setList(false);
    if (!header.contains(e.target)) setMenu(false);
  });
  document.addEventListener("keydown", e=>{
    if (e.key!=="Escape") return;
    hideTip();
    if (header.classList.contains("expanded")) {setMenu(false);menu.focus();}
    if (!osList.hidden) {setList(false);choose.focus();}
  });
  all("details").forEach(item=>item.addEventListener("toggle",()=>{
    item.querySelector("summary").dataset.tip = item.open ? "收起解答" : "展开解答";
  }));

  // Each stop can be reached by normal scrolling, by its heading or by a deep link.
  function select(index) {
    if (active===index) return;
    active = index;
    features.forEach((item,i)=>{
      const selected = i===index;
      item.classList.toggle("current",selected);
      samples[i].classList.toggle("visible",selected);
      setExpanded(item.querySelector("button"),selected);
      item.querySelector(".description").inert = !selected;
    });
    $(".stage-index span").textContent = String(index+1).padStart(2,"0");
  }
  function goFeature(index) {
    if (!root.classList.contains("scroll-story")) {
      select(index);
      requestUpdate();
      return;
    }
    const distance = featureArea.offsetHeight - shell.offsetHeight;
    const top = scrollY + featureArea.getBoundingClientRect().top + distance * index / (features.length-1);
    window.scrollTo({top,behavior:"smooth"});
  }
  features.forEach((item,i) => item.querySelector("button").addEventListener("click",()=>goFeature(i)));
  function routeFeature() {
    const index = features.findIndex(item=>"#"+item.id===location.hash);
    if (index>=0) goFeature(index);
  }
  window.addEventListener("hashchange",routeFeature);
  const navigation = all(".links a").map(a=>[a,$(a.hash)]);
  const keys = $(".keyboard");
  const keycaps = Array.from(keys.querySelectorAll("button"));
  const intro = $(".intro");
  const track = $(".track");
  const shell = $(".feature-shell");
  const heading = $(".feature-heading");
  const wave = $("#wave");
  const length = wave.getTotalLength();
  function trace(progress) {
    const point = wave.getPointAtLength(progress * length);
    track.style.setProperty("--pointer-x",100*point.x/650+"%");
    track.style.setProperty("--pointer-y",100*point.y/370+"%");
    track.style.setProperty("--sweep", (1-progress).toFixed(3));
  }
  function update() {
    frame = 0;
    const height = innerHeight;
    header.classList.toggle("scrolled",scrollY>24);
    for (const [link,element] of navigation) {
      const r=element.getBoundingClientRect();
      if (r.top<height*.36 && r.bottom>height*.36) link.setAttribute("aria-current","location");
      else link.removeAttribute("aria-current");
    }
    const box=featureArea.getBoundingClientRect();
    const continuous=root.classList.contains("scroll-story");
    const progress=continuous ? limit(-box.top/(box.height-shell.offsetHeight))*(features.length-1) : active;
    if (continuous && box.top<height && box.bottom>0) select(Math.round(progress));
    const arrival=limit(1-box.top/hero.offsetHeight);
    intro.style.setProperty("--hero-y",(!reduced && wide.matches ? arrival*95 : 0)+"px");
    heading.style.setProperty("--heading",continuous ? limit((arrival-.915)/.085) : 1);
    DeskStory.update({box,progress,continuous,reduced});
    DeskClipboard.update(reduced);
    DeskIme.update(reduced);
    if (reduced) return;
    const effectsBox=track.getBoundingClientRect();
    if (effectsBox.top<height && effectsBox.bottom>0) {
      trace(limit((height-effectsBox.top)/(height*.46)));
    }
    const keyboard=keys.parentElement.getBoundingClientRect();
    if (keyboard.top<height && keyboard.bottom>0) {
      const travel=limit((height-keyboard.top)/Math.min(height*.58,keyboard.height));
      keys.style.setProperty("--key-angle",10+32*(1-travel)+"deg");
      keycaps.forEach((key,i)=>{
        const u=limit(1-(travel-i*.055)/.61);
        key.style.setProperty("--rise",u*u*68+"px");
      });
    }
  }
  function requestUpdate() {
    if (!frame) frame=requestAnimationFrame(update);
  }
  window.addEventListener("scroll",()=>{hideTip();requestUpdate();},{passive:true});
  window.addEventListener("resize",requestUpdate);
  $("#selection canvas").addEventListener("painted", ()=>{
    if (scrollY>0 || reduced) requestUpdate();
  });
  new ResizeObserver(requestUpdate).observe(stage);
  // Only nearby surfaces tilt. The stage stays readable at its extremes.
  function tilt(el) {
    el.addEventListener("pointermove",e=>{
      if (reduced || e.pointerType!=="mouse") return;
      const rect=el.getBoundingClientRect();
      el.style.setProperty("--rx",(0.5-(e.clientY-rect.top)/rect.height)*12+"deg");
      el.style.setProperty("--ry",((e.clientX-rect.left)/rect.width-.5)*16+"deg");
    });
    el.addEventListener("pointerleave",()=>{
      el.style.removeProperty("--rx");
      el.style.removeProperty("--ry");
    });
  }
  tilt(stage);
  tilt($(".play-field"));
  const reveal = new IntersectionObserver(entries=>{
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      entry.target.classList.remove("wait");
      reveal.unobserve(entry.target);
    }
  },{threshold:.08});
  all(".lift").forEach(el=>{el.classList.add("wait");reveal.observe(el);});

  function configureEffects(preview=false) {
    DeskEffects.configure({...state,enabled:!reduced&&state.enabled,clicks:!reduced&&state.clicks});
    effects.dataset.mode=state.mode;
    $(".track g").style.opacity=state.enabled ? "1" : ".1";
    $(".motion-note").hidden=!reduced;
    $("#trail-toggle").setAttribute("aria-checked",!reduced && state.enabled);
    $("#click-toggle").setAttribute("aria-checked",!reduced && state.clicks);
    for (const toggle of all(".effect-switches button")) toggle.disabled=reduced;
    all(".modes button").forEach(b=>b.setAttribute("aria-pressed",b.dataset.color===state.mode));
    $(".replay").disabled=reduced || (!state.clicks && !state.enabled);
    if (preview && !reduced) DeskEffects.demo(track);
  }
  $(".replay").addEventListener("click",()=>DeskEffects.demo(track));
  all(".modes button").forEach(b=>b.addEventListener("click",()=>{
    state.mode=b.dataset.color;
    state.enabled=true;
    configureEffects(true);
  }));
  $("#trail-toggle").addEventListener("click",()=>{state.enabled=!state.enabled;configureEffects(state.enabled);});
  $("#click-toggle").addEventListener("click",()=>{state.clicks=!state.clicks;configureEffects(state.clicks);});
  keys.addEventListener("click",event=>{
    const button=event.target.closest("button");
    if (!button) return;
    keys.querySelectorAll("button").forEach(b=>b.setAttribute("aria-pressed",button===b));
    $(".key-info h3").textContent=button.dataset.tip;
    $(".key-info p").textContent=button.dataset.help;
    animate($(".key-info"),[{opacity:0,translate:"0 6px"},{opacity:1,translate:"0 0"}]);
  });

  // The reel and still-image viewer share the same native, focus-trapping dialog.
  const viewer=$("#viewer"), player=$(".viewer-inner"), slide=$(".slide");
  const trigger=$("#play-toggle"), chapters=$(".chapters");
  const images=features.map(item=>item.querySelector("[data-preview]"));
  let returnFocus, chapter=0, playing=false, elapsed=0, lastTick=0, ticker;
  const duration=5500;
  function tick(now) {
    if (!playing) return;
    elapsed += Math.min(now-lastTick,100);
    lastTick=now;
    if (elapsed>=duration) {
      if (chapter===images.length-1) {
        elapsed=duration;
        chapters.style.setProperty("--elapsed",1);
        return play(false);
      }
      showChapter(chapter+1);
    }
    chapters.style.setProperty("--elapsed",elapsed/duration);
    ticker=requestAnimationFrame(tick);
  }
  function play(enable) {
    playing=enable;
    cancelAnimationFrame(ticker);
    if (playing) {
      if (elapsed>=duration) showChapter(0);
      lastTick=performance.now();
      ticker=requestAnimationFrame(tick);
    }
    player.classList.toggle("paused",!enable);
    icon(trigger,enable?"pause":"play");
    label(trigger,enable?"暂停演示":"播放演示");
  }
  function display(link,title) {
    const img=new Image();
    img.alt=link.dataset.alt;
    img.src=link.href;
    slide.replaceChildren(img);
    $(".viewer-top h3").textContent=title;
  }
  function showChapter(index) {
    chapter=(index+images.length)%images.length;
    elapsed=0;
    chapters.style.setProperty("--elapsed",0);
    display(images[chapter],features[chapter].querySelector("button").getAttribute("aria-label")
      +" · "+images[chapter].dataset.alt);
    Array.from(chapters.children).forEach((el,i)=>{
      if (i===chapter) el.setAttribute("aria-current","step");
      else el.removeAttribute("aria-current");
    });
  }
  images.forEach((link,i)=>{
    const button=document.createElement("button");
    label(button,link.dataset.alt);
    button.addEventListener("click",()=>showChapter(i));
    chapters.append(button);
  });
  $("#watch").addEventListener("click",e=>{
    returnFocus=e.currentTarget;
    player.classList.add("tour","playing");
    showChapter(0);
    viewer.showModal();
    play(!reduced);
  });
  all("[data-preview]").forEach(link=>link.addEventListener("click",event=>{
    if (event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    returnFocus=link;
    player.classList.remove("tour","playing");
    display(link,link.dataset.alt);
    viewer.showModal();
  }));
  trigger.addEventListener("click",()=>play(!playing));
  $("#next-slide").addEventListener("click",()=>showChapter(chapter+1));
  viewer.addEventListener("keydown",e=>{
    if (!player.classList.contains("tour")) return;
    if (e.key==="ArrowLeft"||e.key==="ArrowRight") {
      e.preventDefault();
      showChapter(chapter+(e.key==="ArrowLeft"?-1:1));
    }
  });
  $(".viewer-top .close").addEventListener("click",()=>viewer.close());
  viewer.addEventListener("click",event=>{if(event.target===viewer) viewer.close();});
  viewer.addEventListener("close",()=>{
    play(false);
    hideTip();
    slide.replaceChildren();
    returnFocus?.focus({preventScroll:true});
  });

  let preference;
  try {preference=localStorage.getItem("deskfacet.motion");} catch { /* private browsing */ }
  function applyMotion() {
    reduced=systemReduced.matches || preference==="reduce";
    root.classList.toggle("still",reduced);
    root.classList.toggle("scroll-story",!reduced && viewport.offsetHeight>=640);
    motion.setAttribute("aria-pressed",reduced);
    motion.querySelector("span").textContent=systemReduced.matches?"已跟随系统减少动效":reduced?"开启动效":"减少动效";
    motion.disabled=systemReduced.matches;
    if (reduced) {
      trace(1);
      if (playing) play(false);
    }
    configureEffects();
    requestUpdate();
  }
  motion.addEventListener("click",()=>{
    preference=reduced?"full":"reduce";
    try { localStorage.setItem("deskfacet.motion",preference); } catch { /* keep the in-memory preference */ }
    applyMotion();
  });
  wide.addEventListener("change",applyMotion);
  new ResizeObserver(()=>requestAnimationFrame(applyMotion)).observe(viewport);
  systemReduced.addEventListener("change",applyMotion);
  select(0);
  applyMotion();
  routeFeature();

  // Accept only the exact package URL for this product, repository and tag.
  const repo="junyi-deep/DeskFacet";
  const releases="https://github.com/"+repo+"/releases/";
  // iPad can report MacIntel, and Windows laptops can have touchscreens.
  const mobile = /iPhone|iPod|iPad|Android|Mobile/i.test(navigator.userAgent)
    || (/Mac/.test(navigator.platform) && navigator.maxTouchPoints>0);
  const platform = mobile ? "" : /Mac/.test(navigator.platform)
    ? "macos" : /Win/.test(navigator.platform) ? "windows" : "";
  if (platform) {
    const button=$("#hero-download");
    const name=platform==="macos"?"macOS":"Windows";
    button.dataset.platform=platform;
    button.href=releases+"latest";
    button.querySelector("span").textContent="下载 "+name+" 版";
    button.dataset.tip=platform==="macos"?"适用于 Apple Silicon 的 Mac":"适用于 Windows AMD64";
    icon(button,platform==="macos"?"apple":"windows");
  }
  async function resolveDownloads() {
    const controller = new AbortController();
    const timeout=setTimeout(()=>controller.abort(),4000);
    try {
      const response=await fetch("https://api.github.com/repos/"+repo+"/releases/latest",{signal:controller.signal});
      if (!response.ok) return;
      const release=await response.json();
      const tag=release?.tag_name;
      if (!Array.isArray(release?.assets) || !/^v\d+\.\d+\.\d+$/.test(tag) || release.draft || release.prerelease) return;
      $("[data-release]").textContent=tag+" 现已发布";
      $(".news").href=releases+"tag/"+tag;
      for (const [os,arch,ext] of [["macos","macos-arm64",".dmg"],["windows","win-amd64",".zip"]]) {
        for (const variant of ["","_unsigned"]) {
          const name="DeskFacet_"+tag.slice(1)+"_"+arch+variant+ext;
          const url=releases+"download/"+tag+"/"+name;
          if (!release.assets.some(asset=>asset?.name===name && asset.browser_download_url===url)) continue;
          all("[data-platform="+os+"]").forEach(link=>link.href=url);
          if (os==="macos") $(".sign-note").hidden=!variant;
          break;
        }
      }
    } catch { /* Keep the official release page links as the offline fallback. */ }
    finally {clearTimeout(timeout);}
  }
  resolveDownloads();
})();
