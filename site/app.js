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
  const storyViewport = matchMedia("(min-height: 680px)");
  const limit = value => Math.max(0, Math.min(1, value));
  const motion = $("#motion");
  let reduced = systemReduced.matches;
  let active = -1;
  let frame = 0;
  const state = { enabled:true, clicks:true, mode:"silk" };
  DeskEffects.init($("#effects-layer"));

  function icon(node, name) {
    node.querySelector("use").setAttribute("href", "media/glyphs.svg#" + name);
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
    stage.style.setProperty("--progress",index*100+"%");
    if (!root.classList.contains("scroll-story") && index===3) {
      animate($(".panorama div"),[{translate:"0 0"},{translate:"0 -42%"},{translate:"0 -24%"}],3100);
    }
  }
  let target = null, settle;
  function goFeature(index) {
    select(index);
    if (!root.classList.contains("scroll-story")) return;
    target = index;
    const distance = featureArea.offsetHeight - shell.offsetHeight;
    const top = scrollY + featureArea.getBoundingClientRect().top + distance * index / (features.length-1);
    window.scrollTo({top,behavior:"smooth"});
    clearTimeout(settle);
    settle = setTimeout(()=>{target=null;requestUpdate();},900);
  }
  features.forEach((item,i) => item.querySelector("button").addEventListener("click",()=>goFeature(i)));
  function routeFeature() {
    const index = features.findIndex(item=>"#"+item.id===location.hash);
    if (index>=0) goFeature(index);
  }
  window.addEventListener("hashchange",routeFeature);
  const navigation = all(".links a").map(a=>[a,$(a.hash)]);
  const keys = $(".keyboard");
  const screen = $(".desktop");
  const intro = $(".intro"), sample = $("#selection");
  const track = $(".track");
  const shell = $(".feature-shell");
  const counter = $(".rec-bar b");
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
    if (reduced) return;
    const heroRect=hero.getBoundingClientRect();
    if (heroRect.bottom>0 && wide.matches) {
      const p=limit(-heroRect.top/height);
      intro.style.setProperty("--hero-y", p*100+"px");
      sample.style.setProperty("--float", p*-78+"px");
      sample.style.setProperty("--tilt", p*20+"deg");
      sample.style.setProperty("--turn", p*-22+"deg");
    }
    const box=featureArea.getBoundingClientRect();
    if (box.top<height && box.bottom>0 && storyViewport.matches) {
      const p=limit(-box.top/(box.height-shell.offsetHeight))*(features.length-1);
      const index=Math.round(p);
      if (target===null || target===index) {
        select(index);
        target=null;
      }
      screen.style.setProperty("--parallax",(p-index).toFixed(3));
      screen.style.setProperty("--long-offset",-45*limit(p-2.5)+"%");
      const seconds=String(Math.round(5*limit((p-3.5)*2)));
      if (counter.textContent!==seconds) counter.textContent=seconds;
    }
    const effectsBox=track.getBoundingClientRect();
    if (effectsBox.top<height && effectsBox.bottom>0) {
      trace(limit((height-effectsBox.top)/(height*.46)));
    }
    const keyboard=keys.getBoundingClientRect();
    if (keyboard.top<height && keyboard.bottom>0) {
      keys.style.setProperty("--key-angle",10+34*limit((keyboard.top/height-.12)*1.15)+"deg");
    }
  }
  function requestUpdate() {
    if (!frame) frame=requestAnimationFrame(update);
  }
  window.addEventListener("scroll",()=>{hideTip();requestUpdate();},{passive:true});
  window.addEventListener("resize",requestUpdate);
  for (const event of ["wheel","touchstart"]) {
    window.addEventListener(event,()=>{target=null;},{passive:true});
  }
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
  // Begin drawing when the desktop comes into view, even after a long stay in the hero.
  new IntersectionObserver(([entry])=>{
    stage.classList.toggle("onstage",entry.intersectionRatio>=.28);
  },{threshold:.28}).observe(stage);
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
  $("#ime-switch").addEventListener("click",e=>{
    const english=$(".ime-demo").classList.toggle("english");
    e.currentTarget.setAttribute("aria-checked",!english);
    e.currentTarget.textContent=english ? "EN" : "中";
    $("#ime-text").textContent=english ? " for Mac" : "，屏间";
    animate($(".typing i"),[{scale:".7"},{scale:"1.14"},{scale:"1"}]);
  });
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
    root.classList.toggle("scroll-story",!reduced && storyViewport.matches);
    if (!wide.matches || reduced) {
      for (const node of [intro,sample,screen]) {
        for (const name of ["--hero-y","--float","--tilt","--turn","--parallax","--long-offset"]) node.style.removeProperty(name);
      }
    }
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
  storyViewport.addEventListener("change",applyMotion);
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
