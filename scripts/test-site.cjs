// Run after python3 scripts/build-site.py with playwright-core on NODE_PATH.
// Uses installed Chrome, BROWSER_PATH or BROWSER=webkit. No user profile or real downloads.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { chromium, webkit, devices } = require("playwright-core");

const root = fs.realpathSync(path.resolve(__dirname, "../dist/site"));
const repo = process.env.GITHUB_REPOSITORY || "junyi-deep/DeskFacet";
const mount = "/" + repo.split("/")[1] + "/";
const releases = "https://github.com/" + repo + "/releases/";
const api = "https://api.github.com/repos/" + repo + "/releases/latest";
const types = { html: "text/html", css: "text/css", js: "text/javascript",
  svg: "image/svg+xml", png: "image/png", jpg: "image/jpeg", webp: "image/webp" };
const server = http.createServer((req, res) => {
  try {
    const url = new URL(req.url, "http://localhost");
    if (req.method !== "GET" || !url.pathname.startsWith(mount)) throw Error();
    const file = fs.realpathSync(path.resolve(root, url.pathname.slice(mount.length) || "index.html"));
    if (!file.startsWith(root + path.sep)) throw Error();
    const data = fs.readFileSync(file);
    res.writeHead(200, { "Content-Type": types[path.extname(file).slice(1)] || "application/octet-stream" });
    res.end(data);
  } catch {
    res.writeHead(404).end();
  }
});

const tag = "v8.6.4";
const asset = suffix => {
  const name = "DeskFacet_" + tag.slice(1) + "_" + suffix;
  return { name, browser_download_url: releases + "download/" + tag + "/" + name };
};
const mac = asset("macos-arm64.dmg"), win = asset("win-amd64_unsigned.zip");
const fixtures = {
  normal: [asset("macos-arm64_unsigned.dmg"), win, mac],
  unsafe: [{ ...mac, browser_download_url: releases + "download/v1.0.0/other.dmg" },
    { ...win, browser_download_url: "https://example.org/" + win.name }],
};

async function check(browser, mode) {
  const origin = "http://127.0.0.1:" + server.address().port;
  const phone = mode === "mobile";
  const page = await browser.newPage({ acceptDownloads: false,
    ...(phone ? devices["iPhone 13"] : { viewport: { width: 1440, height: 900 } }),
    reducedMotion: mode === "normal" || phone ? "no-preference" : "reduce" });
  const errors = [];
  page.setDefaultTimeout(6000);
  page.on("pageerror", error => errors.push(error.message));
  page.on("response", r => { if (r.status() >= 400) errors.push(r.url()); });
  let requested = false;
  await page.route("**/*", route => {
    const url = route.request().url();
    if (url.startsWith(origin + mount)) return route.continue();
    if (url !== api) { errors.push(url); return route.abort(); }
    requested = true;
    if (mode === "offline") return route.abort("failed");
    return route.fulfill({ json: { tag_name: tag, html_url: releases + "tag/" + tag, assets: phone ? fixtures.normal : fixtures[mode] },
      headers: { "Access-Control-Allow-Origin": "*" } });
  });
  await page.goto(origin + mount, { waitUntil: "networkidle" });
  assert.deepEqual(errors, []);
  assert(requested, "latest release lookup");
  for (const [os, file] of Object.entries({ macos: mac, windows: win })) {
    const links = await page.locator("[data-platform=" + os + "]").evaluateAll(els => els.map(e => e.href));
    assert(links.length >= 2, "platform links for " + os);
    for (const href of links) assert.equal(href, mode === "normal" || phone ? file.browser_download_url : releases + "latest");
  }
  if (mode === "normal") {
    assert((await page.textContent(".news [data-release]")).includes(tag));
    await checkTips(page);
    await interactions(page);
  } else if (phone) {
    assert.equal(await page.getAttribute("#hero-download", "href"), "#download");
    await page.locator(".menu").tap();
    await page.locator(".links a[href='#features']").tap();
    await page.locator("#gif h3 button").tap();
    await page.locator("#gif.current").waitFor();
    // Wait for the last animated navigation to settle, even on WebKit where
    // the compositor can keep moving after the final feature is highlighted.
    await page.evaluate(() => new Promise(resolve => {
      let lastY = scrollY, stable = 0;
      const deadline = performance.now() + 4000;
      function check() {
        const end = document.querySelector("#features").getBoundingClientRect().bottom;
        const arrived = !document.documentElement.classList.contains("scroll-story") ||
          Math.abs(end - document.querySelector(".feature-shell").offsetHeight) < 2;
        stable = arrived && scrollY === lastY ? stable + 1 : 0;
        lastY = scrollY;
        if (stable >= 3 || performance.now() > deadline) resolve();
        else requestAnimationFrame(check);
      }
      check();
    }));
  } else {
    assert(await page.locator("html.still:not(.scroll-story)").count(), "respect system reduced motion");
    assert(await page.locator(".replay").isDisabled());
  }
  if (mode !== "offline") await clipboardDemo(page, mode);
  if (mode !== "offline" && !phone) {
    for (const width of [1440, 1024, 768, 390, 320]) {
      await page.setViewportSize({ width, height: 820 });
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
      assert(overflow <= 0, "horizontal overflow at " + width + "px: " + overflow);
      const keypadRatio = await page.locator(".keyboard").evaluate(el => el.offsetWidth / el.offsetHeight);
      assert(keypadRatio > 1.8 && keypadRatio < 2, "keypad geometry at " + width + "px");
      if (mode === "normal" && width === 390) await scrollStory(page);
    }
  }
  assert.deepEqual(errors, []);
  await page.close();
  console.log("Passed:", mode);
}

