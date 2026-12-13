#!/bin/bash
# One-time bridge for installed updaters pinned to dev.simplesnip.desktop.
# Only the published v0.1.2 ARM64 DMG is accepted. No network or TCC changes.
set -euo pipefail
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
die() { echo "$*" >&2; exit 1; }
[[ $(uname -m) == arm64 && $EUID != 0 ]] || die "请使用当前用户在 Apple Silicon Mac 上运行。"
image=${1:-"$HOME/Library/Application Support/Simple Snip/updates/DeskFacet_0.1.2_macos-arm64_unsigned.dmg"}
apps=${2:-/Applications}
dest="$apps/DeskFacet.app"
old="$apps/Simple Snip.app"
if [[ -e "$dest" || -L "$dest" ]]; then
    [[ ! -e "$old" ]] || die "两个安装位置都已有应用，请先确认保留哪一份。"
    old="$dest"
fi
[[ -d "$old" && ! -L "$old" ]] || die "找不到旧版应用。"
codesign --verify --deep --strict '-R=identifier "dev.simplesnip.desktop"' "$old" ||
    die "此工具只迁移旧标识的应用，未修改安装。"
[[ -f "$image" ]] || die "请提供 v0.1.2 的 macos-arm64_unsigned.dmg 路径。"
stage=$(mktemp -d "$apps/.deskfacet-migrate.XXXXXX")
mount="$stage/mount"
backup="$stage/previous"
mounted=false
cleanup() {
    if "$mounted"; then
        hdiutil detach "$mount" >/dev/null || return
    fi
    if [[ -e "$backup" ]]; then
        if [[ ! -e "$old" && ! -e "$dest" ]]; then
            mv "$backup" "$old" || return
        else
            echo "旧版保留在 $backup" >&2
            return
        fi
    fi
    rm -rf "$stage"
}
trap cleanup EXIT
cp "$image" "$stage/release.dmg"
digest=25360fa598a4ae52cdc006a581fa37056dab095806f2d9142e40858916b7ca26
[[ $(shasum -a 256 < "$stage/release.dmg") == "$digest  -" ]] || die "安装包校验失败，请重新下载。"
hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$stage/release.dmg" >/dev/null
mounted=true
ditto "$mount/DeskFacet.app" "$stage/DeskFacet.app"
codesign --verify --deep --strict '-R=identifier "dev.deskfacet.desktop"' "$stage/DeskFacet.app"
hdiutil detach "$mount" >/dev/null
mounted=false
if ps -axo comm= | grep -F "$old/Contents/MacOS/" >/dev/null; then
    die "请保存工作并退出旧版，然后重试。"
fi
# Keep the backup outside Applications as an archive, not another registered app.
archive=$(mktemp -d "${TMPDIR:-/tmp}/deskfacet-backup.XXXXXX")/previous.zip
ditto -c -k --keepParent "$old" "$archive"
unzip -tq "$archive" >/dev/null
mv "$old" "$backup"
mv -n "$stage/DeskFacet.app" "$dest"
[[ ! -e "$stage/DeskFacet.app" ]] || die "安装位置已被其他程序占用。"
rm -rf "$backup"
echo "已安装 ${dest}，请打开新版。旧版备份 $archive"
