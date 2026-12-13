"""Build the portable ZIP accepted by both generations of Windows updaters."""
import sys
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile


def package(folder: Path) -> None:
    archive = Path(f"{folder}.zip")
    executable = folder / "DeskFacet.exe"
    # v0.0.35 and earlier look for this exact suffix in the ZIP. Keep it
    # outside the root, and source both entries from the same release binary.
    legacy = "upgrade/simple-snip.exe"
    with ZipFile(archive, "w", compression=ZIP_DEFLATED) as output:
        for name in ("DeskFacet.exe", "README.md", "LICENSE", "THIRD_PARTY_NOTICES.txt"):
            output.write(folder / name, name)
        output.write(executable, legacy)
    with ZipFile(archive) as result:
        entries = result.namelist()
        old = [s for s in entries if s == "simple-snip.exe" or s.endswith("/simple-snip.exe")]
        new = [s for s in entries if s.split("/")[-1].lower() == "deskfacet.exe"]
        if old != [legacy] or new != ["DeskFacet.exe"]:
            raise ValueError("Ambiguous or missing Windows update executable")
        with result.open(old[0]) as a, result.open(new[0]) as b:
            while True:
                chunk = a.read(1024 * 1024)
                if chunk != b.read(1024 * 1024):
                    raise ValueError("Windows upgrade payloads differ")
                if not chunk:
                    break


if __name__ == "__main__":
    package(Path(sys.argv[1]))
