"""Counts the rows of parity.md by status and writes the table at its top.

With --check it writes nothing, and fails if that table is out of date.
"""

import re
import sys
from collections import Counter
from pathlib import Path

PAGE = Path(__file__).with_name("parity.md")
STATUSES = ["yes", "different", "no", "no, browser only"]
BLOCK = re.compile(r"(<!-- counts -->\n).*?(<!-- /counts -->)", re.DOTALL)


def status_of(line):
    """The status of a row that compares an API. None for any other line."""
    cells = [cell.strip() for cell in re.split(r"(?<!\\)\|", line)[1:-1]]
    if not line.startswith("| ") or len(cells) != 4 or cells[2] in ("---", "Status"):
        return None
    status, note = cells[2:]
    if status not in ("yes", "different", "no"):
        sys.exit(f"unknown status {status!r} in: {line}")
    return "no, browser only" if status == "no" and note.startswith("Browser only") else status


def table(page):
    counts = Counter(filter(None, map(status_of, page.splitlines())))
    rows = [f"| {status} | {counts[status]} |" for status in STATUSES]
    rows.append(f"| All | {counts.total()} |")
    return "\n".join(["| Status | Rows |", "| --- | --- |", *rows]) + "\n"


def main():
    page = PAGE.read_text(encoding="utf-8")
    if not BLOCK.search(page):
        sys.exit("parity.md has no place for the counts")
    counted = BLOCK.sub(lambda block: block[1] + table(page) + block[2], page)
    if "--check" not in sys.argv[1:]:
        PAGE.write_text(counted, encoding="utf-8", newline="\n")
    elif counted != page:
        sys.exit("the counts in parity.md are out of date, run this without --check")


if __name__ == "__main__":
    main()
