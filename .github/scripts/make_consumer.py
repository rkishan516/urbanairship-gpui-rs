"""Makes an app outside this repository that depends on the crate as the README says.

usage: make_consumer.py DIRECTORY REPOSITORY REVISION

The manifest and the program are the first `toml` and the first `rust` block of the README, so a
README that no longer works fails the build.
"""

import re
import sys
from pathlib import Path


def block(text, language):
    found = re.search(rf"^```{language}\b[^\n]*\n(.*?)^```", text, re.M | re.S)
    if not found:
        sys.exit(f"The README has no {language} block")
    return found[1]


def main():
    directory, repository, revision = sys.argv[1:]
    readme = (Path(__file__).parents[2] / "README.md").read_text(encoding="utf-8")
    source = f'git = "{repository}", rev = "{revision}"'
    dependencies, changed = re.subn(r'git = "[^"]*"', source, block(readme, "toml"))
    if changed != 1:
        sys.exit("The first toml block of the README must have one git dependency")
    app = Path(directory)
    (app / "src").mkdir(parents=True)
    (app / "Cargo.toml").write_text(
        '[package]\nname = "app"\nversion = "0.0.0"\nedition = "2024"\n\n' + dependencies,
        encoding="utf-8",
    )
    (app / "src" / "main.rs").write_text(block(readme, "rust"), encoding="utf-8")


main()
