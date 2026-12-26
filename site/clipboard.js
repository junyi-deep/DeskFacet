"use strict";
// Only the bundled examples enter this picker. Search, selection and favorites
// stay in this document, independent of the desktop application.
window.DeskClipboard = (() => {
  const section = document.querySelector("#clipboard");
  const $ = selector => section.querySelector(selector);
  const search = $("#clip-search"), list = $("#clip-list"), empty = $("#clip-empty");
  const preview = $("#clip-preview"), art = $(".clip-art"), rest = $("#clip-rest");
  const history = $("#clip-history"), favorites = $("#clip-favorites");
  const toggle = $("#clip-toggle"), pin = $("#clip-pin"), status = $("#clip-status");
  const records = [
    {id:"air", name:"山谷热气球", photo:true},
    {id:"notes", name:"旅行手记 · 拍摄清单", text:"旅行手记 · 拍摄清单\n\n06:30　山顶看日出\n10:00　沿海公路，灯塔远景\n17:30　山谷里的热气球"},
    {id:"coast", name:"海岸灯塔", photo:true},
    {id:"color", name:"海湾蓝", text:"#2078F5", color:true},
    {id:"peak", name:"雪山晨曦", photo:true}
  ];
  const saved = new Set(["notes"]);
  const stacked = matchMedia("(max-width:800px)");
  let starred = false, opened = true, manual = false, still = false;
  let results = records, current = records[0], lastProgress = -1;
  stacked.addEventListener("change",()=>{lastProgress=-1;});
  const shortcut = /Mac/.test(navigator.platform) ? "⌘P" : "Ctrl+P";
  const template = $("#clip-row");
  const meta = item => item.photo ? "图片 · 1672 × 941" : item.color ? item.text : "文本 · "+item.text.length+" 字";
  function describe(button, name, tip=name) {
    button.setAttribute("aria-label",name);
    button.dataset.tip = tip;
  }
  function animate(node, from) {
    if (still) return;
    node.getAnimations().filter(anim=>anim.id==="clip-change").forEach(anim=>anim.cancel());
    node.animate([from,{opacity:1,transform:"none"}],
      {id:"clip-change",duration:265,easing:"cubic-bezier(.2,.75,.17,1)"});
  }

  // Keep the actual buttons mounted so that keyboard focus survives filtering
  // and switching the adjacent preview.
  for (const item of records) {
    const row = item.row = template.content.firstElementChild.cloneNode(true);
    row.dataset.id = item.id;
    const thumb = row.querySelector(".clip-thumb");
    if (item.photo) {
      const image = item.image = new Image();
      image.src = "media/"+item.id+".webp";
      image.alt = "";
      thumb.replaceChildren(image);
    } else if (item.color) {
      thumb.replaceChildren();
      thumb.style.backgroundColor = item.text;
    }
    row.querySelector("strong").textContent=item.name;
    row.querySelector("small").textContent=meta(item);
    item.select=row.querySelector(".clip-select");
    item.eye=row.querySelector(".clip-eye");
    item.star=row.querySelector(".clip-star");
    describe(item.select,"预览"+item.name,"查看"+item.name);
    item.search=[item.name,item.text,meta(item),item.photo?"image":""].join(" ").toLowerCase();
    item.select.addEventListener("click",()=>reveal(item));
    item.eye.addEventListener("click",()=>item===current && opened ? closePreview() : reveal(item));
    item.star.addEventListener("click",()=>favorite(item));
    item.content=makeContent(item);
    list.append(row);
  }
  function makeContent(item) {
    const content = item.photo ? item.image.cloneNode() : document.createElement("div");
    if (item.photo) {
      content.alt=item.name;
    } else if (item.color) {
      content.className="clip-swatch";
      content.style.backgroundColor=item.text;
      content.textContent=item.text;
    } else {
      content.className="clip-text";
      content.textContent=item.text;
    }
    return content;
  }
  function show(item, direction) {
    const changed=preview.dataset.id!==item.id;
    if (manual && changed) {
      art.replaceChildren(item.content);
      animate(item.content,{opacity:.4,transform:"translateY("+direction*10+"px) scale(.98)"});
    }
    preview.dataset.id=item.id;
    $(".clip-caption strong").textContent=item.name;
    $(".clip-caption small").textContent=(results.indexOf(item)+1)+" / "+results.length;
  }
  function reveal(item) {
    choose(item,true);
    if (stacked.matches && preview.getBoundingClientRect().bottom>innerHeight) {
      preview.scrollIntoView({block:"nearest",behavior:still?"instant":"smooth"});
    }
  }
  function choose(item,open,direction=0) {
    const wasOpen=!preview.hidden;
    current=item;
    opened=Boolean(item && open);
    for (const entry of records) {
      const active=entry===item, viewed=active && opened;
      const added=saved.has(entry.id);
      entry.content.inert=!active;
      entry.row.classList.toggle("is-active",active);
      entry.select.setAttribute("aria-pressed",active);
      entry.eye.setAttribute("aria-expanded",viewed);
      describe(entry.eye,(viewed?"收起预览":"预览")+ " · "+entry.name,
        (viewed?"收起预览":"打开预览")+" · "+shortcut);
      entry.star.setAttribute("aria-pressed",added);
      describe(entry.star,(added?"移出常用":"加入常用")+" · "+entry.name,added?"移出常用":"加入常用");
    }
    toggle.disabled=pin.disabled=!item;
    toggle.setAttribute("aria-expanded",opened);
    describe(toggle,opened?"收起预览":"打开预览",(opened?"收起预览":"打开预览")+" · "+shortcut);
    $("#clip-prev").disabled=$("#clip-next").disabled=results.length<2;
    preview.hidden=!opened;
    rest.hidden=opened;
    if (opened) {
      show(item,direction);
      if (!wasOpen && manual) animate(preview,{opacity:.2,transform:"translateX(-12px) scale(.94)"});
    } else {
      delete preview.dataset.id;
      $("#clip-open").hidden=!item;
      $("#clip-rest p").textContent=item ? item.name : "选中图文后，可以在这里预览";
    }
    if (manual) status.textContent=item ? item.name+"，第 "+(results.indexOf(item)+1)+" 条，共 "+results.length+" 条" : empty.textContent;
  }
  function filter() {
    const query=search.value.trim().toLowerCase();
    results=records.filter(item=>(!starred || saved.has(item.id)) && item.search.includes(query));
    for (const item of records) item.row.hidden=!results.includes(item);
    $("#clip-clear").hidden=!search.value;
    history.setAttribute("aria-pressed",!starred);
    favorites.setAttribute("aria-pressed",starred);
    empty.hidden=results.length>0;
    empty.textContent=query?"没有匹配的内容，换个关键词试试":"点按历史记录旁的图钉，即可加入常用";
    choose(results[0],false);
  }
  function favorite(item) {
    const remove=saved.has(item.id);
    if (remove) saved.delete(item.id);
    else saved.add(item.id);
    $("#clip-favorites span").textContent=saved.size;
    if (starred) {
      filter();
      (current?.star || favorites).focus({preventScroll:true});
    } else {
      choose(item,opened);
      animate(item.star.querySelector("svg"),{opacity:.55,transform:"rotate(-28deg) scale(.6)"});
    }
    status.textContent=item.name+(remove?"已移出常用":"已加入常用");
  }
  function move(delta) {
    if (!results.length) return;
    const n=results.length;
    const next=results[(results.indexOf(current)+delta+n)%n];
    const inList=list.contains(document.activeElement);
    choose(next,opened,delta);
    if (inList) next.select.focus({preventScroll:true});
  }
  function closePreview() {
    choose(current,false);
    current?.select.focus({preventScroll:true});
  }
  search.addEventListener("input",filter);
  $("#clip-clear").addEventListener("click",()=>{
    search.value="";
    filter();
    search.focus({preventScroll:true});
  });
  history.addEventListener("click",()=>{starred=false;filter();});
  favorites.addEventListener("click",()=>{starred=true;filter();});
  $("#clip-prev").addEventListener("click",()=>move(-1));
  $("#clip-next").addEventListener("click",()=>move(1));
  $("#clip-close-preview").addEventListener("click",closePreview);
  $("#clip-open").addEventListener("click",()=>{reveal(current);current.select.focus({preventScroll:true});});
  toggle.addEventListener("click",()=>opened ? choose(current,false) : reveal(current));

  function textImage(item) {
    const canvas=document.createElement("canvas");
    canvas.width=860;
    canvas.height=item.color?360:470;
    const ctx=canvas.getContext("2d");
    ctx.fillStyle=item.color ? item.text : "#f6f9ff";
    ctx.fillRect(0,0,canvas.width,canvas.height);
    ctx.fillStyle=item.color ? "#fff" : "#13223a";
    ctx.textAlign=item.color ? "center" : "left";
    const lines=item.text.split("\n");
    lines.forEach((line,i)=>{
      ctx.font=item.color ? "600 78px monospace" : (i===0?"600 52px":"42px")+" system-ui";
      ctx.fillText(line,item.color ? canvas.width/2 : 56,item.color?202:96+i*73);
    });
    return canvas;
  }
  async function place() {
    const item=current, trigger=document.activeElement;
    if (!item) return;
    try {
      if (item.photo && !item.image.naturalWidth) await item.image.decode();
      if (item!==current) return;
      DeskPin.open(item.image || textImage(item),trigger,opened?art:item.select,item.name);
    } catch { DeskPin.notify("示例图片尚未载入，请稍后再试"); }
  }
  function png(image) {
    const canvas=document.createElement("canvas");
    canvas.width=image.naturalWidth;
    canvas.height=image.naturalHeight;
    canvas.getContext("2d").drawImage(image,0,0);
    return new Promise((resolve,reject)=>canvas.toBlob(b=>b ? resolve(b) : reject()));
  }
  // No read access or automatic paste. Only an explicit copy click writes data.
  $("#clip-copy").addEventListener("click",async ()=>{
    if (!current) return;
    try {
      if (current.photo) {
        if (!navigator.clipboard?.write || !window.ClipboardItem) throw Error();
        await navigator.clipboard.write([new ClipboardItem({"image/png":png(current.image)})]);
      } else await navigator.clipboard.writeText(current.text);
      DeskPin.notify("已复制到剪贴板");
    } catch { DeskPin.notify("未能复制，请在官网中允许浏览器写入剪贴板"); }
  });
  pin.addEventListener("click",place);
  section.addEventListener("keydown",event=>{
    if (event.isComposing || event.altKey || event.shiftKey) return;
    const key=event.key;
    if (event.ctrlKey || event.metaKey) {
      if (key.toLowerCase()!=="p" || !current) return;
      if (!event.repeat) choose(current,!opened);
    } else if (key==="Escape" && opened) closePreview();
    else if (key==="ArrowUp" || key==="ArrowDown") move(key==="ArrowUp" ? -1 : 1);
    else if (key==="F3" && current) { if (!event.repeat) place(); }
    else if (key==="Enter" && event.target===search && current) reveal(current);
    else return;
    event.preventDefault();
  });
  // Keyboard and pointer activity take ownership of the demo. Keep ordinary
  // vertical swipes available to the page, including those starting on a row.
  function takeOver() {
    if (manual) return;
    manual=true;
    section.classList.add("clip-interactive");
    art.replaceChildren(current.content);
  }
  section.addEventListener("focusin",takeOver);
  section.addEventListener("input",takeOver,true);
  section.addEventListener("click",event=>{
    takeOver();
    const button=event.target.closest("button");
    if (button) button.focus({preventScroll:true});
  },true);

  // One vertical strip for the opening sequence. The row highlight and its
  // preview use the same fractional index, including when scrolling backwards.
  const sequence=records.slice(0,3);
  sequence.forEach((item,index)=>{
    item.content.style.setProperty("--slot",index);
    art.append(item.content);
  });
  function ramp(value,start,end) {
    const t=Math.max(0,Math.min(1,(value-start)/(end-start)));
    return t*t*(3-2*t);
  }
  function update(reduced) {
    still=reduced;
    const travel=reduced ? 1.25 : Math.max(0,Math.min(1.25,(innerHeight-section.getBoundingClientRect().top)/(innerHeight*.9)));
    if (lastProgress===travel) return;
    lastProgress=travel;
    section.style.setProperty("--clip-progress",Math.min(1,travel));
    if (manual) return;
    // Scrubbing only moves the highlight and preview. It never adds favorites,
    // moves focus, writes the clipboard or creates desktop pins.
    const cursor=stacked.matches ? ramp(travel,.87,1.04)+ramp(travel,1.06,1.24)
      : ramp(travel,.675,.82)+ramp(travel,.845,.995);
    section.style.setProperty("--clip-index",cursor);
    const item=sequence[Math.round(cursor)];
    if (item!==current) choose(item,true);
  }
  $("#clip-favorites span").textContent=saved.size;
  choose(current,true);
  return {update};
})();