async function checkTips(scope) {
  const noTip = await scope.locator("button, summary, a:has(svg), .brand").evaluateAll(
    els => els.filter(el => !el.dataset.tip || (!el.textContent.trim() && !el.ariaLabel)).map(el => el.outerHTML));
  assert.deepEqual(noTip, [], "tooltips and accessible names");
}

async function clipboardDemo(page, mode) {
  const section = page.locator("#clipboard");
  const search = section.locator("#clip-search");
  const rows = section.locator("#clip-list .clip-item:visible");
  const preview = section.locator("#clip-preview");
  const pin = page.locator("#floating-pin");
  const phone = mode === "mobile";
  const activate = target => phone ? target.tap() : target.click();
  // Test explicit writes without granting either browser access to host data.
  await page.evaluate(() => {
    window.writes = [];
    Object.defineProperty(navigator, "clipboard", { value: {
      async writeText(value) { window.writes.push(value); },
      async write([item]) {
        const png = await item.getType("image/png");
        const image = await createImageBitmap(png);
        window.writes.push([png.type, image.width, image.height]);
        image.close();
      },
    } });
  });
  const scrollToScene = async fraction => {
    await section.evaluate((el, f) => scrollTo({
      top: scrollY + el.getBoundingClientRect().top - innerHeight * f, behavior: "instant",
    }), fraction);
    // WebKit may deliver the scroll event after the next animation frame.
    const frame = await page.waitForFunction(f => {
      const el = document.querySelector("#clipboard");
      const progress = parseFloat(getComputedStyle(el).getPropertyValue("--clip-progress"));
      const top = el.getBoundingClientRect().top;
      if (Math.abs(top - innerHeight * f) > 2) return;
      const expected = document.documentElement.classList.contains("still") ? 1 :
        Math.min(1, (innerHeight - top) / (innerHeight * .9));
      if (Math.abs(progress - expected) > .0001) return;
      return { progress, preview: el.querySelector("#clip-preview").dataset.id };
    }, fraction);
    return frame.jsonValue();
  };
  const start = await scrollToScene(.94);
  const end = await scrollToScene(.08);
  if (mode === "unsafe") {
    assert.equal(start.progress, 1);
    assert.deepEqual(start, end, "reduced motion keeps the clipboard scene still");
  } else {
    assert(end.progress > start.progress && end.preview !== start.preview, "scroll advances the preview");
    const reversed = await scrollToScene(.94);
    assert.equal(reversed.preview, start.preview, "clipboard scroll reverses");
    assert(Math.abs(reversed.progress - start.progress) < .005);
    await scrollToScene(.08);
  }
  await search.fill("没有这个示例-4739");
  await section.locator("#clip-empty").waitFor();
  assert.equal(await rows.count(), 0);
  assert(await section.locator("#clip-pin").isDisabled());
  await search.fill("图片");
  await rows.nth(2).waitFor();
  assert.equal(await rows.count(), 3);
  const ids = await rows.evaluateAll(els => els.map(el => el.dataset.id));
  const expectPreview = async index => {
    await preview.waitFor();
    assert.equal(await preview.getAttribute("data-id"), ids[index], "matching preview content");
    assert.equal(await section.locator(".clip-item.is-active").getAttribute("data-id"), ids[index]);
    assert.equal(await preview.locator(".clip-art img").getAttribute("src"),
      await rows.nth(index).locator(".clip-thumb img").getAttribute("src"));
  };
  const eye = rows.first().locator(".clip-eye");
  if (!phone) {
    await eye.hover();
    await page.locator("#tip").waitFor();
    assert.equal(await page.textContent("#tip"), await eye.getAttribute("data-tip"));
    assert(await preview.isHidden(), "hovering only shows the tooltip");
  }
  await activate(eye);
  await expectPreview(0);
  await checkTips(section);
  if (phone) {
    await activate(section.locator("#clip-next"));
    await expectPreview(1);
    await activate(section.locator("#clip-prev"));
    await expectPreview(0);
    await activate(section.locator("#clip-close-preview"));
  } else {
    for (const [key, index] of [["ArrowDown", 1], ["ArrowUp", 0], ["ArrowUp", 2]]) {
      await page.keyboard.press(key);
      await expectPreview(index);
    }
    await page.keyboard.press("Escape");
  }
  await preview.waitFor({ state: "hidden" });
  await activate(rows.nth(1).locator(".clip-select"));
  await expectPreview(1);
  await scrollToScene(.94);
  await scrollToScene(.08);
  await expectPreview(1);
  assert.equal(await search.inputValue(), "图片", "scrolling preserves user input");
  await activate(section.locator("#clip-pin"));
  await pin.locator("canvas").waitFor();
  const name = await preview.locator(".clip-caption strong").textContent();
  assert((await pin.locator("canvas").getAttribute("aria-label")).includes(name), "pins the selected image");
  await activate(pin.locator(".close"));
  await pin.waitFor({ state: "hidden" });
  assert.deepEqual(await page.evaluate(() => window.writes), [], "preview and pin never write to the clipboard");
  await activate(section.locator("#clip-copy"));
  await page.waitForFunction(() => window.writes.length === 1);
  assert.deepEqual(await page.evaluate(() => window.writes[0]), ["image/png", 1672, 941]);
  await search.fill("");
  const available = rows.filter({ has: page.locator(".clip-star[aria-pressed=false]") }).first();
  const id = await available.getAttribute("data-id");
  await activate(available.locator(".clip-star"));
  await activate(section.locator("#clip-favorites"));
  const favorite = section.locator(`.clip-item[data-id="${id}"]`);
  await activate(favorite.locator(".clip-star[aria-pressed=true]"));
  await favorite.waitFor({ state: "hidden" });
  await activate(section.locator("#clip-history"));
  await favorite.locator(".clip-star[aria-pressed=false]").waitFor();
  if (phone) return;

  await search.fill("旅行");
  await rows.first().waitFor();
  assert.equal(await rows.count(), 1);
  await search.press("Enter");
  await activate(section.locator("#clip-copy"));
  assert.equal(await page.evaluate(() => window.writes[1]), await preview.locator(".clip-text").textContent());
  await search.press("F3");
  await pin.locator("canvas").waitFor();
  assert((await pin.locator("canvas").getAttribute("aria-label")).includes("旅行"), "F3 pins selected text");
  await pin.locator(".close").click();
  await search.fill("2078f5");
  await search.press("Enter");
  await activate(section.locator("#clip-copy"));
  assert.equal(await page.evaluate(() => window.writes[2]), "#2078F5");
  await search.fill("image");
  await rows.nth(2).waitFor();
  const active = section.locator(".clip-item.is-active");
  const selected = await active.getAttribute("data-id");
  await page.locator("header .brand").press("ArrowDown");
  assert.equal(await active.getAttribute("data-id"), selected, "outside arrows leave the list alone");
}

