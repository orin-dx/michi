# TOON Format

TOON (Token-Oriented Object Notation) is the agent-facing list format. It front-loads structure — type, count, field names — so the model has full context before reading a single row, then encodes rows as compact comma-separated values. Field names appear once, in the header, not once per row.

This is the canonical implementation of **AXI Principle 1 (Token-Efficient Output)**. Every token in a response permanently consumes context-window budget, and that cost compounds across turns. TOON skips the braces, quotes, and repeated keys JSON spends on structure the model can already infer positionally — about 45% fewer tokens than pretty-printed JSON and 20–25% fewer than minified JSON for flat list data, and about 8% fewer than a Markdown table (median across the datasets in [`evals/toon`](../../evals/toon/results.md), measured with the `cl100k_base` and `o200k_base` tokenizers; see [TOON benchmarks](../toon-benchmarks.md), which also measures retrieval accuracy). Sparse rows, nested arrays and quote-heavy text narrow the gap; a key-value block is no smaller than minified JSON.

**Conformance:** `toon-spec: 4.4`. Every agent-facing block michi emits — lists, key-value, errors, status, recovery, partial success, already-done, hints — is valid encoder output under the [TOON specification](https://github.com/toon-format/spec/blob/main/SPEC.md), Version 4.4 (Working Draft, 2026-10-08), with the default options (comma delimiter, 2-space indent). `crates/michi-core/tests/toon_spec.rs` covers each applicable encoder rule by section, and `tests/toon_spec_fixtures.rs` runs the official encode fixtures (vendored in `tests/fixtures/toon-spec/`) that fall inside michi's subset.

## When to use it

JSON repeats field names on every item. Markdown key-value repeats them too — fine for a single item or a handful, expensive at scale. TOON trades per-item repetition for a one-time header, so the savings grow with N. Use TOON for 5+ uniform-schema rows; use `kv::render_kv()` for single items or small mixed-type metadata.

## Grammar

michi emits this subset of TOON 4.4. Lines are separated by LF; the document has no trailing newline, no trailing spaces, no blank lines and no byte-order mark (§12).

```
document     ::= list (LF truncated)? (LF totalcount)? (LF help)? (LF recovery)?   (a list document: a root object, §5)
               | entry (LF entry)*                     (any other block: a root object, unique keys, §14.3)
entry        ::= key ": " cell | list | inline | recovery   (primitive field §8, arrays §9)
inline       ::= key "[" count "]: " cell ("," cell)*   (inline primitive array, §9.1)
recovery     ::= "recovery[" count "]{tool,params,reason}:" (LF row)+   (tabular, §9.3)
list         ::= key ": []"                            (no rows, §9.1)
               | key "[" count "]:" (LF "  -")+        (rows with zero fields: empty objects, §9.4/§10)
               | key "[" count "]{" fields "}:" (LF row)+   (tabular, §9.3)
fields       ::= key ("," key)*                        (at least one, all distinct, §6)
row          ::= "  " cell ("," cell)*                 (one cell per field)
cell         ::= string | number | "true" | "false" | "null"
truncated    ::= "truncated[" count "]{row,field,removed}:" (LF "  " digits "," string "," digits)+   (tabular, §9.3)
totalcount   ::= "totalCount: " digits                 (§8)
help         ::= "help[" count "]: " string ("," string)*   (inline primitive array, §9.1)
count        ::= "0" | [1-9][0-9]*                     (equals the number of rows, items or hints)

key          ::= unquoted-key | quoted                 (§7.3)
unquoted-key ::= [A-Za-z_][A-Za-z0-9_.]*
string       ::= unquoted-string | quoted              (§7.2)
quoted       ::= '"' (char | escape)* '"'              (§7.1)
escape       ::= '\\' | '\"' | '\n' | '\r' | '\t' | '\u00' hex hex   (lowercase hex)
number       ::= canonical decimal, or exponent form outside 1e-6 <= |n| < 1e21   (§2)
```

The type name is the list's key; the root keys michi writes itself (`totalCount`, `help`, `recovery`, `truncated`, `budget`, `sections`, `provenance`, `error`, `message`, `causes`; see the trust model below) are reserved and rejected as type names (`ToonError::InvalidTypeName`). A repeated field name is rejected too (`ToonError::InvalidFieldName`). Any other name is valid: names outside `^[A-Za-z_][A-Za-z0-9_.]*$` — including the empty name, non-ASCII names and names with spaces or punctuation — are quoted.

## Examples

**List response:**

```
issues[3]{number,title,state}:
  42,Fix login redirect,open
  43,Add dark mode,open
  44,"Update deps, bump major",closed
totalCount: 47
help[2]: Call get_issue with number=<number> for full detail,Call list_issues with state=open to filter
```

**Truncated field value** (`AgentResponse::truncate_cells_at(40).truncation_hint("full=true")`, descriptions of 75 and 73 chars):

```
components[2]{name,description,tokens}:
  Button,Primary action element used to submit f…,12
  Icon,Scalable vector glyphs that inherit col…,8
truncated[2]{row,field,removed}:
  0,description,36
  1,description,34
totalCount: 84
help[2]: Call get_component with name=<name> and full=true for complete description,Cut cells are listed in the truncated block; use full=true for the full value
```

**Empty state:**

```
issues: []
totalCount: 0
help[1]: Try list_issues with a broader filter
```

This is the one definitive empty state: a response with no section and a list section with no rows both render `name: []` and `totalCount: 0`, so a reader sees "zero results" and not a list that might have been dropped. There is no separate empty-state function. A larger `totalCount` the caller set stays as set (everything was cut). `render_toon` alone writes just `name: []`, since `totalCount` belongs to the response.

**Quoted keys, nulls and numbers:**

```
"pull-requests"[2]{id,"head ref",merged_at,score}:
  18446744073709551615,"feature/x:y",null,0.000001
  7,main,"2026-10-21T09:00:00Z",1e+21
```

**Single recovery hint (no list):**

```
recovery[1]{tool,params,reason}:
  create_item,"{\"project\":\"PROJ\",\"type\":\"Task\"}",project is required
```

A dedicated `recovery[N]` table, not folded into `help[]`: hints are strings, recovery hints are records. See [Agent-facing blocks](#agent-facing-blocks) for its columns.

## Agent-facing blocks

Every block michi renders for an agent — not only lists — is a TOON 4.4 root object, so an agent parses one format. Each renderer returns a finished document with no trailing newline; `append_hints` and `append_recovery` join a block onto a document with exactly one LF (none when the buffer is empty or already ends in one). Composition keeps keys unique: a list's type name and a KV key may not be `totalCount`, `help` or `recovery`, and KV keys may not repeat (`ToonError::InvalidTypeName`, `KvError`). Strings and keys are quoted per [Strings](#strings); numbers follow [Numbers, booleans and null](#numbers-booleans-and-null).

**Key-value (`kv::render_kv`, `AgentResponse` KV sections)** — one `key: value` field per item (§8), exactly one space after the colon (no column alignment). `render_kv` writes the lines; `AgentResponse` adds `totalCount` and `help`:

```
id: abc-123
title: "Fix login: redirect loop"
score: 0.25
wait: 1.5s
assignee: null
totalCount: 1
help[1]: Call update_issue with id=<id>
```

Each value is a `Value`, the same type a list cell holds, and renders the same token as in a list: `Str` is a string; `Int`, `UInt` and `Bool` are literals; `Float(f)` is `f` in canonical form with its shortest round-trip digits; `Value::fixed(f, places)` is `f` rounded to `places` places, written in canonical form (`fixed(1.5, 3)` → `1.5`, NaN → `null`); `Duration` is the string `1.5s`; `Null` is `null`.

**Recovery hints (`recovery::render_recovery`, appended by `AgentResponse`, `DomainError` and `PartialSuccess`)** — a tabular array (§9.3) with three primitive columns. `params` is the string holding the parameters' compact JSON object, exactly the `params` object of the JSON companions (`"{}"` when empty); `reason` is `null` when absent:

```
recovery[2]{tool,params,reason}:
  retry,"{\"attempt\":2}",transient network error
  reload_cache,"{}",null
```

**Errors (`DomainError::render`, `AgentResponse::error`)**:

```
error: not_found
message: "Issue #9999 not found: check the number"
causes[1]: issue index last synced 2 days ago
help[1]: Call list_issues to see available numbers
recovery[1]{tool,params,reason}:
  list_issues,"{\"state\":\"open\"}",null
```

`causes[N]` is an inline array of strings (§9.1), present only when the error has causes: why it happened, outermost first. `help[N]` is what to do next. Keeping them under separate keys lets an agent tell diagnosis from guidance. In a response with sections the error lines come first, then the sections, then the one `help` and `recovery` block (see "One response" below). `AgentResponse`'s validation failures are `error: toon_validation_failed` / `error: kv_validation_failed` and a quoted `message` (and `causes`), the same lines.

**Status (`StatusResponse::render`, `AgentResponse::status`)** — item keys are cells of a table, not root keys, so any key is valid; `health` is `ok`, `degraded`, `error`, or `null` for no signal, and `reason` is `null` unless degraded or error:

```
tool: my-tool
description: Semantic code search
items[3]{key,value,health,reason}:
  index,ready,ok,null
  cache,warm,degraded,near limit
  workers,4,null,null
help[1]: Call get_status for detail
```

The `help` line is the response's: `AgentResponse::empty().status(s).hint("Call get_status for detail")`. With no items the table is `items: []` and `totalCount: 0`, the definitive empty list.

**Already done (`AgentResponse::already_done`)**, with a `hint`:

```
operation: delete_item
status: already_done
summary: item 42 was deleted in run abc
help[1]: Call get_item with id=42 to confirm
```

**Partial success (`PartialSuccess::render`, `AgentResponse::partial_success`)** — one table (§9.3), a row per op sorted by its `index` in the caller's batch. `status` is `completed`, `failed` or `skipped`; `reason` is the failure reason, the skip token, or `null`. The failed ops' recovery hints are the document's one `recovery` table. No ops render `partial_success: []` and `totalCount: 0`:

```
partial_success[4]{index,operation,status,reason}:
  0,create_issue,completed,null
  1,add_label,completed,null
  2,assign_user,failed,User 'ghost' not found
  3,notify_team,skipped,budget_exhausted
recovery[1]{tool,params,reason}:
  assign_user,"{\"user\":\"alice\"}",null
```

**Pipeline (`Pipeline::render`, `AgentResponse::pipeline`)** — `step[N]{id,name,status,reason}:`, a row per step; `step: []` and `totalCount: 0` with no steps.

**One response.** Each block above is also a part of an `AgentResponse`, rendered by the same writer, so a batch with results, per-op outcomes and an error is one document with one `help` and one `recovery` key. The error leads; the sections follow in call order:

```
error: external_failure
message: refs is not indexed
symbols[1]{name,kind}:
  RetryPolicy,struct
ops[3]{index,operation,status,reason}:
  0,symbols,completed,null
  1,refs,failed,not indexed
  2,search,skipped,budget_exhausted
help[1]: run index_workspace first
recovery[1]{tool,params,reason}:
  index_workspace,"{}",null
```

`crates/michi-core/tests/toon_blocks.rs` pins each form and checks every block with the strict validator in `tests/support/toon_parser.rs`. Why each form was chosen: [06-decisions.md](06-decisions.md) ("Every agent-facing block is TOON 4.4").

## Strings

A string cell, hint or key is written bare unless TOON 4.4 §7.2 requires quotes. It is quoted when it:

- is empty (`""`),
- has leading or trailing whitespace (space or tab),
- is exactly `true`, `false` or `null`,
- looks numeric: `/^[+-]?[0-9]+(?:\.[0-9]+)?(?:e[+-]?[0-9]+)?$/i` — `42`, `-3.14`, `05`, `+1`, `1e-6`,
- contains `:`, `"`, `\`, `[`, `]`, `{`, `}`, a comma, or any control character U+0000–U+001F,
- starts with `-` or `#`.

Everything else — Unicode, emoji, interior spaces, `|`, `<`, `=` — stays bare. Inside quotes, `\` and `"` are escaped as `\\` and `\"`, LF, CR and tab as `\n`, `\r` and `\t`, other control characters as `\u00xx` with lowercase hex; nothing else is escaped. A cell or hint therefore never spans lines and nothing is dropped. A cut cell is quoted by the same rules after the cut.

## Trust model

michi guarantees a syntactic property and nothing more.

**What michi guarantees.** One value cannot create extra lines, fields or cells. A line break, tab or any other C0 control in a value is escaped (`\n`, `\t`, `\u00xx`), and a comma, colon, quote, bracket or leading `-` forces quotes, so a cell stays one cell of one row. Text inside a cell therefore cannot produce michi's own lines either: `truncated[…]`, `totalCount`, `help[…]`, `recovery[…]`, `causes[…]` and `error:` are written by michi, from structure the caller supplied, and a cell that spells one of them stays a quoted cell.

No caller name can take one of those keys either. The root keys michi writes itself — `totalCount`, `help`, `recovery`, `truncated`, `budget`, `sections`, `provenance`, and the error document's `error`, `message` and `causes` — are one reserved list, checked for type names, KV keys and section names alike, so a success response can never render an `error:`/`message:` document while `isError` is false. A provenance label may not be `fingerprint`, set or not.

**What michi does not do.**

- It cannot stop prompt injection. A cell is still text the agent reads; "ignore previous instructions" inside a cell is rendered faithfully, as data.
- It escapes only C0 controls, as TOON 4.4 §7.1 specifies. C1 controls (U+0080 to U+009F), U+2028 and U+2029, bidirectional controls and tag characters (U+E0000 block) pass through verbatim.
- `audience` annotations on MCP content are advisory metadata for the client, not access control.
- Truncation cuts on `char` boundaries, not grapheme clusters, so it can split a multi-part emoji or a flag pair. The output is valid UTF-8 and cannot panic, but the cut character may render oddly.
- `human_content` is the caller's text for the user. It is not escaped or validated.

**The rule for callers.** Hints, recovery hints, error messages and causes, type names, section names, KV keys, provenance labels, field names and the truncation hint come from the tool author, written in the tool's code, never from data. Cells are data. Do not build a hint or an error message out of a file, web page, issue body or any other value an outside party controls; if a hint must point at a value, use a placeholder such as `<id>`. The same goes for secrets: `DomainError::from_error` keeps only the top-level `Display` and leaves the `source()` chain out unless you call `from_error_with_causes`, because a cause often holds a URL with a token or an internal path. Leaving the chain out does not make the top-level text safe: HTTP clients such as `reqwest` put the full URL, query string included, in the top-level `Display`. Both constructors therefore pass the text through `michi_core::redact::redact_common_shapes`, which is best effort (URL userinfo, secret-named `key=value` pairs and a few token prefixes; see `03-rust-api.md` for the list and for what it misses). It narrows a leak, it does not prove the text is free of secrets. Text from a pipeline step (an HTTP body, a `failed()` message, a panic payload) is data: the `ExecutionError` conversion keeps it out of `message` and puts it, redacted and cut to at most 512 bytes (the `…` marker included), in one `causes` entry.

## Truncation

A string cell longer than `max_cell_len` chars (default 200) is cut, and the cut is reported out of band, so the cell's own text can never pose as michi's signal:

- The cell keeps its first `max_cell_len - 1` chars and ends with a plain `…`, so a cut cell is exactly `max_cell_len` chars. A cap of 1 gives `…` and a cap of 0 gives the empty string `""`. The cell never carries a message.
- A `truncated[N]{row,field,removed}:` block follows the list and lists every cut cell, in row then field order: `row` is the 0-based row index, `field` the field name, and `removed` the number of chars cut. Kept chars (not counting the `…`) plus `removed` equal the original char count. The block is omitted when nothing was cut. A cell that ends in `…` with no entry in the block is just data.
- When the caller sets `AgentResponse::truncation_hint` (NAPI `truncationHint`) and a cell was cut, michi adds one line to `help[]`, after the caller's own hints: `Cut cells are listed in the truncated block; use {hint} for the full value`. michi does not know the calling tool's parameters, so it never invents a hint; an empty hint is the same as none. The hint is tool-author text and travels in the trusted `help` channel, not in a cell.
- The cap counts chars **before** escaping and quoting: a cut cell is then quoted and escaped by the rules above, so a cell holding `"`, `\`, a line break or a comma is written longer than `max_cell_len`.
- Numbers, booleans and `null` are never truncated.
- `truncate::truncate()` (and NAPI `truncate`) cuts one free-text string the same way and reports the cut in `Truncated::removed`, not in the text, so the text never carries a message that data could imitate.

## Size limits

`ToonOptions::validate()` rejects a list whose shape would make rendering unreasonably large, before it looks at any row. The limits are public constants in `michi_core::toon`:

| Limit | Constant | Error |
| --- | --- | --- |
| At most 1,000 header fields | `MAX_FIELDS` | `ToonError::TooManyFields { count, max }` |
| At most 1,000,000 cells (`rows × fields`; a list with no fields counts one cell per row) | `MAX_CELLS` | `ToonError::TooManyCells { rows, fields, max }` |
| An `AgentResponse::truncation_hint` of at most 256 chars | `MAX_TRUNCATION_HINT_CHARS` | `ToonError::TruncationHintTooLong { len, max }` |

- Checks run in a fixed order and the first failure wins: reserved type name, field count, repeated field, cell count, truncation hint length (a response only), row length.
- Every check is linear: repeated field names are found with a set, so the largest accepted header costs 1,000 lookups instead of ~500,000 comparisons.
- serde `list()` checks the field and cell limits against the union of the items' keys before it pads any row, so a sparse item set (each item with a few distinct keys) cannot expand into a huge table of `null` cells. It turns each item into cells as it parses it, so only one parsed JSON tree is alive at a time.
- `AgentResponse` reports a violation like any other validation failure: an `error: toon_validation_failed` body with `isError` set on the text, JSON and MCP surfaces.
- The truncation hint is one short instruction, which is why its length is capped. The renderer builds its help line once per document.

## Numbers, booleans and null

- Integers render with their exact digits, including `u64`/`usize` values above `i64::MAX` (`Value::UInt`, also produced by serde `list()`). Numeric cells are never truncated.
- Floats use the shortest digits that round-trip, without exponent for `1e-6 <= |n| < 1e21` and without trailing fractional zeros (`1.0` → `1`, `1e6` → `1000000`); outside that range they use a lowercase, signed exponent (`1e+21`, `2.5e-7`). `-0` renders as `0`; NaN and ±Infinity render as `null`.
- `Value::fixed(f, places)` rounds first, then writes the rounded float the same way, never padded (`fixed(3.14159, 2)` → `3.14`, `fixed(3.0, 2)` → `3`). `Value::Duration` is the string `1.5s`, never quoted. Neither is truncated.
- Booleans: `true` / `false`. `Value::Null` and a missing serde field render as `null`, distinct from the empty string `""`.

## Out of scope

michi emits flat lists only, so these parts of TOON 4.4 never appear in its output: nested objects (§8), nested field groups and keyed tabular objects (§9.3, §9.5), arrays of arrays and mixed lists (§9.2, §9.4 beyond empty objects), the tab and pipe delimiters (§11), other indent sizes (§12), root primitives and root arrays (§5). serde `list()` normalizes a nested array or object to a string holding its compact JSON text (§3 host-type normalization) instead of emitting nested TOON.

## External interoperability gate

The official TOON 4.4 encode fixtures (`tests/toon_spec_fixtures.rs`) are external evidence that michi's encoder conforms to the specification for the subset it emits. They do not show that independent decoders or other TOON implementations accept michi's output; track those comparisons and any compatibility claims in the [TOON interoperability research note](../research/toon-interoperability.md).
