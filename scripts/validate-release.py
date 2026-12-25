"""Reject a tag that does not match all shipped application versions."""
import pathlib, plistlib, re, sys, tomllib
from zipfile import ZipFile
root = pathlib.Path(__file__).resolve().parent.parent
tag = sys.argv[1]
assert re.fullmatch(r"v\d+\.\d+\.\d+", tag), "Use vMAJOR.MINOR.PATCH"
package = tomllib.loads((root / "Cargo.toml").read_text())["package"]
assert package["name"] == "DeskFacet", "Unexpected Cargo package name"
version = package["version"]
assert tag == "v" + version, "Tag and Cargo version differ"
plist = plistlib.loads((root / "packaging/macos/Info.plist").read_bytes())
for key in ("CFBundleExecutable", "CFBundleName", "CFBundleDisplayName"):
    assert plist[key] == package["name"], f"Unexpected {key}"
for path in (root / "packaging/macos").glob("*.lproj/InfoPlist.strings"):
    assert '"CFBundleDisplayName" = "DeskFacet";' in path.read_text(encoding="utf-8"), path
rc = (root / "packaging/windows/app.rc").read_text(encoding="utf-8")
for key in ("ProductName", "InternalName", "FileDescription", "OriginalFilename"):
    value = "DeskFacet.exe" if key == "OriginalFilename" else "DeskFacet"
    assert f'VALUE "{key}", "{value}"' in rc, f"Unexpected Windows {key}"
assert plist["CFBundleIdentifier"] == "dev.deskfacet.desktop"
assert plist["CFBundleShortVersionString"] == version
assert plist["CFBundleVersion"] == version
print("Release versions match:", tag)

if len(sys.argv) == 3:
    folder = pathlib.Path(sys.argv[2])
    names = {file.name for file in folder.iterdir() if file.suffix in (".zip", ".dmg")}
    prefix = f"DeskFacet_{version}_"
    win = prefix + "win-amd64_unsigned.zip"
    mac = prefix + "macos-arm64"
    if mac + "_unsigned.dmg" in names:
        mac += "_unsigned"
    assert names == {win, mac + ".zip", mac + ".dmg"}, f"Unexpected packages: {names}"
    with ZipFile(folder / win) as archive:
        entries = [n for n in archive.namelist() if n.lower().endswith(".exe")]
        assert entries == ["DeskFacet.exe"], entries
    with ZipFile(folder / (mac + ".zip")) as archive:
        base = "DeskFacet.app/Contents/"
        executables = [n for n in archive.namelist() if "/Contents/MacOS/" in n
                       and not n.endswith("/") and not n.startswith("__MACOSX/")
                       and not pathlib.PurePosixPath(n).name.startswith("._")]
        assert executables == [base + "MacOS/DeskFacet"], executables
        assert plistlib.loads(archive.read(base + "Info.plist")) == plist
    print("DeskFacet package names and application entry points verified")