async function scrollStory(page) {
  for (const index of [0, 1, 2, 3, 4, 2, 0]) {
    await page.evaluate(i => {
      const area = document.querySelector("#features");
      const travel = area.offsetHeight - document.querySelector(".feature-shell").offsetHeight;
      scrollTo({ top: area.offsetTop + travel * i / 4, behavior: "instant" });
    }, index);
    await page.waitForFunction(i => document.querySelectorAll(".feature button")[i].ariaExpanded === "true" &&
      document.querySelectorAll(".showcase")[i].classList.contains("visible"), index);
    const visible = await page.locator(".stage").evaluate(stage => {
      const rect = stage.getBoundingClientRect();
      return rect.top >= 0 && rect.bottom <= innerHeight && rect.width > 0;
    });
    assert(visible, "visible sticky desktop at step " + index);
  }
  const states = await page.evaluate(async () => {
    const area = document.querySelector("#features");
    const travel = area.offsetHeight - document.querySelector(".feature-shell").offsetHeight;
    const cursor = document.querySelector(".code-scan");
    const clip = document.querySelector(".panorama div");
    const photo = document.querySelector(".recording");
    const states = [];
    for (const p of [1.65,2,2.7,3.2,3.5,4,3.5,3.2,2.7,2,1.65]) {
      scrollTo({top:area.offsetTop+travel*p/4,behavior:"instant"});
      await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
      states.push([
        cursor.style.getPropertyValue("--scan"),
        clip.style.transform,
        photo.parentElement.style.visibility==="visible" ? photo.style.width : null,
        document.querySelector(".rec-bar b").textContent,
      ]);
    }
    return states;
  });
  assert.deepEqual(states.slice(0,5),states.slice(6).reverse(),"reverse scrolling retraces the same frames");
  assert.notEqual(states[0][0],states[1][0],"OCR scan");
  assert.notEqual(states[2][1],states[3][1],"long capture scroll");
  assert(parseFloat(states[4][2])<parseFloat(states[5][2]),"recording expands from the last photo");
  assert.equal(states[5][3],"5");
}

