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
    const noTip = await page.locator("button, summary, a:has(svg), .brand").evaluateAll(
      els => els.filter(el => !el.dataset.tip || (!el.textContent.trim() && !el.ariaLabel)).map(el => el.outerHTML));
    assert.deepEqual(noTip, [], "tooltips and accessible names");
    await interactions(page);
  } else if (phone) {
    assert.equal(await page.getAttribute("#hero-download", "href"), "#download");
    await page.locator(".menu").tap();
    await page.locator(".links a[href='#features']").tap();
    await page.locator("#gif h3 button").tap();
    await page.locator("#gif.current").waitFor();
  } else {
    assert(await page.locator("html.still:not(.scroll-story)").count(), "respect system reduced motion");
    assert(await page.locator(".replay").isDisabled());
  }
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
}

async function interactions(page) {
  const click = selector => page.locator(selector).click();
  const visible = selector => page.locator(selector).waitFor();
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
  await click("[data-do=undo]");
  await visible("[data-do=undo][aria-disabled=true]");
  assert(before === await stamp(), "undo must restore the image");
  await click("[data-do=pin]");
  await visible("#floating-pin img");
  assert.equal(await page.getAttribute(".pinned-photo.front img", "src"), before);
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
  await click(".keyboard button:nth-child(2)");
  await visible(".keyboard button:nth-child(2)[aria-pressed=true]");
  await click("#faq details:first-child summary");
  await visible("#faq details[open] p");
  await click("#motion");
  await visible("#motion[aria-pressed=true]");
  await visible(".motion-note");
  assert(await page.locator("#trail-toggle").isDisabled());
  await click("#motion");
  await visible("#motion[aria-pressed=false]");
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
