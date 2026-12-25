"""Package one DeskFacet executable, even in a reused build directory."""
import sys
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile


def package(folder: Path) -> None:
    archive = Path(f"{folder}.zip")
    files = ["DeskFacet.exe", "README.md", "LICENSE", "THIRD_PARTY_NOTICES.txt"]
    with ZipFile(archive, "w", compression=ZIP_DEFLATED) as output:
        for name in files:
            output.write(folder / name, name)
    with ZipFile(archive) as result:
        if result.namelist() != files or result.testzip() is not None:
            raise ValueError("Invalid DeskFacet portable archive")


if __name__ == "__main__":
    package(Path(sys.argv[1]))