async function interactions(page) {
  const click = selector => page.locator(selector).click();
  const visible = selector => page.locator(selector).waitFor();
  // Wait for the two entrance transforms before targeting a stationary pointer.
  await page.evaluate(()=>Promise.all(
    [...document.querySelectorAll("#selection, .tools, .actions")].flatMap(
      el=>el.getAnimations().map(animation=>animation.finished))));
  await click("#choose-os");
  await visible("#os-list");
  await click("#choose-os");
  await page.locator("[data-tool=rect]").hover();
  await visible("#tip");
  await click("[data-tool=rect]");
  const canvas = page.locator("#selection canvas");
  const box = await canvas.boundingBox();
  const stamp = () => canvas.evaluate(c => c.toDataURL());
  const before = await stamp();
  await page.mouse.move(box.x + box.width * .25, box.y + box.height * .33);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * .68, box.y + box.height * .7, { steps: 10 });
  await page.mouse.up();
  await visible("[data-do=undo]:not([aria-disabled=true])");
  assert(before !== await stamp(), "rectangle must change the selected pixels");
  await handoff(page);
  await click("[data-do=undo]");
  await visible("[data-do=undo][aria-disabled=true]");
  assert(before === await stamp(), "undo must restore the image");
  await click("[data-do=pin]");
  await visible("#floating-pin canvas");
  assert.equal(await page.locator("#floating-pin canvas").evaluate(c=>c.toDataURL()), before);
  await page.keyboard.press("ArrowLeft");
  const left = await page.locator("#floating-pin").evaluate(el => el.offsetLeft);
  await page.keyboard.press("ArrowRight");
  assert.equal(await page.locator("#floating-pin").evaluate(el => el.offsetLeft), left + 12);
  await click("#floating-pin .close");
  await page.locator("#floating-pin").waitFor({ state: "hidden" });
  await page.locator("#selection").focus();
  const width = await canvas.evaluate(c => c.width);
  await page.keyboard.press("Shift+ArrowLeft");
  await page.waitForFunction(w => document.querySelector("#selection canvas").width === w - 1, width);
  await handoff(page);
  const scene = await page.textContent(".scene-label");
  await click("[data-scene='1']");
  await page.waitForFunction(old => document.querySelector(".scene-label").textContent !== old, scene);

  await click("#watch");
  await visible("#viewer[open]");
  const title = await page.textContent("#viewer h3");
  await click("#next-slide");
  await page.waitForFunction(old => document.querySelector("#viewer h3").textContent !== old, title);
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => !document.querySelector("#viewer").open && document.activeElement.id === "watch");
  await scrollStory(page);
  await click("#ocr h3 button");
  await visible("#ocr h3 button[aria-expanded=true]");
  await click("[data-color=rainbow]");
  await visible("[data-color=rainbow][aria-pressed=true]");
  await click("#ime-switch");
  await visible("#ime-switch[aria-checked=false]");
  await click("#ime-caps");
  await click("#ime-anchor");
  await visible("#ime.english.caps.pointer");
  assert.equal(await page.textContent(".ime-status"), "英文 · 三角形 · 鼠标旁");
  await click("#ime [data-preview]");
  await visible("#viewer[open]");
  await page.keyboard.press("Escape");
  await click(".keyboard button:nth-child(2)");
  await visible(".keyboard button:nth-child(2)[aria-pressed=true]");
  await click("#faq details:first-child summary");
  await visible("#faq details[open] p");
  await click("#motion");
  await visible("#motion[aria-pressed=true]");
  await visible(".motion-note");
  assert(await page.locator("#trail-toggle").isDisabled());
  assert.equal(await page.textContent("#ime-text"), "HELLO, ALPS");
  await click("#motion");
  await visible("#motion[aria-pressed=false]");
}

