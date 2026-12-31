//! `AgentResponse`: the builder class, footprint acceptance checks, and `toCallToolResult`.

use napi::bindgen_prelude::Unknown;
use napi_derive::napi;

use super::input::{
    self, Budget, List, MAX_AUDIENCE_BYTES, MAX_FIELDS, MAX_HINTS, MAX_NAME_BYTES, MAX_ROWS, MAX_STEPS,
    MAX_STRING_BYTES,
};
use super::num::JsCount;
use super::outcome::{JsCompletedOp, JsFailedOp, JsPipelineStep, JsSkippedOp};
use super::toon::JsStatusItem;
use super::value::{JsKvItem, JsToonValue};
use crate::footprint::{Footprint, FootprintTracker};

/// MCP content-block annotations (JavaScript-friendly). Currently carries
/// only `audience` — michi has no concept of MCP's optional `priority`.
#[napi(object, js_name = "Annotations")]
#[derive(Debug, Clone)]
pub struct JsAnnotations {
    /// `["assistant"]` or `["user"]` — which surface(s) this block targets.
    pub audience: Vec<String>,
}

/// One MCP content block (JavaScript-friendly). Wire-conformant with MCP's
/// text content shape: `{type: "text", text, annotations: {audience: [...]}}`.
#[napi(object, js_name = "ContentBlock")]
#[derive(Debug, Clone)]
pub struct JsContentBlock {
    /// Always `"text"` — michi only ever produces text content blocks.
    #[napi(js_name = "type")]
    pub content_type: String,
    /// The block's text content.
    pub text: String,
    /// Which surface(s) this block is meant for.
    pub annotations: JsAnnotations,
}

/// The MCP `CallToolResult` shape, returned by `AgentResponse.toCallToolResult`.
#[napi(object, js_name = "CallToolResult")]
#[derive(Debug, Clone)]
pub struct JsCallToolResult {
    /// Text content blocks.
    pub content: Vec<JsContentBlock>,
    /// Whether this is a tool execution error.
    #[napi(js_name = "isError")]
    pub is_error: bool,
    /// The JSON companion to `content[0]` (the `renderJson()` object), as a
    /// real parsed JSON value — not a string the caller has to `JSON.parse()`
    /// themselves. Present only when asked for with `{ structuredContent: true }`.
    #[napi(js_name = "structuredContent")]
    pub structured_content: Option<serde_json::Value>,
}

/// Options for `AgentResponse.toCallToolResult`.
#[napi(object, js_name = "CallToolResultOptions")]
#[derive(Debug, Clone, Default)]
pub struct JsCallToolResultOptions {
    /// Attach the JSON companion as `structuredContent`. Set it for a tool that declares an `outputSchema`: MCP
    /// requires `structuredContent` then. Leave it off otherwise: some clients (Claude Code) give the model only
    /// `structuredContent` when it is present, which replaces the compact TOON text with JSON two to three times
    /// its size. Default `false`.
    #[napi(js_name = "structuredContent")]
    pub structured_content: Option<bool>,
}

/// The single acceptance check for every [`JsAgentResponse`] mutation: held memory must fit within
/// [`input::MAX_HELD_BYTES`] and every render surface's upper bound within [`input::MAX_RENDER_BYTES`].
fn check_footprint(fp: Footprint) -> napi::Result<()> {
    if fp.held_bytes > input::MAX_HELD_BYTES {
        return Err(napi::Error::from_reason(format!(
            "response would hold {} bytes, maximum {}",
            fp.held_bytes,
            input::MAX_HELD_BYTES
        )));
    }
    let render = fp.max_string_bytes();
    if render > input::MAX_RENDER_BYTES {
        return Err(napi::Error::from_reason(format!(
            "response would render up to {render} bytes, maximum {}",
            input::MAX_RENDER_BYTES
        )));
    }
    Ok(())
}

/// NAPI wrapper around [`crate::response::AgentResponse`].
///
/// Besides each call's own input caps (see `input`), every mutation is checked against `michi-core`'s own
/// `Footprint`:
///
/// - **Held memory**, at most 32 MiB (`input::MAX_HELD_BYTES`): `response would hold N bytes, maximum 33554432`.
/// - **Rendered output**, at most 256 MiB on every surface (`input::MAX_RENDER_BYTES`): `response would render up to
///   N bytes, maximum 268435456`.
///
/// A call that would pass either cap is rejected and leaves the builder unchanged; replacing `truncationHint`,
/// `humanContent` or `error` gives the old value's footprint back. Every `items` and `kvItems` call adds a section.
///
/// Both methods name their section for the type name, and a section is a root key in the rendered document. Two
/// `items` calls, or a `kvItems` key equal to the type name, therefore render the `toon_validation_failed` error
/// (`isError` true) instead of invalid TOON. The JS surface renders one list per response.
#[napi(js_name = "AgentResponse")]
#[derive(Debug)]
pub struct JsAgentResponse {
    inner: crate::response::AgentResponse,
    /// Cumulative count of [`Self::hint`] calls, capped at [`MAX_HINTS`].
    hint_count: usize,
    /// Cumulative count of [`Self::recovery_hint`] calls, capped at [`MAX_HINTS`].
    recovery_count: usize,
    /// Core-owned incremental memory and render-bound tracker; always matches `self.inner.footprint()`.
    tracker: FootprintTracker,
}

impl JsAgentResponse {
    fn from_name(type_name: String) -> napi::Result<Self> {
        input::check_bytes("typeName", &type_name, MAX_NAME_BYTES)?;
        let tracker = FootprintTracker::new(&type_name, crate::response::DEFAULT_TRUNCATE_CELLS);
        let inner = crate::response::AgentResponse::new(type_name);
        Ok(Self { inner, hint_count: 0, recovery_count: 0, tracker })
    }

    /// Append a TOON list section. The caller has bounded `rows`, `fields` and every row's length (see
    /// [`Self::items`]); this converts, checks the resulting footprint, and commits only if accepted.
    fn add_items(
        &mut self,
        rows: Vec<Vec<JsToonValue>>,
        fields: Vec<String>,
        total_count: Option<JsCount>,
    ) -> napi::Result<()> {
        let converted: Vec<Vec<crate::toon::Value>> = rows
            .into_iter()
            .map(|row| row.into_iter().map(|v| Ok(v.into_cell()?.into())).collect::<napi::Result<Vec<_>>>())
            .collect::<napi::Result<Vec<_>>>()?;
        let built = &self.inner;
        let name = built.name_str().to_string();
        let section = crate::section::Section::toon(name, fields, converted).total_count(total_count.map(JsCount::get));
        if built.would_rename_for(section.name()) {
            // Rare path (`kvItems` called before `items`): simulate disambiguating the earlier KV label before
            // committing so the builder stays unchanged on footprint rejection and `tracker` stays exact.
            let mut candidate = built.clone();
            candidate.commit_items_section(section);
            let next = FootprintTracker::from_response(&candidate);
            check_footprint(next.footprint())?;
            self.inner = candidate;
            self.tracker = next;
            return Ok(());
        }
        let mut next = self.tracker;
        next.add_section(&section);
        check_footprint(next.footprint())?;
        self.inner.commit_items_section(section);
        self.tracker = next;
        Ok(())
    }

    /// Append a KV section: the same footprint acceptance rule as [`Self::add_items`].
    fn add_kv_items(&mut self, items: Vec<JsKvItem>, total_count: Option<JsCount>) -> napi::Result<()> {
        let converted = items
            .into_iter()
            .map(|i| Ok(crate::kv::KvItem::new(i.key, i.value.into_cell()?.into())))
            .collect::<napi::Result<Vec<_>>>()?;
        let (section, next_seq) = self.inner.next_kv_sugar_section(converted, total_count.map(JsCount::get));
        let mut next = self.tracker;
        next.add_section(&section);
        check_footprint(next.footprint())?;
        self.inner.commit_kv_sugar_section(section, next_seq);
        self.tracker = next;
        Ok(())
    }

