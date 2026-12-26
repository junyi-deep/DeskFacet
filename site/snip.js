// This sandbox crops only bundled landscape images. No screen access is needed.
(() => {
  "use strict";
  const $ = selector => document.querySelector(selector);
  const scene = $(".scenery"), photo = $("#wallpaper"), frame = $("#selection");
  const sample = $(".sample"), canvas = $("#selection canvas"), ctx = canvas.getContext("2d");
  const bar = $(".tools"), pin = $("#floating-pin"), toast = $("#toast");
  const scenes = [["peak","雪山晨曦"], ["coast","海岸灯塔"], ["air","山谷热气球"]];
  const tools = [...bar.querySelectorAll("[data-tool]")];
  const undo = bar.querySelector("[data-do=undo]");
  const clamp = (x, a, b) => Math.min(Math.max(a,x), b);
  let index = 0, tool = "move", guide, drag, shape, toastTimer, drawFrame;
  const drawings = scenes.map(() => []);
  for (const edge of ["nw","n","ne","e","se","s","sw","w"]) {
    const grip = document.createElement("i");
    grip.dataset.edge = edge;
    $(".handles").append(grip);
  }

  function notify(message) {
    clearTimeout(toastTimer);
    toast.textContent = message;
    toast.classList.add("show");
    toastTimer = setTimeout(() => toast.classList.remove("show"), 2400);
  }

  // Store marks in image pixels, including when the selection moves or shrinks.
  function paint(mark) {
    const [a,b] = mark.points, x = a.x, y = a.y;
    const dx = b.x - x, dy = b.y - y;
    ctx.beginPath();
    ctx.lineWidth = 5;
    ctx.lineCap = ctx.lineJoin = "round";
    ctx.strokeStyle = ctx.fillStyle = "#ff3f50";
    switch (mark.type) {
      case "rect": ctx.rect(x,y,dx,dy); break;
      case "circle":
        ctx.ellipse(x + dx/2, y + dy/2, Math.abs(dx/2), Math.abs(dy/2), 0, 0, 2*Math.PI);
        break;
      case "arrow": {
        const angle = Math.atan2(dy,dx);
        const len = Math.min(23, Math.hypot(dx,dy) * .6);
        ctx.moveTo(x,y);
        ctx.lineTo(b.x,b.y);
        for (const d of [-.48,.48]) {
          ctx.moveTo(b.x,b.y);
          ctx.lineTo(b.x - len*Math.cos(angle+d),b.y - len*Math.sin(angle+d));
        }
        break;
      }
      case "pen":
        ctx.moveTo(x,y);
        for (const p of mark.points) ctx.lineTo(p.x,p.y);
        break;
    }
    ctx.stroke();
  }

  function draw() {
    drawFrame = 0;
    if (!guide || !photo.naturalWidth || !photo.complete) return;
    const {x,y,w,h,scale,ox,oy} = guide;
    const left = Math.round((x+ox)/scale), top = Math.round((y+oy)/scale);
    const width = Math.round(w/scale), height = Math.round(h/scale);
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }
    ctx.setTransform(1,0,0,1,-left,-top);
    ctx.drawImage(photo,0,0);
    for (const mark of drawings[index]) paint(mark);
    if (shape) paint(shape);
    $(".size-label").textContent = width + " × " + height + " px";
    undo.setAttribute("aria-disabled", !drawings[index].length);
    canvas.dispatchEvent(new Event("painted"));
  }
  function requestDraw() {
    if (!drawFrame) drawFrame = requestAnimationFrame(draw);
  }
  function place() {
    const {x,y,w,h,area} = guide;
    Object.assign(frame.style, {left:x+"px", top:y+"px", width:w+"px", height:h+"px"});
    const offset = Math.min(area.width-x-w, Math.max(0, bar.offsetWidth-x-w));
    frame.style.setProperty("--toolbar-x", offset+"px");
    requestDraw();
  }

  function layout() {
    if (!photo.naturalWidth) return;
    const area = sample.getBoundingClientRect();
    const sky = scene.getBoundingClientRect();
    const scale = Math.max(sky.width/photo.naturalWidth, sky.height/photo.naturalHeight);
    const compact = matchMedia("(max-width: 820px)").matches;
    const excess = photo.naturalWidth*scale - sky.width;
    const inset = Math.min(excess, .7*excess + (compact ? sky.width*.2 : 0));
    const focus = [.215,.31,.412][index];
    const surplus = photo.naturalHeight*scale - sky.height;
    const skyCrop = clamp(photo.naturalHeight*scale*focus - sky.height*(index===0 ? .24 : .36),0,surplus);
    photo.style.objectPosition = -inset+"px "+(-skyCrop)+"px";
    const w = area.width * (compact ? .93 : .94);
    const h = area.height * (compact ? .65 : .46);
    const x = (area.width-w)/2;
    const y = area.height * (compact ? .09 : .21);
    const maxY = area.height - (compact ? 65 : 140);
    const minY = compact ? 11 : Math.max(117, area.height * .14);
    const next = { x,y,w,h,area,scale,ox:area.left+inset,oy:area.top-sky.top+skyCrop,minY,maxY };
    if (guide?.moved) {
      const sx = area.width/guide.area.width, sy = area.height/guide.area.height;
      next.w = Math.min(area.width, Math.max(Math.min(area.width,240),guide.w*sx));
      next.h = Math.min(maxY-minY, Math.max(110,guide.h*sy));
      next.x = clamp(guide.x*sx,0,area.width-next.w);
      next.y = clamp(guide.y*sy,minY,maxY-next.h);
      next.moved = true;
    }
    guide = next;
    place();
  }
  const resize = new ResizeObserver(()=>requestAnimationFrame(layout));
  resize.observe(sample);
  resize.observe(scene);
  photo.addEventListener("load", layout);
  layout();

  function adjust(start,edge,dx,dy) {
    const {x,y,w,h,minY,maxY,area} = start;
    const minW = Math.min(area.width*.7,240);
    if (!edge) {
      guide.x = clamp(x+dx,0,area.width-w);
      guide.y = clamp(y+dy,minY,maxY-h);
    } else {
      if (edge.includes("w")) {
        guide.x = clamp(x+dx,0,x+w-minW);
        guide.w = x+w-guide.x;
      }
      if (edge.includes("n")) {
        guide.y = clamp(y+dy,minY,y+h-110);
        guide.h = y+h-guide.y;
      }
      if (edge.includes("e")) guide.w = clamp(w+dx,minW,area.width-x);
      if (edge.includes("s")) guide.h = clamp(h+dy,110,maxY-y);
    }
    guide.moved = true;
    place();
  }
  function inPhoto(event) {
    const rect = canvas.getBoundingClientRect();
    const {x,y,ox,oy,scale} = guide;
    return {x:(x+ox)/scale + (event.clientX-rect.left)*canvas.width/rect.width,
      y:(y+oy)/scale + (event.clientY-rect.top)*canvas.height/rect.height};
  }

  frame.addEventListener("pointerdown", event => {
    if (!guide || drag || !event.isPrimary || event.button || bar.contains(event.target)) return;
    frame.focus({preventScroll:true});
    frame.classList.add("touched");
    const edge = event.target.dataset.edge;
    if (event.pointerType==="touch" && tool==="move" && !edge && !event.target.closest(".size-label")) return;
    frame.setPointerCapture(event.pointerId);
    drag = { id:event.pointerId,x:event.clientX,y:event.clientY,start:{...guide},edge };
    if (!edge && tool!=="move") {
      const point = inPhoto(event);
      shape = {type:tool, points:[point,point]};
    }
  });
  frame.addEventListener("pointermove", event => {
    if (event.pointerId !== drag?.id) return;
    if (shape) {
      if (shape.type === "pen") shape.points.push(inPhoto(event));
      else shape.points[1] = inPhoto(event);
      requestDraw();
    } else adjust(drag.start,drag.edge,event.clientX-drag.x,event.clientY-drag.y);
  });
  function finish(event) {
    if (drag?.id !== event.pointerId) return;
    if (event.type === "pointerup" && shape && shape.points[0] !== shape.points.at(-1)) {
      const history = drawings[index];
      if (history.length >= 80) history.shift();
      history.push(shape);
    }
    drag = shape = null;
    requestDraw();
  }
  frame.addEventListener("pointerup",finish);
  frame.addEventListener("lostpointercapture",finish);

  function choose(button) {
    tool = button.dataset.tool;
    frame.classList.toggle("drawing",tool!=="move");
    $(".size-label").dataset.hint = tool==="move" ? "拖动选区或边框试试" : "在框内拖动绘制"+button.getAttribute("aria-label");
    frame.classList.add("touched");
    tools.forEach(el => el.setAttribute("aria-pressed", el===button));
  }
  function keepPin(x,y) {
    pin.style.left = clamp(x, 6, innerWidth-pin.offsetWidth-6)+"px";
    pin.style.top = clamp(y, 6, innerHeight-pin.offsetHeight-6)+"px";
  }
  let pinTrigger;
  function openPin(source,trigger,origin,title) {
    pinTrigger = trigger;
    pinImage.width = source.naturalWidth || source.width;
    pinImage.height = source.naturalHeight || source.height;
    pinImage.getContext("2d").drawImage(source,0,0);
    pinImage.setAttribute("aria-label",title+"，拖动或按方向键移动");
    const rect = origin.getBoundingClientRect();
    pin.hidden = false;
    if (source===canvas) {
      keepPin(Math.min(rect.left-80,innerWidth*.46), Math.min(rect.bottom-25,innerHeight*.58));
    } else {
      keepPin(innerWidth-pin.offsetWidth-24,88);
      if (!document.documentElement.classList.contains("still")) {
        const x=rect.left+rect.width/2-pin.offsetLeft-pin.offsetWidth/2;
        const y=rect.top+rect.height/2-pin.offsetTop-pin.offsetHeight/2;
        pin.animate([{transform:`translate(${x}px,${y}px) scale(.65) rotate(-4deg)`},{transform:"none"}],
          {duration:420,easing:"cubic-bezier(.2,.76,.17,1)"});
      }
    }
    pinImage.focus({ preventScroll:true });
    notify("已贴在网页上，拖动可移动");
  }
  const pinImage = pin.querySelector("canvas");
  window.DeskPin = {open:openPin,notify};
  window.addEventListener("resize", () => {
    if (!pin.hidden) keepPin(pin.offsetLeft,pin.offsetTop);
  });
  let grab;
  pinImage.addEventListener("pointerdown", e => {
    if (e.button || !e.isPrimary) return;
    pinImage.setPointerCapture(e.pointerId);
    grab = {x:e.clientX-pin.offsetLeft,y:e.clientY-pin.offsetTop};
  });
  pinImage.addEventListener("pointermove", e => {
    if (grab && pinImage.hasPointerCapture(e.pointerId)) keepPin(e.clientX-grab.x,e.clientY-grab.y);
  });
  function closePin() {
    pin.hidden = true;
    pinImage.width = pinImage.height = 0;
    pinTrigger?.focus({preventScroll:true});
    pinTrigger = null;
  }
  pin.querySelector("button").addEventListener("click",closePin);
  const keys = {ArrowLeft:[-1,0],ArrowRight:[1,0],ArrowUp:[0,-1],ArrowDown:[0,1]};
  pin.addEventListener("keydown",e=>{
    if (e.key==="Escape") closePin();
    if (!Object.hasOwn(keys,e.key)) return;
    e.preventDefault();
    const [x,y]=keys[e.key];
    keepPin(pin.offsetLeft+x*12,pin.offsetTop+y*12);
  });

  async function action(name) {
    if (!guide || !photo.complete) return;
    if (drawFrame) { cancelAnimationFrame(drawFrame); draw(); }
    if (name==="undo") {
      drawings[index].pop();
      requestDraw();
    } else if (name==="pin") openPin(canvas,bar.querySelector("[data-do=pin]"),canvas,"风景贴图");
    else if (name==="save") {
      const link = document.createElement("a");
      try { link.href = canvas.toDataURL(); }
      catch { return notify("浏览器限制本地文件导出，请在官网中下载选区"); }
      link.download = "DeskFacet-"+scenes[index][0]+".png";
      link.click();
    } else if (name==="copy") {
      try {
        if (!navigator.clipboard?.write || !window.ClipboardItem) return notify("请下载选区图片");
        const png = new Promise((resolve,reject)=>canvas.toBlob(blob=>blob ? resolve(blob) : reject()));
        await navigator.clipboard.write([new ClipboardItem({"image/png":png})]);
        notify("已复制选区图片");
      } catch { notify("浏览器未允许复制，请下载选区图片"); }
    }
  }
  bar.addEventListener("click", event => {
    const button = event.target.closest("button");
    if (!button || drag) return;
    if (button.dataset.tool) choose(button);
    else action(button.dataset.do);
  });
  frame.addEventListener("keydown",e=>{
    if (drag || !guide || e.altKey) return;
    if (Object.hasOwn(keys,e.key)) {
      e.preventDefault();
      const [x,y]=keys[e.key];
      adjust({...guide},e.shiftKey ? "se" : "", x*guide.scale,y*guide.scale);
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase()==="z") {
      e.preventDefault();
      action("undo");
    } else if (!e.metaKey && !e.ctrlKey) {
      const pos = ["1","2","3","5","6"].indexOf(e.key);
      if (pos >= 0) choose(tools[pos]);
      if (e.key.toLowerCase()==="p") action("pin");
    }
  });

  let request = 0;
  function switchScene(step) {
    const target = (request+step+scenes.length)%scenes.length;
    request = target;
    const next = new Image();
    next.src = "media/"+scenes[target][0]+".webp";
    next.decode().then(() => {
      if (request!==target) return;
      index = target;
      photo.src = next.src;
      $(".scene-label").textContent = scenes[index][1];
      $(".scene-count b").textContent = "0"+(index+1);
      frame.classList.remove("touched");
      if (!document.documentElement.classList.contains("still")) {
        photo.animate([{opacity:.35,scale:"1.04"},{opacity:1,scale:"1"}],{duration:600,easing:"cubic-bezier(.22,.75,.15,1)"});
        canvas.animate([{opacity:.1,transform:"rotateY(24deg)"},{opacity:1,transform:"none"}],{duration:480,easing:"ease-out"});
      }
    }).catch(()=>{ request=index; notify("场景加载失败，请稍后再试"); });
  }
  document.querySelectorAll("[data-scene]").forEach(b=>b.addEventListener("click",()=>switchScene(Number(b.dataset.scene))));
})();
