# DeskFacet 屏间官网

[项目官网](https://junyi-deep.github.io/DeskFacet/)

官网通过 GitHub Pages 发布。页面由原生 HTML、CSS、JavaScript 和本地素材组成。3D 桌面、指针、键帽用 CSS 透视与独立图层绘制，滚动使用浏览器默认行为。

## 体验路径

- 在首屏切换雪山、灯塔和热气球，拖动选区或八个手柄，在图中画矩形、椭圆、箭头或手绘。选区获得焦点后可按方向键移动，按住 Shift 改变尺寸。使用 1、2、3、5、6 切换工具，按 P 贴图，按 ⌘Z 或 Ctrl+Z 撤销。贴图可拖动或用方向键移动，按 Esc 关闭。
- 向下滚动时，首屏当前选区带着已绘制的标注直接落在立体桌面上，上滑可回到原位置继续编辑。无需点击图钉。手动点击图钉会额外创建独立的网页贴图。触屏上可在移动工具下竖向滑动页面，拖动尺寸标签可移动选区。
- 从贴图继续向下依次演示标注、OCR、长截图和 GIF。滚动可倒放，点击章节也可以直接跳转。低于 640 CSS 像素的视口和减少动态效果模式使用手动切换。演示中的识别、拼接和录制为示意动画，点击「查看实拍」可查看原生应用截图。
- 在[快捷剪贴板](https://junyi-deep.github.io/DeskFacet/#clipboard)里搜索「图片」，点眼睛打开预览，再用 ↑ / ↓ 或预览下方的按钮循环查看结果。点图钉加入常用，在「常用」里再次点图钉可移除。点「贴图」或在演示内按 F3，就能把图片、文字或色值贴到网页上。拖动贴图可换位置，按 Esc 关闭。
- 在「特效体验」中切换柔光、彩虹和单色，试用点击涟漪。独立的[输入法指示器](https://junyi-deep.github.io/DeskFacet/#ime)演示可切换中英文、大写锁定和鼠标跟随，滚动时光标下的指示灯跟随文字移动。键帽展示桌面快捷键的用法，网页不接管系统功能键。
- 「观看演示」按顺序播放原生截图，支持暂停、左右方向键切换、Esc 关闭和焦点返回。网页跟随系统减少动态效果，页脚开关也可单独关闭动画。按钮气泡支持鼠标悬停和键盘聚焦。

## 代码与数据

- `site/snip.js` 以原图像素保存标注，提供截图和快捷剪贴板共用的浮动贴图。三张风景图来自为本站生成的示例素材，位于 `site/media/`。网页不读取真实屏幕、剪贴板或系统输入法，不向原生应用写入任何设置。只有主动点击复制时才请求写入 PNG 或文本。
- `site/clipboard.js` 和 `site/clipboard.css` 展示内置示例。列表高亮与预览随滚动同步，访客开始操作后，滚动不再改变选择。搜索词和常用列表只在当前页面内存中保留，刷新即重置。快捷键仅在演示内部获得焦点时生效。桌面应用需先在偏好设置中开启快捷剪贴板。
- `site/app.js` 负责滚动进度、场景切换、预览、提示气泡和下载地址。网页只在本地保存减少动效偏好，刷新后清空体验图片和标注。
- `site/story.js` 只在选区重绘后同步画布，滚动过程中按当前进度计算位置、透视角度、标注轨迹、扫描线与录制时长。长图末尾的热气球照片与 GIF 首帧共享起始位置和尺寸。
- `site/ime.js` 与 `site/ime.css` 控制输入法演示。黄点、蓝点和大写三角形对应应用默认外观。演示不会检测或修改系统输入法。
- `site/ribbon.js` 使用与桌面效果对应的蓝粉配色、300 毫秒轨迹和 Catmull–Rom 曲线。在指针停止且效果淡出后停止提交动画帧。画布最多使用 500 万个像素。
- `site/style.css` 集中管理浅色、深色、不同屏宽和减少动态效果的布局。构建时为 CSS 和脚本附加内容摘要，更新后浏览器会请求对应版本。

## 本地预览

可直接用浏览器打开 `site/index.html` 预览滚动和贴图。浏览器可能限制本地文件的画布导出与剪贴板写入，测试复制、下载时请用下列命令启动本地服务。

```sh
python3 scripts/build-site.py
python3 -m http.server 4173 --bind 127.0.0.1 --directory dist/site
```

源码位于 `site/`，无前端框架、外部字体或统计追踪。静态成品位于 `dist/site/`。README 与官网共用 `assets/screenshots/`。重新采集时使用本地合成内容的原生调试模式。桌面多个窗口的展示可以使用同一场景实际窗口的截图合成，保留各窗口原有的位置关系。

```sh
cargo build --locked
target/debug/DeskFacet --docs-demo annotation
target/debug/DeskFacet --docs-demo ocr-code
```

其他文档模式为 `capture`、`pin`、`long`、`gif`、`trail`、`ime` 和 `settings-light`。OCR 图片展示的是带示例识别结果的真实编辑器。需要验证识别引擎时使用独立的原生 OCR 测试。

## 部署

GitHub Pages 工作流在 main 分支的站点源码、共享素材、构建脚本或 Pages 工作流发生变更时部署。可单独触发官网部署，原生应用仍由版本标签工作流发布。

项目路径为 `/DeskFacet/`。站内资源使用相对路径。修改正式网址时，同步更新 canonical、Open Graph、robots 和 sitemap。

下载链接默认前往 GitHub 最新发行页。Releases API 可用时，自动解析 Windows AMD64 ZIP 和 macOS ARM64 DMG，优先选用具备正式签名命名的制品。离线、请求超时或链接未通过来源检查时，保留发行页链接。

## 浏览器回归检查

验收脚本使用临时 HTTP 服务和独立浏览器上下文，模拟 GitHub 返回正常、来源异常和离线三种情况。默认使用已安装的 Chrome，也能通过 `BROWSER_PATH` 指定 Chromium 路径。Playwright 仅在测试时使用。

```sh
python3 scripts/build-site.py
qa_dir="$(mktemp -d)"
npm install --prefix "$qa_dir" playwright-core@1.58.2
export NODE_PATH="$qa_dir/node_modules"
node scripts/test-site.cjs
export PLAYWRIGHT_BROWSERS_PATH="$qa_dir/browsers"
"$NODE_PATH/.bin/playwright-core" install webkit
BROWSER=webkit node scripts/test-site.cjs
```

回归检查覆盖 320、390、768、1024、1440 像素宽度、标注像素变化、撤销还原、选区微调、贴图途中像素一致性、反向滚动落点、OCR 扫描、长图转录制、中英文和指示器状态、预览焦点、动效开关、图标按钮提示、下载制品优先级和离线回退。

快捷剪贴板回归覆盖双向滚动、手动操作后保留选择、搜索空态、预览循环、常用增删、图文贴图和快捷键作用范围。

手动复查时，切换三幅示例背景并拖动选区，确认框内外景物对齐。保存图片后检查 PNG 尺寸与选区读数。再从桌面宽度缩小至手机宽度，检查导航、工具栏、立体键盘和弹窗。浏览器模拟触屏无法覆盖真机的地址栏收起、系统剪贴板授权或低功耗模式。