    fn add_hint(&mut self, hint: String) -> napi::Result<()> {
        if self.hint_count >= MAX_HINTS {
            return Err(napi::Error::from_reason(format!("cumulative hint count exceeds maximum of {MAX_HINTS}")));
        }
        input::check_bytes("hint", &hint, MAX_STRING_BYTES)?;
        let h = crate::hints::Hint::new(hint);
        let mut next = self.tracker;
        next.add_hint(&h);
        check_footprint(next.footprint())?;
        self.inner.push_hint(h);
        self.hint_count += 1;
        self.tracker = next;
        Ok(())
    }

    fn add_recovery_hint(&mut self, tool: String, reason: Option<String>) -> napi::Result<()> {
        if self.recovery_count >= MAX_HINTS {
            return Err(napi::Error::from_reason(format!(
                "cumulative recovery hint count exceeds maximum of {MAX_HINTS}"
            )));
        }
        input::check_bytes("tool", &tool, MAX_NAME_BYTES)?;
        if let Some(reason) = &reason {
            input::check_bytes("reason", reason, MAX_STRING_BYTES)?;
        }
        let mut hint = crate::recovery::RecoveryHint::new(tool);
        if let Some(reason) = reason {
            hint = hint.reason(reason);
        }
        let mut next = self.tracker;
        next.add_recovery(&hint);
        check_footprint(next.footprint())?;
        self.inner.push_recovery(hint);
        self.recovery_count += 1;
        self.tracker = next;
        Ok(())
    }

    fn set_truncation_hint(&mut self, hint: String) -> napi::Result<()> {
        input::check_bytes("truncationHint", &hint, MAX_NAME_BYTES)?;
        let mut next = self.tracker;
        next.set_truncation_hint(&hint);
        check_footprint(next.footprint())?;
        self.inner.set_truncation_hint(hint);
        self.tracker = next;
        Ok(())
    }

    fn set_human_content(&mut self, text: String) -> napi::Result<()> {
        input::check_bytes("humanContent", &text, MAX_STRING_BYTES)?;
        let mut next = self.tracker;
        next.set_human_content(&text);
        check_footprint(next.footprint())?;
        self.inner.set_human_content(text);
        self.tracker = next;
        Ok(())
    }

    fn render_for_str(&self, audience: &str) -> napi::Result<String> {
        let audience = match audience {
            "assistant" => crate::audience::Audience::Assistant,
            "user" => crate::audience::Audience::User,
            other => {
                return Err(napi::Error::from_reason(format!(
                    "unknown audience {other:?}: expected \"assistant\" or \"user\""
                )))
            }
        };
        Ok(self.inner.render_for(audience))
    }

    /// Set the error block; see [`Self::error`].
    fn set_error(
        &mut self,
        code: &str,
        message: String,
        causes: Vec<String>,
        retryable: Option<bool>,
    ) -> napi::Result<()> {
        let mut err = super::outcome::build_domain_error(code, message, causes)?;
        if let Some(retryable) = retryable {
            err = err.retryable(retryable);
        }
        let mut next = self.tracker;
        next.set_error(&err);
        check_footprint(next.footprint())?;
        self.inner.set_error(err);
        self.tracker = next;
        Ok(())
    }

    /// Append the per-operation outcomes table; see [`Self::partial_success`].
    fn add_partial_success(
        &mut self,
        name: String,
        completed: Vec<JsCompletedOp>,
        failed: Vec<JsFailedOp>,
        skipped: Vec<JsSkippedOp>,
    ) -> napi::Result<()> {
        let outcome = super::outcome::build_partial_success(completed, failed, skipped)?;
        let recoveries = outcome.recovery_hints();
        let fields = crate::partial_success::FIELDS.map(String::from).to_vec();
        let section = crate::section::Section::toon(name, fields, outcome.rows());
        let mut next = self.tracker;
        next.add_section(&section);
        for r in &recoveries {
            next.add_recovery(r);
        }
        check_footprint(next.footprint())?;
        for r in recoveries {
            self.inner.push_recovery(r);
        }
        self.inner.push_section(section);
        self.tracker = next;
        Ok(())
    }

    /// Append the pipeline table; see [`Self::pipeline`].
    fn add_pipeline(&mut self, name: String, steps: Vec<JsPipelineStep>) -> napi::Result<()> {
        let pipeline = super::outcome::build_pipeline(steps)?;
        let fields = crate::pipeline::FIELDS.map(String::from).to_vec();
        let section = crate::section::Section::toon(name, fields, pipeline.rows());
        let mut next = self.tracker;
        next.add_section(&section);
        check_footprint(next.footprint())?;
        self.inner.push_section(section);
        self.tracker = next;
        Ok(())
    }

    /// Append the status sections; see [`Self::status`].
    fn add_status(&mut self, tool_name: String, description: String, items: Vec<JsStatusItem>) -> napi::Result<()> {
        let status = super::toon::build_status(tool_name, description, items)?;
        let [head, items_section] = status.sections();
        self.add_report_sections(vec![head, items_section])
    }

    /// Append the already-done section; see [`Self::already_done`].
    fn add_already_done(&mut self, operation: String, summary: String) -> napi::Result<()> {
        self.add_report_sections(vec![crate::resilience::already_done_section(operation, summary)])
    }

    /// Append a composed report's sections with the same footprint rule as [`Self::add_items`]. When one of them
    /// claims the type name an earlier `kvItems` section holds, that section is renamed, so the footprint is
    /// recounted from the result instead of added to (rare; it keeps `tracker` exact and the builder unchanged on
    /// rejection).
    fn add_report_sections(&mut self, sections: Vec<crate::section::Section>) -> napi::Result<()> {
        if sections.iter().any(|s| self.inner.would_rename_for(s.name())) {
            let mut candidate = self.inner.clone();
            for s in sections {
                candidate.commit_report_section(s);
            }
            let next = FootprintTracker::from_response(&candidate);
            check_footprint(next.footprint())?;
            self.inner = candidate;
            self.tracker = next;
            return Ok(());
        }
        let mut next = self.tracker;
        for s in &sections {
            next.add_section(s);
        }
        check_footprint(next.footprint())?;
        for s in sections {
            self.inner.commit_report_section(s);
        }
        self.tracker = next;
        Ok(())
    }
}

#[napi]
impl JsAgentResponse {
    /// Create a new response builder for the given type name, `new AgentResponse(typeName)`. An untouched response
    /// renders `typeName: []` and `totalCount: 0`. An empty `typeName` has no list to render, Rust's
    /// `AgentResponse::empty()`, for a response that carries only an error, status, pipeline or hints.
    ///
    /// # Errors
    ///
    /// Rejects a non-string `typeName` or one over 4 KiB UTF-8 bytes before copying it out of V8.
    #[napi(constructor, catch_unwind, ts_args_type = "typeName: string")]
    pub fn new(type_name: Unknown<'_>) -> napi::Result<Self> {
        let type_name = Budget::new().string(type_name, "typeName", MAX_NAME_BYTES)?;
        Self::from_name(type_name)
    }

