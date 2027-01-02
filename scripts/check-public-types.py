#!/usr/bin/env python3
"""Fail if a public signature in the published crates names a type michi keeps private.

`compact_str` is michi-core's storage for strings, not part of its API: michi's semver must not depend on a 0.x crate.
This reads the rustdoc HTML of each crate (run `cargo doc --no-deps` first) and checks the code michi declares: item
declarations and the headers of its impls and methods. Prose, the sidebar and blanket implementations (such as
compact_str's `ToCompactString` for every `Display` type, which rustdoc lists on every page) are skipped.

Usage: scripts/check-public-types.py target/doc michi_core michi_pipeline michi_graph
"""

import html
import pathlib
import re
import sys

FORBIDDEN = re.compile(r"\bCompactString\b|\bcompact_str\b|\bformat_compact\b")
CODE = re.compile(r'<pre class="rust item-decl">(.*?)</pre>|<h[34] class="code-header">(.*?)</h[34]>', re.DOTALL)
TAG = re.compile(r"<[^>]+>")
# Blanket implementations come last in rustdoc's main content.
BLANKET = 'id="blanket-implementations-list"'


def offending(page: str) -> list[str]:
    """The code snippets on one rustdoc page that name a forbidden type."""
    page = page.split(BLANKET, 1)[0]
    found = []
    for m in CODE.finditer(page):
        text = html.unescape(TAG.sub("", m.group(1) or m.group(2) or ""))
        if FORBIDDEN.search(text):
            found.append(" ".join(text.split()))
    return found


def main(argv: list[str]) -> int:
    if len(argv) < 3:
        print(__doc__, file=sys.stderr)
        return 2
    root, crates = pathlib.Path(argv[1]), argv[2:]
    failures = 0
    for crate in crates:
        pages = sorted((root / crate).rglob("*.html"))
        if not pages:
            print(f"error: no rustdoc pages under {root / crate}; run cargo doc first", file=sys.stderr)
            return 2
        for page in pages:
            for snippet in offending(page.read_text(encoding="utf-8")):
                print(f"{page}: {snippet}")
                failures += 1
    if failures:
        print(f"{failures} public signature(s) name compact_str; wrap it in a michi type instead", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
