// One playhead for both scroll directions. All positions are CSS pixels until
// the final transform into the desktop's perspective.
"use strict";
window.DeskStory = (() => {
  const $ = s => document.querySelector(s);
  const stage = $(".stage"), screen = $(".desktop"), plane = $(".pin-plane");
  const pin = $(".pinned-photo.front"), pinIcon = pin.querySelector(".ico");
  const strokes = pin.querySelectorAll(".markup path");
  const sample = $(".sample"), selection = $("#selection");
  const controls = $(".hero-foot"), scenery = $(".scenery");
  const source = $("#selection canvas"), copy = $(".pinned-photo canvas");
  const layers = Array.from(screen.querySelectorAll(".showcase"));
  const scan = $(".code-scan"), result = $(".code-result");
  const strip = $(".panorama div"), film = $(".recording"), counter = $(".rec-bar b");
  const album = strip.parentElement, thumbnail = strip.querySelector("img:last-of-type");
  const recordBar = $(".rec-bar"), chip = $(".long-chip");
  const clamp = t => Math.max(0,Math.min(1,t));
  const mix = (a,b,t) => a + (b-a)*t;
  function ease(a,b,t) {
    const u = clamp((t-a)/(b-a));
    return u*u*(3-2*u);
  }

  // Mirror only edited frames. No pixel readback, PNG encoding or canvas resize
  // is needed while scrolling. This also works for a local file: preview.
  let dirty = true;
  source.addEventListener("painted",()=>{dirty=true;});
  function mirror() {
    if (!dirty) return;
    if (copy.width!==source.width) copy.width=source.width;
    if (copy.height!==source.height) copy.height=source.height;
    const ctx = copy.getContext("2d");
    ctx.clearRect(0,0,copy.width,copy.height);
    ctx.drawImage(source,0,0);
    dirty=false;
  }

  function pose(layer,opacity,x=0,y=0,z=0,angle=0,scale=1) {
    layer.style.visibility = opacity>0 ? "visible" : "hidden";
    // Opacity on the preserve-3d parent would flatten all its children into
    // the wallpaper as soon as a crossfade starts. Fade the leaves instead.
    layer.style.setProperty("--reveal",opacity);
    if (opacity>0) {
      layer.style.transform = `translate3d(${x}%,${y}%,${z}px) rotateX(${angle}deg) scale(${scale})`;
    }
  }

  function update({box,progress:p,continuous,reduced}) {
    if (box.bottom<0 && !reduced) return;
    // Read positions before changing styles. Measuring the sample and the stage
    // avoids feeding animated transforms back into the next frame's geometry.
    const anchor = sample.getBoundingClientRect();
    const desk = stage.getBoundingClientRect();
    const width = selection.offsetWidth, height = selection.offsetHeight;
    const sw = desk.width, sh = sw/1.58;
    if (!sw || !width || !height) return;
    const sx = anchor.left+selection.offsetLeft+width/2;
    const sy = anchor.top+selection.offsetTop+height/2+scrollY;
    // Leave the toolbar usable on shorter phones before detaching the crop.
    const start = Math.max(0,sy+height/2+86-innerHeight);
    const end = box.top+scrollY + (continuous ? 0 : Math.max(0,desk.top-box.top+sh*.55-innerHeight*.5));
    const t = reduced ? 1 : clamp((scrollY-start)/Math.max(1,end-start));
    // Measure the final photo before applying the scroll transform. The last
    // frame of the strip and the first frame of the recorder share this box.
    const shift = Math.max(0,strip.offsetHeight-album.clientHeight)*ease(2.59,3.30,p);
    const thumbX = album.offsetLeft+album.clientLeft+thumbnail.offsetLeft;
    const thumbY = album.offsetTop+album.clientTop+thumbnail.offsetTop-shift;
    const thumbWidth = thumbnail.offsetWidth, thumbHeight = thumbnail.offsetHeight;
    // Fade the grips while both surfaces are still pixel-aligned. The same
    // handover in reverse avoids a pop when the selection becomes editable.
    const landing = ease(.07,1,t);
    if (!continuous && !reduced) p*=ease(.88,1,t);
    const edit = ease(.14,.86,p);
    const leave = ease(1.23,1.79,p);
    const pinScale = Math.min(sw*.55/width,sh*.56/height);
    const editScale = Math.min(sw*.75/width,sh*.64/height);
    const scale = mix(1,mix(pinScale,editScale,edit),landing)*(1-.23*leave);
    const x = mix(sx-desk.left,sw*mix(.65,.50,edit),landing) - sw*.2*leave;
    const y = mix(sy-start-desk.top,sh*mix(.60,.455,edit)-Math.max(0,end-scrollY),landing)
      - Math.sin(Math.PI*landing)*Math.min(48,sh*.13) - sh*.16*leave;
    const z = (reduced ? 0 : ease(.67,1,t)*mix(84,30,edit)) - leave*60;
    const drift = Math.sin(Math.PI*landing);
    const spin = reduced ? 0 : 5*landing*(1-edit)-5*drift;
    const radius = (1-edit)*landing*Math.min(14,sw*.016);
    const flying = !reduced && t>0;
    const chrome = reduced ? 1 : 1-ease(0,.14,t);
    controls.style.opacity = chrome;
    controls.style.visibility = chrome ? "visible" : "hidden";
    scenery.style.opacity = reduced ? 1 : 1-.85*ease(.04,.48,t);
    if (flying || (reduced && box.top<innerHeight)) mirror();
    selection.classList.toggle("in-flight",flying && t>=.07);
    selection.style.setProperty("--chrome",chrome);
    selection.style.setProperty("--lift-y",flying ? Math.min(190,scrollY-start) + "px" : "0px");
    selection.classList.toggle("detached",flying && t>=.16);
    plane.style.visibility = (flying || reduced) && leave<1 ? "visible" : "hidden";
    stage.style.setProperty("--land",reduced ? 0 : ease(.68,1,t));
    if ((flying || reduced) && leave<1) {
      pin.style.width=width+"px";
      pin.style.height=height+"px";
      pin.style.borderRadius=radius/scale+"px";
      pin.style.opacity=ease(0,.07,t)*(1-leave);
      pin.style.outlineWidth=(2/scale)+"px";
      pin.style.transform=`translate3d(${x}px,${y}px,${z}px) translate(-50%,-50%) rotateX(${-9*drift}deg) rotateY(${-12*drift}deg) rotateZ(${spin}deg) scale(${scale})`;
      pinIcon.style.opacity=ease(.60,.93,t)*(1-edit);
      pinIcon.style.transform=`translateY(-50%) rotate(${30+65*(1-landing)}deg) scale(${1/scale})`;
      strokes[0].style.opacity=ease(.52,.58,p);
      strokes[1].style.opacity=ease(.82,.88,p);
      strokes[0].style.strokeDashoffset=1-ease(.53,.92,p);
      strokes[1].style.strokeDashoffset=1-ease(.83,1.09,p);
    }

    // The last image in the long strip is the first frame of the GIF.
    const ocr = ease(1.26,1.78,p), long = ease(2.24,2.78,p), gif = ease(3.30,3.81,p);
    pose(layers[0],(1-edit)*ease(.51,.93,t),-edit*13,edit*12,0,-8*edit);
    pose(layers[1],ease(.36,.88,p)*(1-leave),0,11*(1-edit)+leave*12);
    pose(layers[2],ocr*(1-long),10*(1-ocr)-long*23,13*(1-ocr),36*(1-ocr+long),15*(1-ocr)-14*long);
    scan.style.setProperty("--scan",15+70*ease(1.52,2.08,p)+"%");
    const read = ease(1.60,2.01,p);
    result.style.opacity=read*ocr*(1-long);
    result.style.transform=`translate3d(0,${22*(1-read)}%,${82*read}px)`;
    pose(layers[3],long*(1-gif),29*(1-long),10*(1-long),0,12*(1-long));
    strip.style.transform=`translateY(${-shift}px)`;
    chip.style.opacity=long*(1-ease(3.08,3.3,p));
    thumbnail.style.opacity=gif>0 ? 0 : 1;
    pose(layers[4],gif>0 ? 1 : 0);
    const recorded = ease(3.63,4,p);
    if (gif>0) {
      Object.assign(film.style,{
        width:mix(thumbWidth,sw*.66,gif)+"px", height:mix(thumbHeight,sh*.53,gif)+"px",
        transform:`translate3d(${mix(thumbX,sw*.17,gif)}px,${mix(thumbY,sh*.21,gif)}px,50px)`,
        borderRadius:gif*1.8+"cqw",
        outlineColor:`rgb(255 67 100 / ${gif})`,
        backgroundPosition:"center "+recorded*100+"%"
      });
      recordBar.style.opacity=ease(3.53,3.82,p);
    }
    const seconds=String(Math.round(recorded*5));
    if (counter.textContent!==seconds) counter.textContent=seconds;
    stage.style.setProperty("--progress",p*100+"%");
  }
  return {update};
})();