    /// Append a TOON list section named for the response's type. Every call adds a section, rendered in call order;
    /// a second `items` call repeats the root key and renders the validation error (see the type docs).
    /// `totalCount`, when given, is how many rows existed before any cut; `totalCount: n` renders only when `n` is
    /// larger than the rows passed.
    ///
    /// # Errors
    ///
    /// Rejects, before converting anything, more than 100,000 rows, 1,000 fields or 1,000 values in a row, and
    /// more than 1,000,000 cells in all; while converting, a field name over 4 KiB, a cell over 1 MiB, more than
    /// 16 MiB of strings in the call, or an invalid cell; a `totalCount` that is not a finite, non-negative integer;
    /// then strings that would take the response past its 16 MiB total. The builder is unchanged on error.
    #[napi(
        ts_args_type = "rows: Array<Array<ToonValue>>, fields: Array<string>, totalCount?: number | null",
        catch_unwind
    )]
    pub fn items(&mut self, rows: Unknown<'_>, fields: Unknown<'_>, total_count: Option<JsCount>) -> napi::Result<()> {
        let mut budget = Budget::new();
        let rows = List::new(rows, "rows")?;
        let fields = List::new(fields, "fields")?;
        input::check_len("rows", rows.len(), MAX_ROWS)?;
        input::check_len("fields", fields.len(), MAX_FIELDS)?;
        let fields = budget.strings(&fields, "fields", MAX_FIELDS, "field name", MAX_NAME_BYTES)?;
        let rows = budget.rows(&rows, MAX_ROWS, MAX_FIELDS, "maximum")?;
        self.add_items(rows, fields, total_count)
    }

    /// Append a KV section named for the response's type; the name is not printed. Every call adds a section,
    /// rendered in call order. `totalCount` works as in [`Self::items`].
    ///
    /// # Errors
    ///
    /// Rejects more than 1,000 items before converting any, a key over 4 KiB, a value over 1 MiB, more than 16 MiB
    /// of strings in the call, an invalid value, a `totalCount` that is not a finite, non-negative integer, or
    /// strings that would take the response past its 16 MiB total. The builder is unchanged on error.
    #[napi(js_name = "kvItems", ts_args_type = "items: Array<KvItem>, totalCount?: number | null", catch_unwind)]
    pub fn kv_items(&mut self, items: Unknown<'_>, total_count: Option<JsCount>) -> napi::Result<()> {
        let mut budget = Budget::new();
        let items = List::new(items, "items")?;
        let items = budget.kv_items(&items, MAX_FIELDS)?;
        self.add_kv_items(items, total_count)
    }

    /// Report a classified error: it renders first, as `error: <code>`, `message`, `causes[N]` and `exit_code: 1`, and
    /// the response is an error on every surface. In `renderJson()` and `structuredContent` it is the object
    /// `error: {code, message, causes, retryable}`, beside the response's `hints` and `recovery` arrays (add those
    /// with `hint()` and `recoveryHint()`). `retryable` defaults to the code's (true for `rate_limited` and
    /// `unavailable`); a `timeout` that is not retryable gets michi's verify-first hint. One per response: a second
    /// call replaces it.
    ///
    /// # Errors
    ///
    /// Rejects an unknown `code`, a `code` over 4 KiB, a `message` or cause over 1 MiB, more than 10,000 causes, more
    /// than 16 MiB of strings in the call, or an error that would take the response past its 16 MiB total. The
    /// builder is unchanged on error.
    #[napi(
        catch_unwind,
        ts_args_type = "code: 'invalid_input' | 'not_found' | 'unauthorized' | 'forbidden' | 'conflict' | 'rate_limited' \
                        | 'unavailable' | 'timeout' | 'external_failure', message: string, \
                        causes?: Array<string> | undefined | null, retryable?: boolean | undefined | null"
    )]
    pub fn error(
        &mut self,
        code: Unknown<'_>,
        message: Unknown<'_>,
        causes: Option<Unknown<'_>>,
        retryable: Option<bool>,
    ) -> napi::Result<()> {
        let mut budget = Budget::new();
        let causes = List::optional(causes, "causes")?;
        if let Some(causes) = &causes {
            input::check_len("causes", causes.len(), MAX_HINTS)?;
        }
        let code = budget.string(code, "code", MAX_NAME_BYTES)?;
        let message = budget.string(message, "message", MAX_STRING_BYTES)?;
        let causes = match &causes {
            Some(causes) => budget.strings(causes, "causes", MAX_HINTS, "cause", MAX_STRING_BYTES)?,
            None => Vec::new(),
        };
        self.set_error(&code, message, causes, retryable)
    }

    /// Append a batch's per-operation outcomes as the list section `name`: `name[N]{index,operation,status,reason}:`,
    /// a row per operation sorted by `index`. The failed operations' recovery hints join the response's `recovery`.
    /// A partial batch is not an error: call `error()` when the call failed as a whole.
    ///
    /// # Errors
    ///
    /// Rejects an `index` that appears more than once across the three lists, a completed operation with a `reason`,
    /// more than 10,000 entries in a list, a `name`, `operation`, skipped `reason` or recovery `tool` over 4 KiB, a
    /// failed `reason` over 1 MiB, an `index` that is not an integer in `0..=2^53-1`, more than 16 MiB of strings in
    /// the call, or entries that would take the response past its 16 MiB total. The builder is unchanged on error.
    #[napi(
        catch_unwind,
        ts_args_type = "name: string, completed: Array<CompletedOp>, failed: Array<FailedOp>, skipped: Array<SkippedOp>"
    )]
    pub fn partial_success(
        &mut self,
        name: Unknown<'_>,
        completed: Unknown<'_>,
        failed: Unknown<'_>,
        skipped: Unknown<'_>,
    ) -> napi::Result<()> {
        let mut budget = Budget::new();
        let completed = List::new(completed, "completed")?;
        let failed = List::new(failed, "failed")?;
        let skipped = List::new(skipped, "skipped")?;
        input::check_len("completed", completed.len(), MAX_STEPS)?;
        input::check_len("failed", failed.len(), MAX_STEPS)?;
        input::check_len("skipped", skipped.len(), MAX_STEPS)?;
        // The section name is checked on its own and charged as structure (see `outcome_section_cost`), so the
        // report's own strings keep the whole per-call budget.
        let name = Budget::new().string(name, "name", MAX_NAME_BYTES)?;
        let completed = budget.completed_ops(&completed, MAX_STEPS)?;
        let failed = budget.failed_ops(&failed, MAX_STEPS)?;
        let skipped = budget.skipped_ops(&skipped, MAX_STEPS)?;
        self.add_partial_success(name, completed, failed, skipped)
    }

    /// Append pipeline state as the list section `name`: `name[N]{id,name,status,reason}:`, a row per step.
    ///
    /// # Errors
    ///
    /// Rejects an unknown `status`, a missing or unknown `reason` for `outcome_unknown`, `skipped` or `not_run`, a
    /// `reason` on any other status, more than 10,000 steps, a `name`, `id`, `status` or `reason` over 4 KiB, a step
    /// `name` over 1 MiB, more than 16 MiB of strings in the call, or steps that would take the response past its
    /// 16 MiB total. The builder is unchanged on error.
    #[napi(catch_unwind, ts_args_type = "name: string, steps: Array<PipelineStep>")]
    pub fn pipeline(&mut self, name: Unknown<'_>, steps: Unknown<'_>) -> napi::Result<()> {
        let mut budget = Budget::new();
        let steps = List::new(steps, "steps")?;
        input::check_len("steps", steps.len(), MAX_STEPS)?;
        // The section name is checked on its own; see `partial_success`.
        let name = Budget::new().string(name, "name", MAX_NAME_BYTES)?;
        let steps = budget.pipeline_steps(&steps, MAX_STEPS)?;
        self.add_pipeline(name, steps)
    }

    /// Append a status report: `tool` and `description` lines, then `items[N]{key,value,health,reason}:`. An item
    /// without `health` renders `null`. Add hints with `hint()`.
    ///
    /// # Errors
    ///
    /// Rejects an unknown `health`, more than 1,000 items, a `toolName` or key over 4 KiB, a `description`, value or
    /// `health` over 1 MiB, more than 16 MiB of strings in the call, or items that would take the response past its
    /// 16 MiB total. The builder is unchanged on error.
    #[napi(catch_unwind, ts_args_type = "toolName: string, description: string, items: Array<StatusItem>")]
    pub fn status(&mut self, tool_name: Unknown<'_>, description: Unknown<'_>, items: Unknown<'_>) -> napi::Result<()> {
        let mut budget = Budget::new();
        let items = List::new(items, "items")?;
        input::check_len("items", items.len(), MAX_FIELDS)?;
        let tool_name = budget.string(tool_name, "toolName", MAX_NAME_BYTES)?;
        let description = budget.string(description, "description", MAX_STRING_BYTES)?;
        let items = budget.status_items(&items, MAX_FIELDS)?;
        self.add_status(tool_name, description, items)
    }

    /// Append an already-done report: `operation`, `status: already_done` and `summary` lines.
    ///
    /// # Errors
    ///
    /// Rejects an `operation` over 4 KiB, a `summary` over 1 MiB, or text that would take the response past its
    /// 16 MiB total. The builder is unchanged on error.
    #[napi(catch_unwind, ts_args_type = "operation: string, summary: string")]
    pub fn already_done(&mut self, operation: Unknown<'_>, summary: Unknown<'_>) -> napi::Result<()> {
        let mut budget = Budget::new();
        let operation = budget.string(operation, "operation", MAX_NAME_BYTES)?;
        let summary = budget.string(summary, "summary", MAX_STRING_BYTES)?;
        self.add_already_done(operation, summary)
    }

    /// Append a contextual hint.
    ///
    /// # Errors
    ///
    /// Rejects a hint over 1 MiB (before copying out of V8), any hint after the 10,000th, and a hint that would push
    /// the response past its held or rendered limit.
    #[napi(catch_unwind, ts_args_type = "hint: string")]
    pub fn hint(&mut self, hint: Unknown<'_>) -> napi::Result<()> {
        if self.hint_count >= MAX_HINTS {
            return Err(napi::Error::from_reason(format!("cumulative hint count exceeds maximum of {MAX_HINTS}")));
        }
        let hint = Budget::new().string(hint, "hint", MAX_STRING_BYTES)?;
        self.add_hint(hint)
    }

    /// Append a recovery hint naming a tool.
    ///
    /// # Errors
    ///
    /// Rejects a `tool` over 4 KiB or `reason` over 1 MiB (before copying out of V8), any recovery hint after the
    /// 10,000th, and one that would push the response past its held or rendered limit.
    #[napi(catch_unwind, ts_args_type = "tool: string, reason?: string | undefined | null")]
    pub fn recovery_hint(&mut self, tool: Unknown<'_>, reason: Option<Unknown<'_>>) -> napi::Result<()> {
        if self.recovery_count >= MAX_HINTS {
            return Err(napi::Error::from_reason(format!(
                "cumulative recovery hint count exceeds maximum of {MAX_HINTS}"
            )));
        }
        let mut budget = Budget::new();
        let tool = budget.string(tool, "tool", MAX_NAME_BYTES)?;
        let reason = match reason {
            Some(v) if !input::is_nullish(v)? => Some(budget.string(v, "reason", MAX_STRING_BYTES)?),
            _ => None,
        };
        self.add_recovery_hint(tool, reason)
    }

    /// Set the caller's instruction for getting a cut TOON cell in full (e.g. `"full=true"`), delivered in `help[]`
    /// after the response's own hints when a cell was cut. Not called: the `truncated` block still reports each cut.
    /// Tool-author text, never data.
    ///
    /// # Errors
    ///
    /// Rejects a hint over 4 KiB (before copying out of V8), or one that would push the response past its held or
    /// rendered limit. A hint over 256 chars is accepted here but renders as a `toon_validation_failed` error block,
    /// like any other options michi-core's TOON validation rejects.
    #[napi(catch_unwind, ts_args_type = "hint: string")]
    pub fn truncation_hint(&mut self, hint: Unknown<'_>) -> napi::Result<()> {
        let hint = Budget::new().string(hint, "truncationHint", MAX_NAME_BYTES)?;
        self.set_truncation_hint(hint)
    }

    /// Attach a human-facing companion block (`audience: user`) for MCP callers. A second call replaces the first.
    ///
    /// # Errors
    ///
    /// Rejects text over 1 MiB (before copying out of V8), or text that would push the response past its held or
    /// rendered limit. The builder is unchanged on error.
    #[napi(catch_unwind, ts_args_type = "text: string")]
    pub fn human_content(&mut self, text: Unknown<'_>) -> napi::Result<()> {
        let text = Budget::new().string(text, "humanContent", MAX_STRING_BYTES)?;
        self.set_human_content(text)
    }

    /// Render the response as text: the error block, its sections in call order, then `help[]` and `recovery[]`. The
    /// one text render; see [`crate::response::AgentResponse::render`].
    #[napi(catch_unwind)]
    #[must_use]
    pub fn render_text(&self) -> String {
        self.inner.render(crate::response::OutputFormat::Text)
    }

    /// Render as a compact JSON string: `{"body":...,"error":{...},"sections":[...],"hints":[...],"recovery":[...],
    /// "isError":bool}`, with `error` and `sections` only when set.
    #[napi(catch_unwind)]
    #[must_use]
    pub fn render_json(&self) -> String {
        self.inner.render(crate::response::OutputFormat::Json)
    }

    /// Render just the `help[N]:` block — the three-surface seam for MCP
    /// frameworks assembling their own display body separately.
    #[napi(catch_unwind)]
    #[must_use]
    pub fn render_hints_only(&self) -> String {
        self.inner.render_hints_only()
    }

    /// Render for the given audience — `"assistant"` or `"user"`. `"user"`
    /// returns the `humanContent()` block if one was set, falling back to
    /// the same agent-oriented rendering `"assistant"` would produce
    /// otherwise — never an empty string. See [`Self::has_human_content`]
    /// to check for the fallback case ahead of time.
    ///
    /// # Errors
    ///
    /// Returns an error if `audience` is not a string, exceeds 16 bytes, or is anything other than `"assistant"`
    /// or `"user"`.
    #[napi(catch_unwind, ts_args_type = "audience: string")]
    pub fn render_for(&self, audience: Unknown<'_>) -> napi::Result<String> {
        let audience = Budget::new().string(audience, "audience", MAX_AUDIENCE_BYTES)?;
        self.render_for_str(&audience)
    }

    /// Whether `.humanContent()` was set on this builder.
    #[napi(catch_unwind)]
    #[must_use]
    pub fn has_human_content(&self) -> bool {
        self.inner.has_human_content()
    }

    /// Build the MCP `CallToolResult` for this response. Returns a real
    /// object, not a JSON string. `structuredContent` is included only with
    /// `{ structuredContent: true }`, as a parsed value, so TypeScript callers
    /// don't need to `JSON.parse()` it themselves.
    ///
    /// # Errors
    ///
    /// Returns an error only if michi's own `structured_content` is not valid JSON (it always is).
    #[napi(catch_unwind)]
    pub fn to_call_tool_result(&self, options: Option<JsCallToolResultOptions>) -> napi::Result<JsCallToolResult> {
        let structured = if options.unwrap_or_default().structured_content.unwrap_or(false) {
            crate::mcp::StructuredContent::Include
        } else {
            crate::mcp::StructuredContent::Omit
        };
        let mut result = self.inner.to_call_tool_result(structured);
        // Drop the raw JSON string immediately after parsing so large structured companions do not sit in memory
        // alongside the parsed `serde_json::Value` while content blocks are converted.
        let structured_content = result
            .structured_content
            .take()
            .map(|raw| serde_json::from_str(raw.as_str()))
            .transpose()
            .map_err(|e| napi::Error::from_reason(format!("structured_content was not valid JSON: {e}")))?;
        Ok(JsCallToolResult {
            content: result
                .content
                .into_iter()
                .map(|c| JsContentBlock {
                    content_type: "text".to_string(),
                    text: c.text,
                    annotations: JsAnnotations {
                        audience: c
                            .audience
                            .into_iter()
                            .map(|a| match a {
                                crate::audience::Audience::Assistant => "assistant".to_string(),
                                crate::audience::Audience::User => "user".to_string(),
                            })
                            .collect(),
                    },
                })
                .collect(),
            is_error: result.is_error,
            structured_content,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::num::JsInt;
    use super::*;

    fn new_response(name: impl Into<String>) -> JsAgentResponse {
        JsAgentResponse::from_name(name.into()).expect("a valid type name")
    }

    fn value(t: &str) -> JsToonValue {
        JsToonValue { r#type: t.to_string(), ..JsToonValue::default() }
    }

    #[test]
    fn js_agent_response_truncation_hint_reaches_toon_body() {
        let mut r = new_response("t".to_string());
        r.set_truncation_hint("full=true".to_string()).expect("fresh builder accepts a hint");
        r.add_items(
            vec![vec![JsToonValue { str_val: Some("a".repeat(500)), ..value("str") }]],
            vec!["a".to_string()],
            None,
        )
        .expect("valid rows");
        let out = r.render_text();
        assert_eq!(
            out,
            format!(
                "t[1]{{a}}:\n  {}\u{2026}\ntruncated[1]{{row,field,removed}}:\n  0,a,301\n\
                 help[1]: Cut cells are listed in the truncated block; use full=true for the full value",
                "a".repeat(199)
            )
        );
    }

    #[test]
    fn js_agent_response_items_then_render_text() {
        let mut r = new_response("issues".to_string());
        r.add_items(
            vec![vec![JsToonValue { int_val: Some(JsInt::try_from(1.0).expect("1 is a valid int")), ..value("int") }]],
            vec!["id".to_string()],
            None,
        )
        .unwrap();
        let out = r.render_text();
        assert!(out.starts_with("issues[1]{id}:"), "got: {out}");
    }

    #[test]
    fn js_agent_response_items_rejects_invalid_value_and_stays_usable() {
        let mut r = new_response("issue".to_string());
        // `value("int")` has no `int_val` set, so conversion must fail.
        let err = r
            .add_items(vec![vec![value("int")]], vec!["a".to_string()], None)
            .expect_err("int value missing intVal must be rejected before consuming the builder");
        assert!(err.reason.contains("intVal is missing"), "got: {}", err.reason);

        // The rejected call must not have consumed the builder via `take()`:
        // a subsequent valid call should still succeed.
        r.add_items(vec![vec![value("null")]], vec!["a".to_string()], None)
            .expect("builder still usable after rejection");
    }

    #[test]
    fn js_agent_response_kv_items_rejects_invalid_value_and_stays_usable() {
        let mut r = new_response("issue".to_string());
        // `value("int")` has no `int_val` set, so conversion must fail.
        let err = r
            .add_kv_items(vec![JsKvItem { key: "id".to_string(), value: value("int") }], None)
            .expect_err("int value missing intVal must be rejected before consuming the builder");
        assert!(err.reason.contains("intVal is missing"), "got: {}", err.reason);

        // The rejected call must not have consumed the builder via `take()`:
        // a subsequent valid call should still succeed.
        r.add_kv_items(vec![JsKvItem { key: "id".to_string(), value: value("null") }], None)
            .expect("builder still usable after rejection");
    }

    #[test]
    fn js_agent_response_kv_items_then_render_text() {
        let mut r = new_response("issue".to_string());
        r.add_kv_items(vec![JsKvItem { key: "id".to_string(), value: value("null") }], None).unwrap();
        let out = r.render_text();
        assert!(out.contains("id:"), "got: {out}");
    }

    #[test]
    fn js_agent_response_items_and_kv_items_render_both_in_call_order() {
        let int = |n: f64| JsToonValue { int_val: Some(JsInt::try_from(n).expect("a valid int")), ..value("int") };
        let kv_item = |n: f64| JsKvItem { key: "id".to_string(), value: int(n) };
        let mut r = new_response("issues".to_string());
        r.add_items(vec![vec![int(1.0)]], vec!["id".to_string()], None).unwrap();
        r.add_kv_items(vec![kv_item(99.0)], None).unwrap();
        assert_eq!(r.render_text(), "issues[1]{id}:\n  1\nid: 99");

        let mut flipped = new_response("issues".to_string());
        flipped.add_kv_items(vec![kv_item(1.0)], None).unwrap();
        flipped.add_items(vec![vec![int(99.0)]], vec!["id".to_string()], None).unwrap();
        assert_eq!(flipped.render_text(), "id: 1\nissues[1]{id}:\n  99");
    }

    #[test]
    fn js_agent_response_total_count_rides_on_the_section_and_shows_only_when_larger() {
        let int = |n: f64| JsToonValue { int_val: Some(JsInt::try_from(n).expect("a valid int")), ..value("int") };
        let count = |n: f64| Some(JsCount::try_from(n).expect("a valid count"));
        let mut r = new_response("t".to_string());
        r.add_items(vec![vec![int(1.0)]], vec!["id".to_string()], count(5.0)).unwrap();
        assert_eq!(r.render_text(), "t[1]{id}:\n  1\ntotalCount: 5");
        let mut same = new_response("t".to_string());
        same.add_items(vec![vec![int(1.0)]], vec!["id".to_string()], count(1.0)).unwrap();
        assert_eq!(same.render_text(), "t[1]{id}:\n  1");
        let mut kv = new_response("t".to_string());
        kv.add_kv_items(vec![JsKvItem { key: "id".to_string(), value: int(1.0) }], count(3.0)).unwrap();
        assert_eq!(kv.render_text(), "id: 1\ntotalCount: 3");
    }

    #[test]
    fn js_agent_response_hint_and_render_hints_only() {
        let mut r = new_response("t".to_string());
        r.add_kv_items(vec![], None).unwrap();
        r.add_hint("do this".to_string()).unwrap();
        assert_eq!(r.render_hints_only(), "help[1]: do this");
    }

    #[test]
    fn render_for_assistant_matches_render_text() {
        let mut r = new_response("issue".to_string());
        r.add_kv_items(
            vec![JsKvItem {
                key: "id".to_string(),
                value: JsToonValue { int_val: Some(JsInt::try_from(1.0).expect("1 is a valid int")), ..value("int") },
            }],
            None,
        )
        .unwrap();
        assert_eq!(r.render_for_str("assistant").unwrap(), r.render_text());
    }

    #[test]
    fn render_for_user_returns_human_content_when_set() {
        let mut r = new_response("t".to_string());
        r.add_kv_items(vec![], None).unwrap();
        r.set_human_content("hi there".to_string()).unwrap();
        assert_eq!(r.render_for_str("user").unwrap(), "hi there");
    }

    #[test]
    fn render_for_user_falls_back_when_unset() {
        let mut r = new_response("t".to_string());
        r.add_kv_items(vec![], None).unwrap();
        assert_eq!(r.render_for_str("user").unwrap(), r.render_text());
    }

    // --- With items() populated (not kv_items()) and human_content
    // never called, render_for('user') matches render_for('assistant') and
    // is non-empty. Neither clause was previously asserted at the NAPI layer. ---

    #[test]
    fn render_for_user_with_items_populated_matches_assistant_and_is_nonempty() {
        let mut r = new_response("issue".to_string());
        r.add_items(
            vec![vec![JsToonValue { str_val: Some("a".to_string()), ..value("str") }]],
            vec!["name".to_string()],
            None,
        )
        .unwrap();
        let user = r.render_for_str("user").unwrap();
        let assistant = r.render_for_str("assistant").unwrap();
        assert_eq!(
            user, assistant,
            "with human_content unset, 'user' must fall back to the same output as 'assistant'"
        );
        assert!(!user.is_empty(), "items() populated with at least one row must yield non-empty output");
    }

    #[test]
    fn render_for_rejects_unknown_audience() {
        let mut r = new_response("t".to_string());
        r.add_kv_items(vec![], None).unwrap();
        let err = r.render_for_str("nonsense").expect_err("should reject");
        assert!(err.reason.contains("nonsense"), "got: {}", err.reason);
    }

    #[test]
    fn has_human_content_reflects_whether_it_was_set() {
        let mut r = new_response("t".to_string());
        r.add_kv_items(vec![], None).unwrap();
        assert!(!r.has_human_content());
        r.set_human_content("hi".to_string()).unwrap();
        assert!(r.has_human_content());
    }

    #[test]
    fn js_agent_response_render_json_reflects_is_error() {
        let mut r = new_response("t".to_string());
        r.add_kv_items(vec![], None).unwrap();
        r.set_error("not_found", "gone".to_string(), Vec::new(), None).unwrap();
        assert!(r.render_json().contains("\"isError\":true"));
    }

    #[test]
    fn js_agent_response_hint_rejects_after_cumulative_limit_exceeded() {
        let mut r = new_response("t".to_string());
        r.add_kv_items(vec![], None).unwrap();
        for i in 0..MAX_HINTS {
            r.add_hint(format!("hint {i}")).expect("under limit should succeed");
        }
        let result = r.add_hint("one too many".to_string());
        assert!(result.is_err(), "expected error after exceeding MAX_HINTS cumulative hints");
    }

    #[test]
    fn js_agent_response_recovery_hint_rejects_after_cumulative_limit_exceeded() {
        let mut r = new_response("t".to_string());
        r.add_kv_items(vec![], None).unwrap();
        for _ in 0..MAX_HINTS {
            r.add_recovery_hint("retry".to_string(), None).expect("under limit should succeed");
        }
        let result = r.add_recovery_hint("retry".to_string(), None);
        assert!(result.is_err(), "expected error after exceeding MAX_HINTS cumulative recovery hints");
    }

    // --- Footprint caps: held memory (32 MiB) and render output (256 MiB) bound one AgentResponse across calls. ---

    fn big(len: usize) -> String {
        "x".repeat(len)
    }

    #[test]
    fn agent_response_hint_bytes_are_capped_across_calls() {
        let mut r = new_response("t".to_string());
        let mut accepted = 0;
        let err = loop {
            match r.add_hint(big(MAX_STRING_BYTES)) {
                Ok(()) => accepted += 1,
                Err(e) => break e,
            }
            assert!(accepted <= 32, "33 one-MiB hints were accepted; held cap did not trigger");
        };
        // Each 1 MiB hint holds 1 MiB + struct overhead, so 31 fit in 32 MiB and the 32nd passes it.
        assert_eq!(accepted, 31);
        assert!(err.reason.starts_with("response would hold "), "{}", err.reason);
        assert!(err.reason.ends_with(&format!(", maximum {}", input::MAX_HELD_BYTES)), "{}", err.reason);
        let rendered = r.render_text();
        assert!(rendered.len() <= input::MAX_HELD_BYTES + 4096, "rendered {} bytes", rendered.len());
        r.add_hint(String::new()).expect("an empty hint still fits under the remaining headroom");
    }

    #[test]
    fn agent_response_recovery_bytes_share_the_budget() {
        let mut r = new_response("t".to_string());
        for _ in 0..20 {
            r.add_hint(big(MAX_STRING_BYTES)).expect("20 MiB of hints fit");
        }
        let mut accepted = 0;
        let err = loop {
            match r.add_recovery_hint("retry".to_string(), Some(big(MAX_STRING_BYTES))) {
                Ok(()) => accepted += 1,
                Err(e) => break e,
            }
            assert!(accepted <= 32, "recovery hints are not charged to the response's footprint");
        };
        assert_eq!(accepted, 11, "20 MiB of hints + 11 recovery reasons leave less than 1 MiB");
        assert!(err.reason.starts_with("response would hold "), "{}", err.reason);
    }

    #[test]
    fn agent_response_human_content_is_capped() {
        let mut r = new_response("t".to_string());
        let err = r.set_human_content(big(MAX_STRING_BYTES + 1)).expect_err("over 1 MiB");
        assert_eq!(
            err.reason,
            format!("humanContent byte length {} exceeds maximum of {MAX_STRING_BYTES}", MAX_STRING_BYTES + 1)
        );
        assert!(!r.has_human_content(), "the builder is unchanged on error");
        r.set_human_content(big(MAX_STRING_BYTES)).expect("exactly 1 MiB is accepted");
        r.set_human_content("short".to_string()).expect("replacing returns the old bytes to the footprint");
        assert_eq!(r.render_for_str("user").expect("renders"), "short");
    }

    #[test]
    fn agent_response_sections_add_their_bytes_and_replaced_slots_return_theirs() {
        let cell = |len: usize| JsToonValue { str_val: Some(big(len)), ..value("str") };
        let rows = |n: usize| (0..n).map(|_| vec![cell(MAX_STRING_BYTES)]).collect::<Vec<_>>();
        let mut r = new_response("t".to_string());
        r.add_items(rows(16), vec!["v".to_string()], None).expect("16 MiB of cells fit");
        r.add_items(rows(10), vec!["v".to_string()], None).expect("16 + 10 MiB fit");
        let err =
            r.add_items(rows(10), vec!["v".to_string()], None).expect_err("26 + 10 MiB passes the 32 MiB held cap");
        assert!(err.reason.starts_with("response would hold "), "{}", err.reason);
        r.add_items(rows(4), vec!["v".to_string()], None)
            .expect("26 + 4 MiB still fit: the rejected call changed nothing");
        let kv = |n: usize| {
            (0..n).map(|i| JsKvItem { key: format!("k{i}"), value: cell(MAX_STRING_BYTES) }).collect::<Vec<_>>()
        };
        let err = r.add_kv_items(kv(3), None).expect_err("30 MiB of rows + 3 MiB of KV values pass 32 MiB");
        assert!(err.reason.starts_with("response would hold "), "{}", err.reason);
        r.add_kv_items(kv(1), None).expect("1 more MiB fits");
        // A replaced slot gives its old bytes back.
        r.set_truncation_hint("a".repeat(2000)).expect("fits");
        let after_first = r.tracker.footprint().held_bytes;
        r.set_truncation_hint("b".to_string()).expect("replacing returns the old bytes");
        assert!(r.tracker.footprint().held_bytes < after_first);
    }

    #[test]
    fn agent_response_empty_sections_are_charged_for_their_name_and_overhead() {
        // Each empty `items` / `kvItems` call still stores a section with a copy of the type name, so it costs bytes.
        for kv in [false, true] {
            let mut r = new_response("t".repeat(MAX_NAME_BYTES));
            let mut accepted = 0usize;
            while accepted <= 1_000_000 {
                let added = if kv { r.add_kv_items(vec![], None) } else { r.add_items(vec![], vec![], None) };
                if added.is_err() {
                    break;
                }
                accepted += 1;
            }
            // 32 MiB / (4 KiB name + Section struct) is about 8k sections; uncharged, the loop would run past a million.
            assert!(accepted < 9_000, "{accepted} empty sections accepted (kv: {kv})");
            assert!(accepted > 7_000, "{accepted} empty sections accepted (kv: {kv}): overhead too large");
        }
    }

    #[test]
    fn agent_response_rows_and_non_string_cells_are_charged_for_the_storage_they_keep() {
        // `Array(100000).fill([])`: no strings at all, yet every call keeps 100,000 row vectors.
        let empty_rows = || vec![Vec::<JsToonValue>::new(); MAX_ROWS];
        let mut r = new_response("t".to_string());
        let mut accepted = 0usize;
        let err = loop {
            match r.add_items(empty_rows(), vec![], None) {
                Ok(()) => accepted += 1,
                Err(e) => break e,
            }
            assert!(accepted < 1_000, "{accepted} calls of {MAX_ROWS} empty rows accepted: rows are not charged");
        };
        // 32 MiB / (100,000 rows * 24 bytes) is about 13 calls.
        assert!((8..20).contains(&accepted), "{accepted} calls of {MAX_ROWS} empty rows accepted");
        assert!(err.reason.starts_with("response would hold "), "{}", err.reason);
        assert!(err.reason.ends_with(&format!(", maximum {}", input::MAX_HELD_BYTES)), "{}", err.reason);

        // A cell that is not a string also keeps a `Value`, so a number-only table is not free either.
        let null_cell = || JsToonValue { r#type: "null".to_string(), ..JsToonValue::default() };
        let mut r = new_response("t".to_string());
        assert!(
            r.add_items(vec![vec![null_cell()]], vec!["a".to_string()], None).is_ok(),
            "a null cell is a valid cell"
        );
        let mut accepted = 0usize;
        while accepted < 100_000 {
            if r.add_items(vec![vec![null_cell(); MAX_FIELDS]; 300], vec![], None).is_err() {
                break;
            }
            accepted += 1;
        }
        // 300,000 cells * 24 bytes = 7.2 MB a call, so 4 fit in 32 MiB.
        assert!((2..10).contains(&accepted), "{accepted} calls of 300,000 non-string cells accepted");
    }

    // --- Hint() and recovery_hint() are independently capped;
    // exhausting hint_count must not affect recovery_count. ---

    #[test]
    fn hint_and_recovery_hint_are_independently_capped() {
        let mut r = new_response("t".to_string());
        r.add_kv_items(vec![], None).unwrap();
        for i in 0..MAX_HINTS {
            r.add_hint(format!("h{i}")).expect("hint calls under MAX_HINTS must all succeed");
        }
        // hint_count is now exhausted; recovery_count must be a separate counter,
        // still at 0, so this call must succeed rather than failing on account
        // of hint()'s exhausted cap.
        r.add_recovery_hint("retry".to_string(), None)
            .expect("recovery_hint must succeed after hint()'s cap is exhausted — the two counters are independent");
    }

    #[test]
    fn js_agent_response_to_call_tool_result_basic() {
        let mut r = new_response("issue".to_string());
        r.add_kv_items(
            vec![JsKvItem {
                key: "id".to_string(),
                value: JsToonValue { int_val: Some(JsInt::try_from(1.0).expect("1 is a valid int")), ..value("int") },
            }],
            None,
        )
        .unwrap();
        let result = r.to_call_tool_result(Some(JsCallToolResultOptions { structured_content: Some(true) })).unwrap();
        assert_eq!(result.content.len(), 1);
        assert_eq!(result.content[0].content_type, "text");
        assert_eq!(result.content[0].annotations.audience, vec!["assistant".to_string()]);
        assert!(!result.is_error);
    }

    #[test]
    fn js_agent_response_to_call_tool_result_reflects_is_error() {
        let mut r = new_response("t".to_string());
        r.add_kv_items(vec![], None).unwrap();
        r.set_error("not_found", "gone".to_string(), Vec::new(), None).unwrap();
        let result = r.to_call_tool_result(Some(JsCallToolResultOptions { structured_content: Some(true) })).unwrap();
        assert!(result.is_error);
    }

    #[test]
    fn js_agent_response_to_call_tool_result_structured_content_is_parsed_json() {
        let mut r = new_response("t".to_string());
        r.add_kv_items(vec![], None).unwrap();
        let result = r.to_call_tool_result(Some(JsCallToolResultOptions { structured_content: Some(true) })).unwrap();
        assert!(
            result.structured_content.as_ref().and_then(|v| v.get("isError")).is_some(),
            "got: {:?}",
            result.structured_content
        );
    }

    #[test]
    fn js_agent_response_to_call_tool_result_includes_user_block_with_correct_annotations() {
        let mut r = new_response("t".to_string());
        r.add_kv_items(vec![], None).unwrap();
        r.set_human_content("friendly summary".to_string()).unwrap();
        let result = r.to_call_tool_result(Some(JsCallToolResultOptions { structured_content: Some(true) })).unwrap();
        assert_eq!(result.content.len(), 2);
        assert_eq!(result.content[1].content_type, "text");
        assert_eq!(result.content[1].annotations.audience, vec!["user".to_string()]);
    }

    #[test]
    fn js_agent_response_human_content_adds_user_audience_block() {
        let mut r = new_response("t".to_string());
        r.add_kv_items(vec![], None).unwrap();
        r.set_human_content("friendly summary".to_string()).unwrap();
        let result = r.to_call_tool_result(Some(JsCallToolResultOptions { structured_content: Some(true) })).unwrap();
        assert_eq!(result.content.len(), 2);
        assert_eq!(result.content[1].text, "friendly summary");
        assert_eq!(result.content[1].annotations.audience, vec!["user".to_string()]);
    }

    // --- Render_json() on the spec's example builder state produces
    // real, parseable, distinguishable JSON. ---

    #[test]
    fn render_json_is_valid_json_distinct_from_render_text() {
        let mut r = new_response("issue".to_string());
        r.add_items(
            vec![vec![JsToonValue { str_val: Some("a".to_string()), ..value("str") }]],
            vec!["name".to_string()],
            None,
        )
        .unwrap();
        r.add_hint("h".to_string()).unwrap();

        let json = r.render_json();
        assert!(json.starts_with('{'), "got: {json}");
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("render_json output must parse as JSON");
        assert!(parsed.is_object(), "expected a JSON object, got: {parsed:?}");

        let toon = r.render_text();
        assert_ne!(json, toon, "render_json output must not be byte-identical to render_toon output");
    }

    // --- A recovery_hint added via the builder appears in
    // render_text() output, and presence vs. absence of a reason changes the
    // rendered output. ---

    #[test]
    fn builder_recovery_hint_appears_in_render_toon_output() {
        let mut r_no_reason = new_response("issue".to_string());
        r_no_reason
            .add_items(
                vec![vec![JsToonValue { str_val: Some("a".to_string()), ..value("str") }]],
                vec!["name".to_string()],
                None,
            )
            .unwrap();
        r_no_reason.add_recovery_hint("retry".to_string(), None).unwrap();
        let out_no_reason = r_no_reason.render_text();
        assert!(out_no_reason.contains("retry"), "got: {out_no_reason}");

        let mut r_with_reason = new_response("issue".to_string());
        r_with_reason
            .add_items(
                vec![vec![JsToonValue { str_val: Some("a".to_string()), ..value("str") }]],
                vec!["name".to_string()],
                None,
            )
            .unwrap();
        r_with_reason.add_recovery_hint("retry".to_string(), Some("r".to_string())).unwrap();
        let out_with_reason = r_with_reason.render_text();
        assert!(out_with_reason.contains("retry"), "got: {out_with_reason}");
        assert!(out_with_reason.contains('r'), "got: {out_with_reason}");

        assert_ne!(
            out_no_reason, out_with_reason,
            "presence of a reason must produce different render_text() output than its absence"
        );
    }

    // --- To_call_tool_result() succeeds for the fresh-builder and
    // items()-populated states (kv_items-populated and as_error states are
    // already covered by existing tests above). ---

    #[test]
    fn to_call_tool_result_ok_for_fresh_and_items_populated_states() {
        let r_fresh = new_response("issue".to_string());
        let result_fresh = r_fresh
            .to_call_tool_result(Some(JsCallToolResultOptions { structured_content: Some(true) }))
            .expect("fresh builder must produce Ok");
        assert!(
            result_fresh.structured_content.as_ref().is_some_and(serde_json::Value::is_object),
            "got: {:?}",
            result_fresh.structured_content
        );

        let mut r_items = new_response("issue".to_string());
        r_items
            .add_items(
                vec![vec![JsToonValue { str_val: Some("a".to_string()), ..value("str") }]],
                vec!["name".to_string()],
                None,
            )
            .unwrap();
        let result_items = r_items
            .to_call_tool_result(Some(JsCallToolResultOptions { structured_content: Some(true) }))
            .expect("items-populated builder must produce Ok");
        assert!(
            result_items.structured_content.as_ref().is_some_and(serde_json::Value::is_object),
            "got: {:?}",
            result_items.structured_content
        );
    }

    // --- Outcomes compose into the builder ---

    fn count(n: u32) -> JsCount {
        JsCount::try_from(f64::from(n)).expect("a valid count")
    }

    #[test]
    fn every_outcome_composes_into_one_response() {
        let mut r = new_response("batch");
        r.set_error("timeout", "POST /charge timed out".into(), vec!["socket closed".into()], Some(true))
            .expect("valid");
        let completed = vec![JsCompletedOp { index: count(0), operation: "symbols".into() }];
        let failed = vec![JsFailedOp {
            index: count(1),
            operation: "refs".into(),
            reason: "not indexed".into(),
            recovery: Some(super::super::hints::JsRecoveryHint { tool: "index".into(), reason: None }),
        }];
        r.add_partial_success("ops".into(), completed, failed, vec![]).expect("valid");
        let step = JsPipelineStep { id: "a".into(), name: "A".into(), status: "completed".into(), reason: None };
        r.add_pipeline("step".into(), vec![step]).expect("valid");
        r.add_status("tool-x".into(), "does x".into(), vec![]).expect("valid");
        r.add_already_done("delete".into(), "done".into()).expect("valid");
        assert_eq!(
            r.render_text(),
            "error: timeout\nmessage: POST /charge timed out\ncauses[1]: socket closed\nexit_code: 1\n\
             ops[2]{index,operation,status,reason}:\n  0,symbols,completed,null\n  1,refs,failed,not indexed\n\
             step[1]{id,name,status,reason}:\n  a,A,completed,null\n\
             tool: tool-x\ndescription: does x\nitems: []\ntotalCount: 0\n\
             operation: delete\nstatus: already_done\nsummary: done\n\
             recovery[1]{tool,params,reason}:\n  index,\"{}\",null"
        );
        let json: serde_json::Value = serde_json::from_str(&r.render_json()).expect("JSON");
        assert_eq!(
            json["error"],
            serde_json::json!({
                "code": "timeout",
                "message": "POST /charge timed out",
                "causes": ["socket closed"],
                "retryable": true
            })
        );
        let tool =
            r.to_call_tool_result(Some(JsCallToolResultOptions { structured_content: Some(true) })).expect("builds");
        assert!(tool.is_error);
        assert_eq!(tool.structured_content, Some(json));
    }

    #[test]
    fn outcome_inputs_are_checked_and_leave_the_builder_unchanged() {
        let mut r = new_response("t");
        let before = r.render_text();
        let before_fp = r.tracker.footprint();
        let err = r.set_error("bogus", "m".into(), vec![], None).expect_err("unknown code");
        assert!(err.reason.starts_with("unknown error code \"bogus\""), "{}", err.reason);
        let twice = vec![JsCompletedOp { index: count(0), operation: "a".into() }];
        let failed = vec![JsFailedOp { index: count(0), operation: "a".into(), reason: "x".into(), recovery: None }];
        let err = r.add_partial_success("ops".into(), twice, failed, vec![]).expect_err("index 0 twice");
        assert_eq!(err.reason, "operation index 0 has more than one outcome");
        let bad = JsPipelineStep { id: "a".into(), name: "A".into(), status: "skipped".into(), reason: None };
        r.add_pipeline("step".into(), vec![bad]).expect_err("skipped needs a reason");
        assert_eq!(r.render_text(), before);
        assert_eq!(r.tracker.footprint(), before_fp, "nothing was charged");
    }

    #[test]
    fn a_second_error_gives_back_the_first_errors_bytes() {
        let mut r = new_response("t");
        r.set_error("not_found", "x".repeat(1000), vec![], None).expect("fits");
        let first = r.tracker.footprint().held_bytes;
        r.set_error("not_found", "x".repeat(1000), vec![], None).expect("fits");
        assert_eq!(r.tracker.footprint().held_bytes, first, "replacing the error does not add up");
        r.add_already_done("op".into(), "s".into()).expect("fits");
        assert!(r.tracker.footprint().held_bytes > first, "an outcome section adds");
    }

    // The TypeScript type of `error`'s `code` lists every ErrorCode label (napi-derive cannot read it from the enum).
    #[test]
    fn error_code_union_names_every_error_code() {
        let src = include_str!("response.rs");
        let start = src.find("pub fn error(").expect("the method is declared");
        let declaration = &src[src[..start].rfind("#[napi(").expect("attribute")..start];
        for code in crate::ErrorCode::ALL {
            assert!(declaration.contains(&format!("'{}'", code.label())), "missing {} in {declaration}", code.label());
        }
    }

    // --- Footprint bound: every surface stays within core's Footprint for every ASCII byte. ---

    #[test]
    fn rendered_output_is_within_core_footprint_for_every_ascii_byte() {
        for byte in 0u8..0x80 {
            let text = char::from(byte).to_string().repeat(256);
            let kv = |name: &str| {
                let mut r = new_response(name);
                let value = JsToonValue { str_val: Some(text.clone()), ..value("str") };
                r.add_kv_items(vec![JsKvItem { key: "k".into(), value }], None).expect("fits");
                r
            };
            let table = |name: &str| {
                let mut r = new_response(name);
                let cell = JsToonValue { str_val: Some(text.clone()), ..value("str") };
                r.add_items(vec![vec![cell]], vec!["f".into()], None).expect("fits");
                r
            };
            let outcomes = || {
                let mut r = new_response("t");
                r.set_error("not_found", text.clone(), vec![text.clone()], None).expect("fits");
                let failed =
                    JsFailedOp { index: count(0), operation: text.clone(), reason: text.clone(), recovery: None };
                r.add_partial_success("ops".into(), vec![], vec![failed], vec![]).expect("fits");
                let step =
                    JsPipelineStep { id: text.clone(), name: text.clone(), status: "completed".into(), reason: None };
                r.add_pipeline("step".into(), vec![step]).expect("fits");
                let item = JsStatusItem {
                    key: "k".into(),
                    value: JsToonValue { str_val: Some(text.clone()), ..value("str") },
                    health: None,
                };
                r.add_status(text.clone(), text.clone(), vec![item]).expect("fits");
                r.add_already_done(text.clone(), text.clone()).expect("fits");
                r
            };
            for r in [kv("t"), table("t"), outcomes()] {
                let fp = r.tracker.footprint();
                assert_eq!(fp, r.inner.footprint());
                let text_out = r.render_text();
                let json_out = r.render_json();
                let tool = r
                    .to_call_tool_result(Some(JsCallToolResultOptions { structured_content: Some(true) }))
                    .expect("builds");
                assert!(
                    text_out.len() <= fp.text_bytes,
                    "byte {byte:#04x}: text {} > {}",
                    text_out.len(),
                    fp.text_bytes
                );
                assert!(
                    json_out.len() <= fp.json_bytes,
                    "byte {byte:#04x}: json {} > {}",
                    json_out.len(),
                    fp.json_bytes
                );
                let tool_total = tool.content.iter().map(|c| c.text.len()).sum::<usize>()
                    + tool.structured_content.as_ref().map_or(0, |v| v.to_string().len());
                assert!(
                    tool_total <= fp.call_tool_result_bytes,
                    "byte {byte:#04x}: tool {} > {}",
                    tool_total,
                    fp.call_tool_result_bytes
                );
            }
        }
    }
}

#[cfg(test)]
mod output_bound;
