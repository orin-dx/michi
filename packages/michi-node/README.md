# michi

TypeScript/JavaScript bindings for [`michi`](https://github.com/orin-dx/michi) — AXI response primitives for agent-ergonomic tools. Native binary via NAPI-RS: no WASM, no JS reimplementation of the rendering logic.

**Unstable:** no tool uses the npm package yet, so its API may change even after michi 1.0. It becomes stable once a Node tool ships on it.

## Install

```bash
npm i @orin-dx/michi
```

npm installs the matching prebuilt binary as an optional dependency; see [Supported platforms](#supported-platforms).

## Quick start

```typescript
import { AgentResponse } from "@orin-dx/michi";

const response = new AgentResponse("issues");
response.items(
  [
    [
      { type: "int", intVal: 51815 },
      { type: "str", strVal: "[Bug]: Telegram plugin" },
      { type: "str", strVal: "open" },
    ],
    [
      { type: "int", intVal: 51812 },
      { type: "str", strVal: "dark mode request" },
      { type: "str", strVal: "open" },
    ],
  ],
  ["number", "title", "state"],
  8771,
);
response.hint("Run `gh-axi issue view <number>` to view an issue");

process.stdout.write(response.renderText());
```

```text
issues[2]{number,title,state}:
  51815,"[Bug]: Telegram plugin",open
  51812,dark mode request,open
totalCount: 8771
help[1]: Run `gh-axi issue view <number>` to view an issue
```

## API

Every string these functions return for an agent is a TOON 4.4 document with no trailing newline — lists, key-value blocks, errors, status, recovery hints and help blocks alike. The one exception is `renderGithubAnnotation`, which writes for GitHub Actions, not for an agent.

### Free functions

| Function | Signature |
| --- | --- |
| `renderToon` | `(opts: ToonOptions) => string` — one TOON list (`typeName`, `fields`, `rows`): the entry and a `truncated[N]{row,field,removed}:` block for any cut cell. `totalCount`, `help[]` and the truncation hint belong to `AgentResponse` |
| `renderHints` | `(hints: string[]) => string` — the inline array `help[N]: h1,h2` |
| `appendHints` | `(body: string, hints: string[]) => string` — append `help[N]: …` to a document, on its own line |
| `renderRecovery` | `(hints: RecoveryHint[]) => string` — the table `recovery[N]{tool,params,reason}:` (`params` is `"{}"` here; an absent reason is `null`) |
| `renderKv` | `(items: KvItem[]) => string` — `key: value` lines; throws `kv_validation_failed: …` for a repeated key or a reserved key (a root key michi writes, such as `help` or `message`) |
| `renderGithubAnnotation` | `(code, message) => string` — a GitHub Actions annotation, `::error title={code}::{message}`, on one line (`%`, CR and LF in the message are encoded). For the error an agent reads, use `AgentResponse.error()` |
| `truncate` | `(content: string, maxChars: number) => { content, originalChars, removed, wasTruncated }` — text that fits comes back unchanged; a longer text keeps its first `maxChars - 1` chars and ends in `…`, and the cut is reported in `removed` and `wasTruncated`, never inside `content`. Add your own hint, for example `cut ${removed} of ${originalChars} chars; pass full=true`, to the response's `help[]`. |
| `parseRetryAfter` | `(headerValue: string) => number \| null` — an RFC 9110 `Retry-After` value (delay-seconds or HTTP-date) in seconds; a past date is `0`, a malformed value `null` |
| `nextRetryDelay` | `(maxRetries, baseDelayMs, maxDelayMs, jitterFactor, jitterSeed, attempt, retryAfterMs?) => number \| null` — the next back-off delay in ms, or `null` once retries are used up; pass a random `jitterSeed` in `[0, 1]` per call |
| `isRetryableStatus` | `(status: number) => boolean` — `true` for 429, 502, 503 and 504; retry 502 and 504 only for idempotent requests |

### `AgentResponse` class

The primary integration point — a builder that composes TOON/KV rendering, hints, and recovery into one response. Errors, batch outcomes, pipeline state, status and already-done reports are parts of it too, so a batch with results, per-op outcomes and an error is one document, one JSON object and one MCP result.

Setters mutate the builder in place and return `void` rather than `this`, so call them as sequential statements instead of chaining.

| Method | Signature |
| --- | --- |
| `constructor` | `(typeName: string)` |
| `.items` | `(rows: ToonValue[][], fields: string[], totalCount?: number \| null) => void` — appends a TOON list section named for the response's type; each call adds one, rendered in call order. `totalCount` is how many rows existed before a cut and renders only when it is larger than the rows passed |
| `.kvItems` | `(items: KvItem[], totalCount?: number \| null) => void` — appends a key-value section the same way |
| `.hint` | `(hint: string) => void` |
| `.recoveryHint` | `(tool: string, reason?: string) => void` |
| `.truncationHint` | `(hint: string) => void` — the caller's instruction for getting a cut cell in full. Cut cells end in `…` and are listed in a `truncated[N]{row,field,removed}:` block; when a cell was cut, the hint adds one `help[]` line after your own hints. Without it the block still reports each cut |
| `.error` | `(code, message, causes?, retryable?) => void` — report a classified error: it renders first (`error`, `message`, `causes`), `isError` is true everywhere, and the JSON carries `error: {code, message, causes, retryable}` beside `hints` and `recovery`. One per response |
| `.partialSuccess` | `(name, completed: CompletedOp[], failed: FailedOp[], skipped: SkippedOp[]) => void` (throws when an `index` repeats) — append a batch's outcomes as the list `name[N]{index,operation,status,reason}:`, a row per op sorted by `index` (the op's position in your batch; `status` is `completed`, `failed` or `skipped`; `reason` is the failure reason, the skip token or `null`); failed ops' recovery hints join the one `recovery` table |
| `.pipeline` | `(name, steps: PipelineStep[]) => void` — append `name[N]{id,name,status,reason}:`; `status` is a `StepStatus` label (`completed`, `outcome_unknown`, …) and `reason` is required exactly for `outcome_unknown`, `skipped` and `not_run` |
| `.status` | `(toolName, description, items: StatusItem[]) => void` — append `tool`, `description` and `items[N]{key,value,health,reason}:`; add hints with `.hint` |
| `.alreadyDone` | `(operation, summary) => void` — append `operation`, `status: already_done`, `summary`, for an operation your idempotency check found already done |
| `.renderText` | `() => string` — the sections in call order, then `help[]` and `recovery[]` |
| `.renderJson` | `() => string` — compact JSON: `{"body":...,"error":{...},"sections":[...],"hints":[...],"recovery":[...],"isError":bool}` (`error` and `sections` only when set) |
| `.renderHintsOnly` | `() => string` — just the `help[N]: …` line |
| `.humanContent` | `(text: string) => void` — attach a `user`-audience companion block for `toCallToolResult()` |
| `.hasHumanContent` | `() => boolean` — whether `.humanContent()` was set |
| `.renderFor` | `(audience: string) => string` — valid values are `"assistant"` or `"user"` (throws for any other string); `"user"` returns the `humanContent` block if set, otherwise the assistant rendering |
| `.toCallToolResult` | `(options?: { structuredContent?: boolean }) => CallToolResult` — the MCP `tools/call` response shape: `{content, isError}`, with each content block's `annotations.audience` set correctly. `{ structuredContent: true }` adds the parsed JSON companion; set it only for a tool that declares an `outputSchema`, because some clients (Claude Code) show the model only `structuredContent` when it is present |

Full type definitions ship in `index.d.ts`. See the [MCP tools guide](https://github.com/orin-dx/michi/blob/main/docs/guides/mcp-tools.md) for an end-to-end `@modelcontextprotocol/sdk` example, or the [main repo](https://github.com/orin-dx/michi) for the complete TOON grammar and Rust API (this package always carries the same version as `michi-core`).

## Rust vs. Node.js parity

`@orin-dx/michi` is a deliberate subset of the Rust API. It covers the core response, TOON, KV, error, outcome, truncation, retry, and MCP `CallToolResult` surface. Where the two overlap they render the same bytes: a shared corpus (`__test__/fixtures/parity-corpus.json`) is built through both APIs on every CI run, so a binding that converts a value, a default or a name differently fails. The subset grows when a JS consumer needs more; open an issue saying what for.

These features are **Rust-only** (available in `michi-core`, `michi-pipeline`, and `michi-graph`):

- Multi-section `Section` (`Section::toon`, `Section::kv`, `Section::text`), `BudgetSummary`, and `ProvenanceBlock` on `AgentResponse` (in Node.js, `.items()` and `.kvItems()` name their section after the response's `typeName`, so each builder renders one list).
- Best-effort redaction helpers (`michi_core::redact`).
- List-cap outcome helpers (`TruncationOutcome`, `truncate_by_count`, `truncate_by_size`, `AgentResponse::truncated_section`), `RetryBudget`, `IdempotencyKey`, and serde-driven `toon::list()`.
- Async pipeline execution (`michi-pipeline`) and dependency graphs (`michi-graph`).
- On `AgentResponse`: `is_error()` (JS reads it from `toCallToolResult().isError` or `renderJson()`), `hints()` (JS adds them one at a time with `.hint()`), `truncate_cells_at()`, recovery hints with `params`, and an error's own hints, recovery and `retry_after` (`.error()` takes the code, message, causes and `retryable`; add hints and recovery with `.hint()` and `.recoveryHint()`).

Some spellings differ without a gap: `new AgentResponse('')` is Rust's `AgentResponse::empty()`, and a `float` is `Value::Float(x)` without `decimalsVal` and `Value::fixed(x, decimalsVal)` with it, in a list, a KV block and a status item alike.

## Input and output limits

Every export that takes arrays or strings rejects oversize input with a thrown `Error` before it does any work (for example `rows length 100001 exceeds maximum of 100000`). The caps:

- 100,000 rows; 1,000 fields, values per row, KV items or status items; 10,000 hints, causes, steps or partial-success entries; 1,000,000 cells per call.
- 1 MiB per cell value, hint, reason, message or step name; 4 KiB per type name, field name, key, tool or identifier.
- **16 MiB of string data** per call (`input byte total … exceeds maximum of 16777216`), bounding synchronous JS-to-Rust conversion work before `michi-core` inspects the value.
- **32 MiB held** per `AgentResponse` across all its calls (`response would hold … bytes, maximum 33554432`): owned strings plus collection and struct storage. Any single call passing the per-call caps (such as 10,000 pipeline steps, 30,000 partial-success entries or 1,000,000 numeric cells) fits a fresh builder.
- **256 MiB rendered** on every surface (`response would render up to … bytes, maximum 268435456`, or `output would render up to … bytes, maximum 268435456` for `renderToon`): `michi-core` bounds the rendered text, JSON and MCP output directly from the same escaping and repeat rules the writers use, staying well under V8's 512 MiB string limit. Hostile tables (such as a 4 KiB control-character field or section name repeated across tens of thousands of cut cells) are rejected up front before rendering, leaving the builder unchanged.

## Supported platforms

Prebuilt native binaries ship for:

- macOS on Apple silicon (`darwin-arm64`, package `@orin-dx/michi-darwin-arm64`)
- macOS on Intel (`darwin-x64`, package `@orin-dx/michi-darwin-x64`)
- Linux x64 with glibc (`linux-x64-gnu`, package `@orin-dx/michi-linux-x64-gnu`)
- Linux x64 with musl (`linux-x64-musl`, package `@orin-dx/michi-linux-x64-musl`)
- Linux arm64 with glibc (`linux-arm64-gnu`, package `@orin-dx/michi-linux-arm64-gnu`)
- Linux arm64 with musl (`linux-arm64-musl`, package `@orin-dx/michi-linux-arm64-musl`)

Windows isn't supported yet. Building from source needs a Rust toolchain (see [`rust-toolchain.toml`](https://github.com/orin-dx/michi/blob/main/rust-toolchain.toml) in the main repo).

## License

MIT. See [`LICENSE`](LICENSE).
