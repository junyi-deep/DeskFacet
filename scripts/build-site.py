"""Build the dependency-free GitHub Pages site with shared product assets."""
from pathlib import Path
import hashlib
import os
import re
import shutil

root = Path(__file__).resolve().parent.parent
target = root / "dist" / "site"
target.mkdir(parents=True, exist_ok=True)
repository = os.environ.get("GITHUB_REPOSITORY", "junyi-deep/DeskFacet")
if not re.fullmatch(r"[A-Za-z0-9-]+/[A-Za-z0-9_.-]+", repository):
    raise ValueError("Invalid GitHub repository")
owner, project = repository.split("/")
homepage = f"https://{owner}.github.io/{project}/"
entry = (root / "site" / "index.html").read_text(encoding="utf-8")
# The source file can also be opened directly, one level below the shared assets.
entry = entry.replace('"../assets/', '"assets/')
entry = entry.replace("junyi-deep/DeskFacet", repository)
entry = entry.replace("https://junyi-deep.github.io/DeskFacet/", homepage)
for name in (
    "style.css", "ime.css", "clipboard.css",
    "app.js", "snip.js", "story.js", "ribbon.js", "ime.js", "clipboard.js",
):
    source = (root / "site" / name).read_text(encoding="utf-8")
    source = source.replace("junyi-deep/DeskFacet", repository)
    # Keep returning visitors on matching HTML, styles and scripts after deployment.
    version = hashlib.sha256(source.encode("utf-8")).hexdigest()[:12]
    entry = entry.replace(f'"{name}"', f'"{name}?v={version}"')
    (target / name).write_text(source, encoding="utf-8")
(target / "index.html").write_text(entry, encoding="utf-8")
shutil.copytree(root / "site" / "media", target / "media", dirs_exist_ok=True)
for folder in ("icons", "screenshots"):
    shutil.copytree(root / "assets" / folder, target / "assets" / folder, dirs_exist_ok=True)
(target / ".nojekyll").touch()
(target / "robots.txt").write_text(
    f"User-agent: *\nAllow: /\nSitemap: {homepage}sitemap.xml\n",
    encoding="utf-8",
)
(target / "sitemap.xml").write_text(
    '<?xml version="1.0" encoding="UTF-8"?>\n'
    '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">'
    f'<url><loc>{homepage}</loc></url></urlset>\n',
    encoding="utf-8",
)
print(f"GitHub Pages artifact ready: {target}")