// Forward and backward scrubbing must keep the original crop intact. Never
// click the pin button to populate the animation in these checks.
async function handoff(page) {
  const move = ratio => page.evaluate(async t => {
    const area = document.querySelector("#features");
    scrollTo({top:area.offsetTop*t,behavior:"instant"});
    await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
    const el = document.querySelector(".pinned-photo.front");
    const rect = el.getBoundingClientRect();
    return [rect.x,rect.y,rect.width,rect.height,getComputedStyle(el).visibility];
  },ratio);
  const original = await page.locator("#selection canvas").evaluate(c=>c.toDataURL());
  const middle = await move(.53);
  assert.equal(middle[4],"visible");
  assert.equal(await page.locator(".front canvas").evaluate(c=>c.toDataURL())===original,true,"same edited crop in flight");
  const end = await move(1);
  assert(end[2]>0 && end[2]<middle[2],"crop settles into a smaller pin");
  const back = await move(.53);
  for (let i=0;i<4;i++) assert(Math.abs(middle[i]-back[i])<2,"same geometry when reversing");
  await move(0);
  assert(await page.locator("#selection canvas").isVisible());
  assert.equal(await page.locator("#selection canvas").evaluate(c=>c.toDataURL())===original,true,"return preserves pixels");
}

server.listen(0, "127.0.0.1", async () => {
  let browser;
  try {
    const executablePath = process.env.BROWSER_PATH;
    browser = process.env.BROWSER === "webkit" ? await webkit.launch() :
      await chromium.launch(executablePath ? { executablePath } : { channel: "chrome" });
    console.log(browser.browserType().name(), browser.version());
    for (const mode of ["normal", "mobile", "unsafe", "offline"]) await check(browser, mode);
  } catch (error) {
    console.error(error);
    process.exitCode = 1;
  } finally {
    server.close();
    await browser?.close();
  }
});
