#!/usr/bin/env python3
"""Self-test for check-public-types.py's page scan. Run: python3 scripts/test_check_public_types.py"""

import importlib.util
import pathlib
import sys

spec = importlib.util.spec_from_file_location("check", pathlib.Path(__file__).with_name("check-public-types.py"))
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

BLANKET = (
    '<div id="blanket-implementations-list"><h3 class="code-header">impl&lt;T&gt; ToCompactString for T</h3>'
    '<h4 class="code-header">fn to_compact_string(&amp;self) -&gt; CompactString</h4></div>'
)
SIDEBAR = '<nav class="sidebar"><a href="#impl">From&lt;CompactString&gt;</a></nav>'

CASES = {
    # A signature michi declares is caught, in an item declaration or an impl or method header.
    '<pre class="rust item-decl">pub enum Value { Str(<a>CompactString</a>) }</pre>': 1,
    '<h3 class="code-header">impl From&lt;CompactString&gt; for Value</h3>': 1,
    '<h4 class="code-header">pub fn raw(&amp;self) -&gt; &amp;compact_str::CompactString</h4>': 1,
    # Prose, the sidebar and blanket implementations are not michi's signatures.
    '<div class="docblock">Stored like a compact_str CompactString.</div>': 0,
    SIDEBAR + BLANKET: 0,
    '<h3 class="code-header">impl Deref for Text</h3>' + BLANKET: 0,
    '<h4 class="code-header">pub fn into_string(self) -&gt; String</h4>': 0,
}

failed = 0
for page, want in CASES.items():
    got = len(check.offending(page))
    if got != want:
        print(f"FAIL: {page!r}: {got} snippets, want {want}")
        failed += 1
print(f"{len(CASES) - failed}/{len(CASES)} cases pass")
sys.exit(1 if failed else 0)
