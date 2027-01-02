use crate::budget::BudgetSummary;
use crate::error::DomainError;
use crate::hints::Hint;
use crate::json;
use crate::kv::KvItem;
use crate::partial_success::PartialSuccess;
use crate::pipeline::Pipeline;
use crate::provenance::ProvenanceBlock;
use crate::recovery::RecoveryHint;
use crate::section::{Section, SectionBody};
use crate::status::StatusResponse;
use crate::toon::{ListRef, ToonDocument, Value};

/// The serialisation format for `AgentResponse::render`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum OutputFormat {
    /// Plain-text TOON / kv format. Default.
    #[default]
    Text,
    /// Compact JSON object.
    ///
    /// **Unstable:** no consumer reads the JSON rendering yet, so its shape may change; [`OutputFormat::Text`] is
    /// stable. Stable once a tool's callers parse it.
    Json,
}

/// Default per-cell truncation limit used by [`AgentResponse::new`].
pub const DEFAULT_TRUNCATE_CELLS: usize = 200;

/// Builder for an agent-facing response: an ordered list of [`Section`]s, an optional error, budget report and
/// provenance block, hints and recovery hints.
///
/// It is the one composer and the one writer. Every outcome michi renders is a part of it: a [`DomainError`] is its
/// error block ([`error`](Self::error)), and a [`PartialSuccess`], [`StatusResponse`], [`Pipeline`] or already-done
/// report becomes sections ([`partial_success`](Self::partial_success), [`status`](Self::status),
/// [`pipeline`](Self::pipeline), [`already_done`](Self::already_done)). Their hints and recovery hints join the
/// response's one `help` and one `recovery` block, so a batch with results, per-op outcomes and an error is one valid
/// document on every surface. Each type's own `render` is this writer too.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct AgentResponse {
    /// The type name given to [`new`](Self::new): it names the sections that [`items`](Self::items) and
    /// [`kv_items`](Self::kv_items) append, and the empty list an untouched response renders.
    name: String,
    /// Per-cell cap for every `Toon` section, set with [`truncate_cells_at`](Self::truncate_cells_at).
    max_cell_len: usize,
    /// The caller's instruction for getting a cut cell in full, set with [`truncation_hint`](Self::truncation_hint).
    truncation_hint: Option<String>,
    /// Every block, in call order. The one place a response keeps its body.
    sections: Vec<Section>,
    /// Monotonic suffix counter used to assign distinct labels to `kv_items()` sugar sections when `name` is taken.
    kv_seq: usize,
    /// How many sections hold each name, so `kv_items()` finds a free label without scanning every section (a scan
    /// per call made repeated calls quadratic).
    #[allow(clippy::disallowed_types, reason = "internal name-to-count lookup, never rendered")]
    section_names: std::collections::HashMap<String, usize>,
    /// The `kv_items()` sugar section holding the type name, if any. `items()`, `status()` and `already_done()`
    /// rename it to the next free `{name}_kv_N` label when they claim that name.
    name_holder: Option<usize>,
    /// Response-level budget report, set with `budget()`.
    budget: Option<BudgetSummary>,
    /// Response-level provenance block, set with `provenance()`.
    provenance: Option<ProvenanceBlock>,
    /// The error this response reports, set with `error()`: rendered first, as the root `error`, `message` and `causes`
    /// keys.
    error: Option<DomainError>,
    /// Every hint in call order, each with who added it: the caller ([`hint`](Self::hint), [`hints`](Self::hints)) or
    /// a part ([`truncated_section`](Self::truncated_section)). `hints()` replaces only the caller's own, so no hint
    /// source drops another's.
    hints: Vec<(Hint, HintSource)>,
    recovery: Vec<RecoveryHint>,
    human_content: Option<String>,
}

/// Who added a hint: the caller, whose hints [`AgentResponse::hints`] replaces, or a part, whose hints stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HintSource {
    /// [`AgentResponse::hint`] or [`AgentResponse::hints`].
    Caller,
    /// A status report's hints or a cut section's `showing N of M` line.
    Part,
}

impl AgentResponse {
    /// Create a new, empty response for the given type name. The name labels the sections that
    /// [`items`](Self::items) and [`kv_items`](Self::kv_items) add. A response that never gets a section, budget,
    /// provenance or error renders `name: []` and `totalCount: 0`, the definitive empty list. An empty name has no
    /// list to render: `new("")` is [`empty`](Self::empty).
    #[must_use]
    pub fn new(type_name: impl Into<String>) -> Self {
        Self {
            name: type_name.into(),
            max_cell_len: DEFAULT_TRUNCATE_CELLS,
            truncation_hint: None,
            sections: Vec::new(),
            kv_seq: 0,
            section_names: Default::default(),
            name_holder: None,
            budget: None,
            provenance: None,
            error: None,
            hints: Vec::new(),
            recovery: Vec::new(),
            human_content: None,
        }
    }

    /// Create a response with no type name, for one built only from named parts: an [`error`](Self::error), a
    /// [`section`](Self::section), [`status`](Self::status), [`pipeline`](Self::pipeline),
    /// [`partial_success`](Self::partial_success), [`already_done`](Self::already_done), a budget or provenance. The
    /// type name only labels [`items`](Self::items) and [`kv_items`](Self::kv_items) and the empty list an untouched
    /// response renders, so those parts never need one. With nothing added it renders an empty body, not an empty
    /// list. Use [`new`](Self::new) when you call `items` or `kv_items`.
    ///
    /// ```
    /// use michi_core::{AgentResponse, DomainError, ErrorCode, OutputFormat};
    ///
    /// let e = DomainError::new(ErrorCode::NotFound, "no issue 7");
    /// assert_eq!(AgentResponse::empty().error(e).render(OutputFormat::Text), "error: not_found\nmessage: no issue 7");
    /// assert_eq!(AgentResponse::empty().render(OutputFormat::Text), "");
    /// ```
    #[must_use]
    pub fn empty() -> Self {
        Self::new(String::new())
    }

    /// Append a TOON list section named for the response's type: shorthand for
    /// `section(Section::toon(name, fields, rows))`. Every call adds a section, rendered in call order.
    ///
    /// Sections are root keys, and this shorthand gives each the same name, so for one list per response only: a
    /// second `items()` call repeats the key `name`, and the response renders the `toon_validation_failed` error
    /// naming it (and `is_error()` is true) instead of invalid TOON. Mixing with [`kv_items`](Self::kv_items) works
    /// while no KV key equals the type name. For several lists, give each its own name with
    /// `.section(Section::toon(distinct_name, ..))`. To report a total, build the section yourself and set
    /// [`Section::total_count`].
    #[must_use]
    pub fn items(mut self, rows: Vec<Vec<Value>>, fields: &[&str]) -> Self {
        let name = self.name.clone();
        self.commit_items_section(Section::toon(name, fields.iter().map(|s| (*s).to_string()).collect(), rows));
        self
    }

    /// Append a TOON list section for a cut list, in one call. The rows are `outcome.kept()`, each turned into a row by
    /// `row`; the section's total is `outcome.total_before()`; and, only when something was cut,
    /// [`TruncationOutcome::hint`](crate::truncation::TruncationOutcome::hint) (`showing {kept} of {total}; {guidance}`)
    /// is appended to the hints. michi builds the rows from the outcome itself, so the list's `[N]`, its `totalCount`
    /// and the `help[]` line all describe the same cut.
    ///
    /// `totalCount` renders only when `total_before` exceeds the rows kept.
    ///
    /// ```
    /// use michi_core::toon::Value;
    /// use michi_core::{truncate_by_count, AgentResponse, OutputFormat};
    ///
    /// let outcome = truncate_by_count(vec![1, 2, 3, 4], 2);
    /// let r = AgentResponse::new("issues").truncated_section(
    ///     "issues",
    ///     vec!["n".into()],
    ///     &outcome,
    ///     |n| vec![Value::Int(*n)],
    ///     "pass --limit 4",
    /// );
    /// assert_eq!(
    ///     r.render(OutputFormat::Text),
    ///     "issues[2]{n}:\n  1\n  2\ntotalCount: 4\nhelp[1]: showing 2 of 4; pass --limit 4"
    /// );
    /// ```
    #[must_use]
    pub fn truncated_section<T>(
        mut self,
        name: impl Into<String>,
        fields: Vec<String>,
        outcome: &crate::truncation::TruncationOutcome<T>,
        row: impl FnMut(&T) -> Vec<Value>,
        guidance: impl Into<String>,
    ) -> Self {
        let rows = outcome.kept().iter().map(row).collect();
        if let Some(hint) = outcome.hint(guidance) {
            self.hints.push((hint, HintSource::Part));
        }
        self.section(Section::toon(name, fields, rows).total_count(Some(outcome.total_before())))
    }

    /// Append a KV section named for the response's type: shorthand for `section(Section::kv(name, items))`. The name
    /// is not printed for a KV body. Every call adds a section, but the item keys are root keys: two calls sharing a
    /// key render the `toon_validation_failed` error naming it. See [`items`](Self::items); for several KV sections
    /// use `.section(Section::kv(name, ..))` and keep the keys distinct.
    #[must_use]
    pub fn kv_items(mut self, items: Vec<KvItem>) -> Self {
        let (section, next_seq) = self.next_kv_sugar_section(items, None);
        self.commit_kv_sugar_section(section, next_seq);
        self
    }

    /// True when a section already holds `candidate`.
    fn has_section_name(&self, candidate: &str) -> bool {
        self.section_names.contains_key(candidate)
    }

    /// Append `section`, counting its name.
    pub(crate) fn push_section(&mut self, section: Section) {
        *self.section_names.entry(section.name().to_string()).or_insert(0) += 1;
        self.sections.push(section);
    }

    /// Move the `kv_items()` section holding the type name, if any, to the next free `{name}_kv_N` label, so a block
    /// about to claim the type name does not share it.
    fn release_type_name(&mut self) {
        let Some(idx) = self.name_holder.take() else { return };
        let (new_name, next_seq) = self.pick_kv_sugar_name();
        self.kv_seq = next_seq;
        if let Some(n) = self.section_names.get_mut(&self.name) {
            *n -= 1;
            if *n == 0 {
                self.section_names.remove(&self.name);
            }
        }
        *self.section_names.entry(new_name.clone()).or_insert(0) += 1;
        if let Some(s) = self.sections.get_mut(idx) {
            s.rename(new_name);
        }
    }

    /// True when appending a section named `name` would rename the `kv_items()` section holding the type name.
    #[cfg_attr(not(feature = "napi"), allow(dead_code))]
    pub(crate) fn would_rename_for(&self, name: &str) -> bool {
        self.name_holder.is_some() && name == self.name
    }

    /// Pick a unique label for a `kv_items()` sugar section without mutating `self`: uses `self.name` when no
    /// section has taken it yet, otherwise `{name}_kv`, `{name}_kv_2`, `{name}_kv_3`, ...
    fn pick_kv_sugar_name(&self) -> (String, usize) {
        if self.kv_seq == 0 && !self.has_section_name(&self.name) {
            return (self.name.clone(), 0);
        }
        let mut seq = self.kv_seq;
        loop {
            seq += 1;
            let candidate = if seq == 1 { format!("{}_kv", self.name) } else { format!("{}_kv_{seq}", self.name) };
            if !self.has_section_name(&candidate) {
                return (candidate, seq);
            }
        }
    }

    /// Build a `kv_items()` sugar section and the next sequence number without mutating `self`.
    pub(crate) fn next_kv_sugar_section(&self, items: Vec<KvItem>, total: Option<usize>) -> (Section, usize) {
        let (name, next_seq) = self.pick_kv_sugar_name();
        (Section::kv_auto(name, items).total_count(total), next_seq)
    }

    /// Commit a section previously constructed by [`Self::next_kv_sugar_section`].
    pub(crate) fn commit_kv_sugar_section(&mut self, section: Section, next_seq: usize) {
        self.kv_seq = next_seq;
        if section.name() == self.name {
            self.name_holder = Some(self.sections.len());
        }
        self.push_section(section);
    }

    /// Append a `Toon` section from `items()` sugar, renaming the earlier `kv_items()` section that holds `self.name`.
    pub(crate) fn commit_items_section(&mut self, section: Section) {
        self.release_type_name();
        self.push_section(section);
    }

    /// Append a section of a composed report (`status()`, `already_done()`), renaming the earlier `kv_items()`
    /// section that holds `self.name` when this one is named the same.
    pub(crate) fn commit_report_section(&mut self, section: Section) {
        if section.name() == self.name {
            self.release_type_name();
        }
        self.push_section(section);
    }

    // In-place mutators: the consuming builders are these plus `self`, and the NAPI class, which holds the response
    // behind `&mut self`, calls them directly.

    /// Append a caller hint in place; see [`hint`](Self::hint).
    pub(crate) fn push_hint(&mut self, hint: Hint) {
        self.hints.push((hint, HintSource::Caller));
    }

    /// Append a recovery hint in place; see [`recovery_hint`](Self::recovery_hint).
    pub(crate) fn push_recovery(&mut self, r: RecoveryHint) {
        self.recovery.push(r);
    }

    /// Set the error in place; see [`error`](Self::error).
    pub(crate) fn set_error(&mut self, error: DomainError) {
        self.error = Some(error);
    }

    /// Set the truncation hint in place; see [`truncation_hint`](Self::truncation_hint).
    pub(crate) fn set_truncation_hint(&mut self, hint: String) {
        self.truncation_hint = Some(hint);
    }

    /// Set the human-facing block in place; see [`human_content`](Self::human_content).
    pub(crate) fn set_human_content(&mut self, text: String) {
        self.human_content = Some(text);
    }

    /// Append a section. Sections render in call order, the one place a response keeps its body: the caller owns
    /// ordering.
    ///
    /// The response's cell cap ([`truncate_cells_at`](Self::truncate_cells_at)) and truncation hint apply to every
    /// `Toon` body. A section's `totalCount` comes from [`Section::total_count`]. Each section is a root key of the
    /// document, so names must be distinct (see [`Section`]).
    #[must_use]
    pub fn section(mut self, section: Section) -> Self {
        self.push_section(section);
        self
    }

    /// Attach the response-level budget report; one per response, a second call replaces the first. It renders as a
    /// `budget:` block after the last section (see [`BudgetSummary`] for what it carries), and the per-section
    /// roll-up appears only when the response has two or more sections. michi renders the report; it never computes
    /// it.
    ///
    /// A response with a budget or provenance but no section has no body of its own: the empty `type: []` line that
    /// an untouched response renders is left out.
    #[must_use]
    pub fn budget(mut self, budget: BudgetSummary) -> Self {
        self.budget = Some(budget);
        self
    }

    /// Attach the response-level provenance block; one per response, a second call replaces the first. It renders as
    /// a `provenance:` block after `budget:` (see [`ProvenanceBlock`]).
    #[must_use]
    pub fn provenance(mut self, provenance: ProvenanceBlock) -> Self {
        self.provenance = Some(provenance);
        self
    }

    /// Report `error` as this response's error; one per response, a second call replaces the first. It renders
    /// first, before every section, as the root keys `error: <code>`, `message: …`, and `causes[N]: …` (when there are
    /// causes), the same lines [`DomainError::render`] writes. Its hints lead the response's one
    /// `help` block and its recovery hint leads the one `recovery` table. The response is an error on every surface.
    ///
    /// In JSON the error is one object, `"error": {"code", "message", "causes", "retryable"}`, next to the response's
    /// `hints` and `recovery` arrays: the only error shape michi writes. A response that fails validation (an invalid
    /// section, two blocks writing one root key) writes the same object, with code `toon_validation_failed` or
    /// `kv_validation_failed`. When it also holds this error, this error stays the error on every surface and the
    /// failure becomes its last cause (`toon_validation_failed: …`), so neither hides the other.
    ///
    /// ```
    /// use michi_core::{AgentResponse, DomainError, ErrorCode, OutputFormat};
    ///
    /// let e = DomainError::new(ErrorCode::NotFound, "no issue 7").hint("list issues first");
    /// let r = AgentResponse::new("issue").error(e.clone());
    /// assert_eq!(r.render(OutputFormat::Text), e.render(OutputFormat::Text));
    /// assert_eq!(
    ///     r.render(OutputFormat::Text),
    ///     "error: not_found\nmessage: no issue 7\nhelp[1]: list issues first"
    /// );
    /// assert!(r.is_error());
    /// ```
    #[must_use]
    pub fn error(mut self, error: DomainError) -> Self {
        self.set_error(error);
        self
    }

    /// Append a batch's per-operation outcomes as a TOON list section named `name`: one row per operation, sorted by
    /// index, `{index,operation,status,reason}` with `status` `completed`, `failed` or `skipped` and `reason` the
    /// failure reason, the skip token or `null`. The failed operations' recovery hints are appended to the response's
    /// recovery hints (in index order), so the document keeps one `recovery` table. A partial batch does not make the
    /// response an error; call [`error`](Self::error) when the call failed as a whole.
    ///
    /// ```
    /// use michi_core::{AgentResponse, CompletedOp, FailedOp, OutputFormat, PartialSuccess, SkippedOp};
    ///
    /// let ops = PartialSuccess::try_new(
    ///     vec![CompletedOp::new(0, "symbols")],
    ///     vec![FailedOp::new(1, "refs", "not indexed")],
    ///     vec![SkippedOp::new(2, "search").reason("budget_exhausted")],
    /// )?;
    /// assert_eq!(
    ///     AgentResponse::new("batch").partial_success("ops", ops).render(OutputFormat::Text),
    ///     "ops[3]{index,operation,status,reason}:\n  0,symbols,completed,null\n  1,refs,failed,not indexed\n  \
    ///      2,search,skipped,budget_exhausted"
    /// );
    /// # Ok::<(), michi_core::DuplicateOpIndex>(())
    /// ```
    ///
    /// **Unstable:** no consumer reports partial success yet. Stable with the
    /// [`partial_success`](crate::partial_success) module.
    #[must_use]
    pub fn partial_success(mut self, name: impl Into<String>, outcome: PartialSuccess) -> Self {
        self.recovery.extend(outcome.recovery_hints());
        let fields = crate::partial_success::FIELDS.map(String::from).to_vec();
        self.section(Section::toon(name, fields, outcome.rows()))
    }

    /// Append a status report as two sections: `tool` and `description` as a KV section named `status`, then the
    /// `items[N]{key,value,health,reason}:` list. Add hints for the agent with [`hint`](Self::hint).
    ///
    /// **Unstable:** no consumer renders a status report yet. Stable with the [`status`](crate::status) module.
    #[must_use]
    pub fn status(mut self, status: StatusResponse) -> Self {
        let [head, items] = status.sections();
        self.commit_report_section(head);
        self.commit_report_section(items);
        self
    }

    /// Append a pipeline's state as a TOON list section named `name`: `{id,name,status,reason}`, one row per step in
    /// declaration order, `status` the [`StepStatus::label`](crate::pipeline::StepStatus::label) and `reason` its
    /// reason or `null`. A `michi-pipeline` run record composes through its `to_pipeline()`.
    ///
    /// **Unstable:** no consumer renders a pipeline yet. Stable with the [`pipeline`](crate::pipeline) module.
    #[must_use]
    pub fn pipeline(self, name: impl Into<String>, pipeline: Pipeline) -> Self {
        let fields = crate::pipeline::FIELDS.map(String::from).to_vec();
        self.section(Section::toon(name, fields, pipeline.rows()))
    }

    /// Append an already-done report as a KV section named `already_done`: `operation: …`, `status: already_done`,
    /// `summary: …`. Use it when an idempotency check found the operation completed in an earlier call.
    ///
    /// **Unstable:** no consumer reports an already-done operation yet. Stable once an idempotent command reports
    /// through it.
    #[must_use]
    pub fn already_done(mut self, operation: impl Into<String>, summary: impl Into<String>) -> Self {
        self.commit_report_section(crate::resilience::already_done_section(operation.into(), summary.into()));
        self
    }

    /// Append a contextual hint.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.push_hint(Hint::new(hint));
        self
    }

    /// Replace the hints added with [`hint`](Self::hint) and `hints`. The hints a part brought keep their place: the
    /// `showing N of M` line of a [`truncated_section`](Self::truncated_section) and the error's hints. The new hints
    /// follow them.
    ///
    /// ```
    /// use michi_core::{truncate_by_count, AgentResponse, Hint};
    ///
    /// let outcome = truncate_by_count(vec![1, 2, 3], 1);
    /// let r = AgentResponse::new("t")
    ///     .hint("replaced")
    ///     .truncated_section("n", vec!["n".into()], &outcome, |n| vec![(*n).into()], "pass --limit 3")
    ///     .hints(vec![Hint::new("mine")]);
    /// assert_eq!(r.render_hints_only(), "help[2]: showing 1 of 3; pass --limit 3,mine");
    /// ```
    #[must_use]
    pub fn hints(mut self, hints: Vec<Hint>) -> Self {
        self.hints.retain(|(_, source)| *source == HintSource::Part);
        self.hints.extend(hints.into_iter().map(|h| (h, HintSource::Caller)));
        self
    }

    /// Append a recovery hint.
    #[must_use]
    pub fn recovery_hint(mut self, r: RecoveryHint) -> Self {
        self.push_recovery(r);
        self
    }

    /// Set the max string cell length, in chars, before truncation on the TOON path. Default:
    /// [`DEFAULT_TRUNCATE_CELLS`].
    ///
    /// The limit counts characters before TOON escaping and quoting, so a cell that needs quotes or escapes is
    /// written longer than `limit` (see [`crate::toon::ToonOptions::max_cell_len`]). The KV path is never truncated.
    ///
    /// The cap shapes the text render only. The JSON `sections` (and so `structuredContent`) carry every cell in full:
    /// they are the canonical data, and the text is the token-saving view of it.
    #[must_use]
    pub fn truncate_cells_at(mut self, limit: usize) -> Self {
        self.max_cell_len = limit;
        self
    }

    /// Set the caller's instruction for getting a cut TOON cell in full. When a cell was cut, michi adds one line to
    /// `help[]` (after your own hints) that names the `truncated` block and this instruction. At most
    /// [`crate::toon::MAX_TRUNCATION_HINT_CHARS`] chars: a longer hint renders the `toon_validation_failed` error.
    /// Unset by default: michi never invents a parameter the tool may not have, and the `truncated` block still
    /// reports each cut. Pass tool-author text, never data.
    #[must_use]
    pub fn truncation_hint(mut self, hint: impl Into<String>) -> Self {
        self.set_truncation_hint(hint.into());
        self
    }

    /// Attach a human-facing companion block (`audience: user`).
    ///
    /// **Unstable:** no consumer sends user-facing content yet. Stable with the [`audience`](crate::audience) module.
    #[must_use]
    pub fn human_content(mut self, text: impl Into<String>) -> Self {
        self.set_human_content(text.into());
        self
    }

    /// The error's hints, the response's hints in call order, then michi's own truncation line when there is one: a
    /// single `help` block.
    fn hints_with(&self, extra: &[Hint]) -> Vec<Hint> {
        let first = self.error.as_ref().map_or(&[][..], DomainError::hints);
        let mut all = Vec::with_capacity(first.len() + self.hints.len() + extra.len());
        all.extend(first.iter().cloned());
        all.extend(self.hints.iter().map(|(h, _)| h.clone()));
        all.extend(extra.iter().cloned());
        all
    }

    /// The error's recovery hint, then the response's own: a single `recovery` block.
    fn recovery_list(&self) -> std::borrow::Cow<'_, [RecoveryHint]> {
        match self.error.as_ref().and_then(DomainError::get_recovery) {
            None => std::borrow::Cow::Borrowed(&self.recovery),
            Some(first) => {
                let mut all = Vec::with_capacity(1 + self.recovery.len());
                all.push(first.clone());
                all.extend(self.recovery.iter().cloned());
                std::borrow::Cow::Owned(all)
            }
        }
    }

    /// The list a `Toon` section renders: borrowed from the section, with the response's cell cap and truncation hint.
    /// Nothing is copied, so validating and rendering cost what the output costs, not a second copy of the rows.
    fn list_ref<'a>(&'a self, name: &'a str, fields: &'a [String], rows: &'a [Vec<Value>]) -> ListRef<'a> {
        ListRef {
            type_name: name,
            fields,
            rows,
            max_cell_len: self.max_cell_len,
            truncation_hint: self.truncation_hint.as_deref(),
        }
    }

    /// The blocks to render: the sections, or, for a response with nothing at all, the one empty list that names
    /// its type. An error, budget or provenance block stands alone, with no empty list before it, and a response
    /// without a type name ([`empty`](Self::empty)) has no empty list to render.
    fn blocks(&self) -> std::borrow::Cow<'_, [Section]> {
        if self.sections.is_empty()
            && self.budget.is_none()
            && self.provenance.is_none()
            && self.error.is_none()
            && !self.name.is_empty()
        {
            std::borrow::Cow::Owned(vec![Section::toon(self.name.as_str(), Vec::new(), Vec::new())])
        } else {
            std::borrow::Cow::Borrowed(&self.sections)
        }
    }

    /// One section as an envelope part, and michi's own cut-cell help line when it has one.
    fn section_part<'a>(&self, s: &'a Section) -> (Part<'a>, Option<Hint>) {
        let total = s.reported_total();
        let name = s.name();
        match s.body() {
            SectionBody::Toon { fields, rows } => {
                match ToonDocument::validate_list(self.list_ref(name, fields, rows)) {
                    Ok(doc) => {
                        let list = doc.render_list();
                        let cuts = list
                            .cuts
                            .iter()
                            .map(|&(row, field, removed)| crate::toon::table::Cut {
                                section: name,
                                row,
                                field: fields.get(field).map_or("", String::as_str),
                                removed,
                            })
                            .collect();
                        (Part::ok(name, list.text, cuts, total), list.extra_hint.map(Hint::new))
                    }
                    Err(e) => (Part::failed(name, "toon_validation_failed", e.to_string()), None),
                }
            }
            SectionBody::Kv(items) => (kv_part(name, items, total), None),
            // One string value under the section's name, escaped like any other value: prose cannot start a line
            // of its own, so it cannot forge a `help[]` line or break the document.
            SectionBody::Text { text, .. } => {
                let mut line = String::with_capacity(name.len() + text.len() + 6);
                crate::toon::push_escaped_key(&mut line, name);
                line.push_str(": ");
                crate::toon::push_escaped_value(&mut line, text);
                (Part::ok(name, line, Vec::new(), total), None)
            }
        }
    }

    /// Whether each block fails validation, without rendering it.
    fn failed_flags(&self) -> Vec<bool> {
        self.blocks()
            .iter()
            .map(|s| match s.body() {
                SectionBody::Toon { fields, rows } => {
                    ToonDocument::validate_list(self.list_ref(s.name(), fields, rows)).is_err()
                }
                SectionBody::Kv(items) => crate::kv::validate_keys(items).is_err(),
                SectionBody::Text { .. } => false,
            })
            .collect()
    }

    /// The first key the body cannot render, or `None`. Sections render as root keys (a TOON list or text section
    /// under its name, a KV section as its item keys), beside the keys michi writes itself
    /// ([`crate::toon::RESERVED_ROOT_KEYS`]: the envelope blocks, the keys that follow a body, and the error
    /// document's keys). The reserved names are claimed whether or not michi writes that block here, so validity
    /// never depends on the caller's data, and a success response cannot carry `error:` or `message:` lines.
    /// `failed[i]` says whether block `i` failed validation: it writes no keys here, because its failure joins the
    /// one `error` object as a cause (see [`body`](Self::body)), so any number of failed blocks is no collision.
    /// Provenance labels sit one level down (see [`crate::provenance::label_collision`]).
    fn root_collision(&self, failed: &[bool]) -> Option<String> {
        let blocks = self.blocks();
        let mut seen: std::collections::HashSet<&str> = crate::toon::RESERVED_ROOT_KEYS.into_iter().collect();
        for (s, failed) in blocks.iter().zip(failed) {
            if *failed {
                continue;
            }
            match s.body() {
                SectionBody::Toon { .. } | SectionBody::Text { .. } => {
                    if !seen.insert(s.name()) {
                        return Some(s.name().to_string());
                    }
                }
                SectionBody::Kv(items) => {
                    for item in items {
                        if !seen.insert(item.key.as_str()) {
                            return Some(item.key.clone());
                        }
                    }
                }
            }
        }
        // Section names must also be distinct across all sections (including `Section::kv`, whose name labels it in
        // JSON `sections`, `totalCount`, and the budget roll-up even though its item keys are the root keys). The KV
        // head of a composed report (`status`, `already_done`) is left out: michi fixes that label and the caller
        // cannot rename it, so `new("status").status(s).items(rows)` stays valid.
        let mut seen_sections = std::collections::HashSet::with_capacity(blocks.len());
        for (s, failed) in blocks.iter().zip(failed) {
            if *failed || s.has_library_label() {
                continue;
            }
            if !seen_sections.insert(s.name()) {
                return Some(s.name().to_string());
            }
        }
        let p = self.provenance.as_ref()?;
        crate::provenance::label_collision(p).map(str::to_string)
    }

    /// The body: the error block, sections, `budget:`, `provenance:`.
    ///
    /// Blocks are joined with one LF and empty ones are skipped. `truncated` and `totalCount` are root keys, so they
    /// may appear once: when one block has them they stay inline after its list; when two or more do, each becomes
    /// one table with a leading `section` column, after the last block.
    ///
    /// Validation failures of the response's own shape (every block that failed, and the first root key two blocks
    /// write) never hide the caller's [`DomainError`] and never hide each other: there is one error block. When the
    /// caller set an error it is the error block, with every failure added after its own causes
    /// (`toon_validation_failed: …`), and a failed block writes no lines of its own. Without a caller's error the
    /// first failure is the error block and the others are its causes. Either way [`Body::failures`] carries them to
    /// the JSON `error` object, so text and JSON report the same error.
    ///
    /// The flag is whether this response is an error: `error()` or a validation failure. Every output
    /// surface reads its error flag from here so text, JSON and MCP never disagree.
    fn body(&self) -> Body<'_> {
        let blocks = self.blocks();
        let mut parts: Vec<Part<'_>> = Vec::with_capacity(blocks.len());
        let mut flags: Vec<bool> = Vec::with_capacity(blocks.len());
        let mut extras: Vec<Hint> = Vec::new();
        for s in blocks.iter() {
            let (part, extra) = self.section_part(s);
            flags.push(part.failure.is_some());
            // One line per cut response is enough: every section's line says the same thing.
            if let Some(h) = extra {
                if !extras.contains(&h) {
                    extras.push(h);
                }
            }
            parts.push(part);
        }
        // Two blocks writing one root key would be invalid TOON. Like any other bad input the whole body becomes the
        // visible validation error, so the caller sees it instead of a document a decoder rejects.
        let mut failures: Vec<Failure> = parts.iter().filter_map(|p| p.failure.clone()).collect();
        if let Some(key) = self.root_collision(&flags) {
            failures.push(Failure::collision(&key));
            let error = self.error_block(&failures);
            let text = match &error {
                Some(e) => {
                    let mut out = String::new();
                    crate::error::push_error_fields(&mut out, e);
                    out
                }
                None => failures[0].body(&failures[1..]),
            };
            return Body { text, is_error: true, extra: Vec::new(), error, failures, has_cell_cuts: false };
        }
        let error = self.error_block(&failures);
        let cutters = parts.iter().filter(|p| !p.cuts.is_empty()).count();
        let has_cell_cuts = cutters > 0;
        let totals = parts.iter().filter(|p| p.total.is_some()).count();
        let mut out = if error.is_none() && parts.len() == 1 && parts[0].failure.is_none() {
            let p = &mut parts[0];
            let mut text = std::mem::take(&mut p.text);
            if cutters == 1 {
                crate::toon::table::push_truncated(&mut text, &p.cuts, false);
            }
            if let (1, Some(n)) = (totals, p.total) {
                push_total_count_line(&mut text, n);
            }
            text
        } else {
            let mut out = String::with_capacity(parts.iter().map(|p| p.text.len() + 24).sum::<usize>() + 256);
            if let Some(e) = &error {
                crate::error::push_error_fields(&mut out, e);
            }
            let mut lead_written = false;
            for p in &parts {
                // One `error` object per document: with the caller's error leading, every failed block is a cause of
                // it, and without one the first failed block writes the lines, the others being its causes.
                match &p.failure {
                    None => join_block(&mut out, &p.text),
                    Some(f) if error.is_none() && !lead_written => {
                        lead_written = true;
                        join_block(&mut out, &f.body(&failures[1..]));
                    }
                    Some(_) => {}
                }
                if cutters == 1 {
                    crate::toon::table::push_truncated(&mut out, &p.cuts, false);
                }
                if let (1, Some(n)) = (totals, p.total) {
                    push_total_count_line(&mut out, n);
                }
            }
            out
        };
        if cutters >= 2 {
            let cuts: Vec<crate::toon::table::Cut<'_>> = parts.iter().flat_map(|p| p.cuts.iter().cloned()).collect();
            crate::toon::table::push_truncated(&mut out, &cuts, true);
        }
        if totals >= 2 {
            use crate::toon::table::{self, Cell};
            table::push_header(&mut out, "totalCount", totals, ["section", "total"]);
            for p in &parts {
                if let Some(total) = p.total {
                    table::push_row(&mut out, &[Cell::Str(p.name), Cell::count(total)]);
                }
            }
        }
        if let Some(b) = &self.budget {
            join_block(&mut out, &crate::budget::render_budget_block(b, &self.sections, has_cell_cuts));
        }
        if let Some(p) = &self.provenance {
            join_block(&mut out, &crate::provenance::render_provenance_block(p));
        }
        let is_error = !failures.is_empty() || error.is_some();
        Body { text: out, is_error, extra: extras, error, failures, has_cell_cuts }
    }

    /// The error block the response renders: the caller's error, with every failure added as a cause after its own
    /// when the response's shape also failed validation, so none hides another. `None` without a caller's error.
    fn error_block(&self, failures: &[Failure]) -> Option<std::borrow::Cow<'_, DomainError>> {
        let e = self.error.as_ref()?;
        Some(if failures.is_empty() {
            std::borrow::Cow::Borrowed(e)
        } else {
            std::borrow::Cow::Owned(failures.iter().fold(e.clone(), |e, f| e.cause(f.cause())))
        })
    }

    /// Compose the text document: body, help block, recovery block. Each part is a TOON 4.4 document without a
    /// trailing newline and the append helpers join them with one LF, so the result is one root object whose keys
    /// are unique (the body cannot use `totalCount`, `help`, `recovery` or `truncated`). Appends to `body` in place.
    fn finish_text(&self, mut body: String, extra: &[Hint]) -> String {
        let hints = self.hints_with(extra);
        let recovery = self.recovery_list();
        if !hints.is_empty() || !recovery.is_empty() {
            body.reserve(1 + hints.len() * 60 + recovery.len() * 80);
        }
        crate::hints::append_hints(&mut body, &hints);
        crate::recovery::append_recovery(&mut body, &recovery);
        body
    }

    /// Render the response in the requested format.
    #[must_use]
    pub fn render(&self, format: OutputFormat) -> String {
        match format {
            OutputFormat::Text => self.render_text(),
            OutputFormat::Json => self.render_json(),
        }
    }

    fn render_text(&self) -> String {
        let body = self.body();
        self.finish_text(body.text, &body.extra)
    }

    /// Whether this response is an error: `error()` was called, or the response failed validation (a
    /// section's TOON rows or KV items, or two blocks writing one root key), which renders the
    /// `toon_validation_failed` or `kv_validation_failed` error. Validates without rendering.
    #[must_use]
    pub fn is_error(&self) -> bool {
        if self.error.is_some() {
            return true;
        }
        let failed = self.failed_flags();
        failed.contains(&true) || self.root_collision(&failed).is_some()
    }

    /// Render just the `help[N]:` block: the error's hints, then the response's own.
    #[must_use]
    pub fn render_hints_only(&self) -> String {
        crate::hints::render_hints(&self.hints_with(&[]))
    }

    /// Render for the given audience.
    ///
    /// **Unstable:** no consumer renders per audience yet. Stable with the [`audience`](crate::audience) module.
    #[must_use]
    pub fn render_for(&self, audience: crate::audience::Audience) -> String {
        match audience {
            crate::audience::Audience::Assistant => self.render_text(),
            crate::audience::Audience::User => self.human_content.clone().unwrap_or_else(|| self.render_text()),
        }
    }

    /// Whether `.human_content()` was set on this builder.
    ///
    /// **Unstable:** no consumer sends user-facing content yet. Stable with the [`audience`](crate::audience) module.
    #[must_use]
    pub fn has_human_content(&self) -> bool {
        self.human_content.is_some()
    }

    /// Memory held and conservative per-surface render bounds for this response.
    #[cfg(test)]
    pub(crate) fn footprint(&self) -> crate::footprint::Footprint {
        crate::footprint::FootprintTracker::from_response(self).footprint()
    }

    #[cfg(any(feature = "napi", test))]
    pub(crate) fn name_str(&self) -> &str {
        &self.name
    }

    #[cfg(any(feature = "napi", test))]
    pub(crate) fn max_cell_len_value(&self) -> usize {
        self.max_cell_len
    }

    #[cfg(any(feature = "napi", test))]
    pub(crate) fn truncation_hint_str(&self) -> Option<&str> {
        self.truncation_hint.as_deref()
    }

    #[cfg(any(feature = "napi", test))]
    pub(crate) fn sections_slice(&self) -> &[Section] {
        &self.sections
    }

    #[cfg(any(feature = "napi", test))]
    pub(crate) fn budget_ref(&self) -> Option<&BudgetSummary> {
        self.budget.as_ref()
    }

    #[cfg(any(feature = "napi", test))]
    pub(crate) fn provenance_ref(&self) -> Option<&ProvenanceBlock> {
        self.provenance.as_ref()
    }

    #[cfg(any(feature = "napi", test))]
    pub(crate) fn error_ref(&self) -> Option<&DomainError> {
        self.error.as_ref()
    }

    #[cfg(any(feature = "napi", test))]
    pub(crate) fn hints_iter(&self) -> impl Iterator<Item = &Hint> {
        self.hints.iter().map(|(h, _)| h)
    }

    #[cfg(any(feature = "napi", test))]
    pub(crate) fn recovery_slice(&self) -> &[RecoveryHint] {
        &self.recovery
    }

    #[cfg(any(feature = "napi", test))]
    pub(crate) fn human_content_str(&self) -> Option<&str> {
        self.human_content.as_deref()
    }

    /// Build the MCP `CallToolResult` for this response: the TOON text for the assistant, the human content (when set)
    /// for the user, and `structuredContent` only when `structured` is [`StructuredContent::Include`].
    ///
    /// **Unstable:** no consumer builds an MCP result yet. Stable with the [`mcp`](crate::mcp) module.
    ///
    /// [`StructuredContent::Include`]: crate::mcp::StructuredContent::Include
    #[must_use]
    pub fn to_call_tool_result(&self, structured: crate::mcp::StructuredContent) -> crate::mcp::CallToolResult {
        let body = self.body();
        let structured_content = match structured {
            crate::mcp::StructuredContent::Include => {
                Some(crate::mcp::JsonObject::from_trusted(self.json_from_body(&body)))
            }
            crate::mcp::StructuredContent::Omit => None,
        };
        let is_error = body.is_error;
        let mut content = vec![crate::mcp::ContentBlock {
            text: self.finish_text(body.text, &body.extra),
            audience: vec![crate::audience::Audience::Assistant],
        }];
        if let Some(human) = &self.human_content {
            content.push(crate::mcp::ContentBlock {
                text: human.clone(),
                audience: vec![crate::audience::Audience::User],
            });
        }
        crate::mcp::CallToolResult::new(content, is_error, structured_content)
    }

    fn render_json(&self) -> String {
        self.json_from_body(&self.body())
    }

    /// The JSON object. Its `error` is the error block the text leads with: the caller's error (with a validation
    /// failures among its causes), or the first validation failure with the others as causes, with the same four keys.
    fn json_from_body(&self, body: &Body<'_>) -> String {
        let hints = self.hints_with(&body.extra);
        let recovery = self.recovery_list();
        let emit_sections = !self.sections.is_empty() && body.failures.is_empty();
        let sections_cap = if emit_sections {
            self.sections
                .iter()
                .map(|s| match s.body() {
                    SectionBody::Toon { fields, rows } => 96 + fields.len() * 12 + rows.len() * (fields.len() * 12 + 4),
                    SectionBody::Kv(items) => 96 + items.len() * 32,
                    SectionBody::Text { text, .. } => 96 + text.len(),
                })
                .sum::<usize>()
                .max(body.text.len())
        } else {
            0
        };
        let capacity = body.text.len()
            + body.text.len() / 8
            + sections_cap
            + hints.iter().map(|h| h.as_str().len() + 16).sum::<usize>()
            + recovery.len() * 64
            + 192;
        let mut out = String::with_capacity(capacity);
        out.push_str("{\"body\":");
        json::push_str(&mut out, &body.text);
        match (&body.error, body.failures.split_first()) {
            (Some(e), _) => {
                out.push_str(",\"error\":");
                crate::error::push_error_json(&mut out, e);
            }
            (None, Some((lead, causes))) => {
                out.push_str(",\"error\":");
                lead.push_json(&mut out, causes);
            }
            (None, None) => {}
        }
        if emit_sections {
            out.push_str(",\"sections\":");
            json::push_array(&mut out, &self.sections, push_section_json);
        }
        if let Some(b) = &self.budget {
            out.push_str(",\"budget\":");
            crate::budget::push_budget_json(&mut out, b, &self.sections, body.has_cell_cuts);
        }
        if let Some(p) = &self.provenance {
            out.push_str(",\"provenance\":");
            crate::provenance::push_provenance_json(&mut out, p);
        }
        out.push_str(",\"hints\":");
        json::push_str_array(&mut out, hints.iter().map(Hint::as_str));
        out.push_str(",\"recovery\":");
        json::push_array(&mut out, recovery.iter(), json::push_recovery);
        out.push_str(",\"isError\":");
        json::push_bool(&mut out, body.is_error);
        out.push('}');
        out
    }
}

/// A rendered body and what every surface reads from it.
struct Body<'a> {
    /// The document before `help` and `recovery`.
    text: String,
    /// Whether the response is an error, on every surface.
    is_error: bool,
    /// michi's own help line for cut cells, after the response's hints.
    extra: Vec<Hint>,
    /// The error block the text leads with: the caller's error, the validation failures among its causes.
    error: Option<std::borrow::Cow<'a, DomainError>>,
    /// The response's validation failures, in block order and the first root key collision last; empty when its
    /// shape is valid.
    failures: Vec<Failure>,
    /// Whether any TOON section cut at least one cell (rendered a `truncated` block).
    has_cell_cuts: bool,
}

/// What is wrong with a response's own shape: michi's validation code and message.
#[derive(Debug, Clone)]
struct Failure {
    /// `toon_validation_failed` or `kv_validation_failed`.
    code: &'static str,
    /// What failed, as the validator says it.
    message: String,
}

impl Failure {
    /// Two blocks that would write the same root key.
    fn collision(key: &str) -> Self {
        Self {
            code: "toon_validation_failed",
            message: format!("duplicate root key '{key}': give every section and KV key a distinct name"),
        }
    }

    /// The error lines that replace rows or items that cannot form a valid document: `error: <code>`, the quoted
    /// message, `causes[N]: …` with each as `<code>: <message>` when other failures follow: the
    /// lines a [`DomainError`] writes, so every error block has one shape.
    fn body(&self, causes: &[Failure]) -> String {
        let mut out = String::with_capacity(33 + self.code.len() + self.message.len());
        out.push_str("error: ");
        out.push_str(self.code);
        out.push_str("\nmessage: ");
        crate::toon::push_escaped_value(&mut out, &self.message);
        let causes: Vec<String> = causes.iter().map(Failure::cause).collect();
        crate::hints::append_inline_strings(&mut out, "causes", causes.iter().map(String::as_str));
        out
    }

    /// The cause it adds to the caller's error: `<code>: <message>`, the form the NAPI exports throw.
    fn cause(&self) -> String {
        let mut out = String::with_capacity(self.code.len() + 2 + self.message.len());
        out.push_str(self.code);
        out.push_str(": ");
        out.push_str(&self.message);
        out
    }

    /// The JSON `error` object, with the keys a [`DomainError`] writes: michi's code and message, the other failures
    /// as causes, and `retryable: false`, since the same input fails the same way.
    fn push_json(&self, out: &mut String, causes: &[Failure]) {
        out.push_str("{\"code\":");
        json::push_str(out, self.code);
        out.push_str(",\"message\":");
        json::push_str(out, &self.message);
        out.push_str(",\"causes\":");
        let causes: Vec<String> = causes.iter().map(Failure::cause).collect();
        json::push_str_array(out, causes.iter().map(String::as_str));
        out.push_str(",\"retryable\":false}");
    }
}

/// One block of an envelope body before the root-level `truncated` and `totalCount` keys are placed.
struct Part<'a> {
    /// The block's name, the `section` column when several blocks share a root key.
    name: &'a str,
    /// The block's text without its `truncated` block or `totalCount` line.
    text: String,
    /// Cut cells, for the `truncated` block.
    cuts: Vec<crate::toon::table::Cut<'a>>,
    /// The `totalCount` this block reports, when it reports one.
    total: Option<usize>,
    /// Why the block failed validation; its `text` is then the error lines.
    failure: Option<Failure>,
}

impl<'a> Part<'a> {
    /// A block that rendered.
    fn ok(name: &'a str, text: String, cuts: Vec<crate::toon::table::Cut<'a>>, total: Option<usize>) -> Self {
        Self { name, text, cuts, total, failure: None }
    }

    /// A block that failed validation: the error lines replace its content and it reports no count.
    fn failed(name: &'a str, code: &'static str, message: String) -> Self {
        let failure = Failure { code, message };
        Self { name, text: failure.body(&[]), cuts: Vec::new(), total: None, failure: Some(failure) }
    }
}

/// A KV block as a part. No items still reports a larger total the caller set.
fn kv_part<'a>(name: &'a str, items: &[KvItem], total: Option<usize>) -> Part<'a> {
    if items.is_empty() {
        return Part::ok(name, String::new(), Vec::new(), total);
    }
    match crate::kv::render_kv(items) {
        Ok(text) => Part::ok(name, text, Vec::new(), total),
        Err(e) => Part::failed(name, "kv_validation_failed", e.to_string()),
    }
}

/// Append `totalCount: {n}` after a LF unless `out` is empty.
fn push_total_count_line(out: &mut String, n: usize) {
    use std::fmt::Write as _;
    if !out.is_empty() {
        out.push('\n');
    }
    let _ = write!(out, "totalCount: {n}");
}

/// Append `block` after a LF unless either side is empty.
fn join_block(out: &mut String, block: &str) {
    if block.is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(block);
}

/// One section as the JSON object spec 07 section 5 describes. Rows carry the full values: the per-cell cap shapes
/// the text render, and `structuredContent` is the typed copy of the same data. `returnedCount`, `totalCount` and
/// `truncated` are the section's own derived facts, the ones the text render uses.
fn push_section_json(out: &mut String, s: &Section) {
    out.push_str("{\"name\":");
    json::push_str(out, s.name());
    match s.body() {
        SectionBody::Toon { fields, rows } => {
            out.push_str(",\"kind\":\"toon\",\"fields\":");
            json::push_str_array(out, fields.iter().map(String::as_str));
            out.push_str(",\"rows\":");
            json::push_array(out, rows, |out, row| json::push_array(out, row, json::push_value));
        }
        SectionBody::Kv(items) => {
            out.push_str(",\"kind\":\"kv\",\"items\":");
            json::push_array(out, items, |out, item| {
                out.push_str("{\"key\":");
                json::push_str(out, &item.key);
                out.push_str(",\"value\":");
                json::push_value(out, &item.value);
                out.push('}');
            });
        }
        SectionBody::Text { text, .. } => {
            out.push_str(",\"kind\":\"text\",\"text\":");
            json::push_str(out, text);
        }
    }
    out.push_str(",\"returnedCount\":");
    json::push_uint(out, s.count() as u64);
    if let Some(total) = s.reported_total() {
        out.push_str(",\"totalCount\":");
        json::push_uint(out, total as u64);
    }
    out.push_str(",\"truncated\":");
    json::push_bool(out, s.truncated());
    out.push('}');
}

#[cfg(feature = "schemars")]
mod wire_schema {
    use super::AgentResponse;
    use crate::budget::BudgetSummary;
    use crate::provenance::ProvenanceBlock;
    use crate::recovery::RecoveryHint;

    /// Wire form of [`AgentResponse::render`] (`OutputFormat::Json`) and `to_call_tool_result(Include).structured_content`,
    /// used to publish MCP `outputSchema` via `schemars::schema_for!(AgentResponse)`.
    #[derive(schemars::JsonSchema)]
    #[schemars(rename = "AgentResponse")]
    #[allow(dead_code)]
    struct AgentResponseWire {
        /// The TOON 4.4 document body before `help[]` and `recovery[]`.
        body: String,
        /// The leading error object (caller `DomainError` or validation failure), omitted when none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(schema_with = "error_schema")]
        error: Option<ResponseErrorWire>,
        /// Ordered response sections in typed JSON form, omitted when empty.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(schema_with = "sections_schema")]
        sections: Option<Vec<SectionWire>>,
        /// Response-level budget summary, omitted when unset.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(schema_with = "budget_schema")]
        budget: Option<BudgetSummary>,
        /// Response-level provenance block, omitted when unset.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(schema_with = "provenance_schema")]
        provenance: Option<ProvenanceBlock>,
        /// Contextual agent hints (`[]` when none).
        hints: Vec<String>,
        /// Structured recovery hints (`[]` when none).
        recovery: Vec<RecoveryHint>,
        /// Whether this response represents an error on every surface.
        #[schemars(rename = "isError")]
        is_error: bool,
    }

    /// The `error` object of a response's JSON (caller error or michi validation failure).
    #[derive(schemars::JsonSchema)]
    #[schemars(rename = "ResponseError")]
    #[allow(dead_code)]
    struct ResponseErrorWire {
        /// Snake-case error code label (an `ErrorCode` label, or `"toon_validation_failed"` /
        /// `"kv_validation_failed"`).
        code: String,
        /// Human-readable message.
        message: String,
        /// Underlying causes, outermost first (`[]` when none).
        causes: Vec<String>,
        /// Whether calling again is expected to help without repeating an effect.
        retryable: bool,
    }

    /// One key-value entry inside a `"kind": "kv"` section.
    #[derive(schemars::JsonSchema)]
    #[schemars(rename = "KvSectionItem")]
    #[allow(dead_code)]
    struct KvSectionItemWire {
        /// Field name.
        key: String,
        /// Scalar JSON value (`Duration` renders as a string, `Null` and non-finite floats as `null`).
        #[schemars(schema_with = "scalar_schema")]
        value: serde_json::Value,
    }

    /// One section entry in `AgentResponse`'s JSON `sections` array, discriminated by `kind`.
    #[derive(schemars::JsonSchema)]
    #[schemars(rename = "ResponseSection")]
    #[serde(tag = "kind", rename_all = "snake_case")]
    #[allow(dead_code)]
    enum SectionWire {
        /// Tabular TOON list section.
        #[serde(rename_all = "camelCase")]
        Toon {
            name: String,
            fields: Vec<String>,
            #[schemars(schema_with = "rows_schema")]
            rows: Vec<Vec<serde_json::Value>>,
            #[schemars(schema_with = "non_neg_int_schema")]
            returned_count: u64,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            #[schemars(schema_with = "non_neg_int_schema")]
            total_count: Option<u64>,
            truncated: bool,
        },
        /// Key-value section.
        #[serde(rename_all = "camelCase")]
        Kv {
            name: String,
            items: Vec<KvSectionItemWire>,
            #[schemars(schema_with = "non_neg_int_schema")]
            returned_count: u64,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            #[schemars(schema_with = "non_neg_int_schema")]
            total_count: Option<u64>,
            truncated: bool,
        },
        /// Single-value text section.
        #[serde(rename_all = "camelCase")]
        Text {
            name: String,
            text: String,
            #[schemars(schema_with = "non_neg_int_schema")]
            returned_count: u64,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            #[schemars(schema_with = "non_neg_int_schema")]
            total_count: Option<u64>,
            truncated: bool,
        },
    }

    fn error_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        generator.subschema_for::<ResponseErrorWire>()
    }

    fn sections_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        generator.subschema_for::<Vec<SectionWire>>()
    }

    fn budget_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        generator.subschema_for::<BudgetSummary>()
    }

    fn provenance_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        generator.subschema_for::<ProvenanceBlock>()
    }

    fn non_neg_int_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        crate::int_schema::u64(generator)
    }

    fn scalar_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": ["string", "number", "boolean", "null"] })
    }

    fn rows_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "array",
            "items": {
                "type": "array",
                "items": { "type": ["string", "number", "boolean", "null"] }
            }
        })
    }

    // The schema describes the JSON envelope `render(OutputFormat::Json)` and `to_call_tool_result(Include).structured_content`
    // emit, so MCP servers can publish `schemars::schema_for!(AgentResponse)` as a tool's `outputSchema`.
    #[cfg_attr(docsrs, doc(cfg(feature = "schemars")))]
    impl schemars::JsonSchema for AgentResponse {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            AgentResponseWire::schema_name()
        }

        fn schema_id() -> std::borrow::Cow<'static, str> {
            AgentResponseWire::schema_id()
        }

        fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            AgentResponseWire::json_schema(generator)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_failure_omits_sections_from_json_and_structured_content() {
        let bad = AgentResponse::new("t").items(vec![vec![Value::Int(1)]], &["a", "b"]);
        let collision = AgentResponse::new("t").section(Section::text("dup", "1")).section(Section::text("dup", "2"));
        for r in [bad, collision] {
            let json = r.render(OutputFormat::Json);
            assert!(!json.contains("\"sections\":"), "failed response must omit sections in JSON: {json}");
            let sc = r
                .to_call_tool_result(crate::mcp::StructuredContent::Include)
                .structured_content
                .expect("set")
                .into_string();
            assert!(!sc.contains("\"sections\":"), "failed response must omit sections in structuredContent: {sc}");
        }
    }

    #[test]
    fn duplicate_section_names_including_kv_are_rejected_while_sugar_stays_distinct() {
        use crate::kv::KvItem;
        use crate::toon::Value;
        let kv = |k: &str| KvItem::new(k, Value::Int(1));

        // Explicit Section::kv sharing a name with Section::toon / Section::text / Section::kv must collide.
        let kv_and_toon = AgentResponse::new("t").section(Section::kv("dup", vec![kv("a")])).section(Section::toon(
            "dup",
            vec!["x".into()],
            vec![vec![Value::Int(1)]],
        ));
        assert!(kv_and_toon.is_error(), "kv + toon with same section name must fail");
        assert!(kv_and_toon.render(OutputFormat::Text).contains("dup"));

        let kv_and_text =
            AgentResponse::new("t").section(Section::kv("dup", vec![kv("a")])).section(Section::text("dup", "hello"));
        assert!(kv_and_text.is_error(), "kv + text with same section name must fail");

        let kv_and_kv = AgentResponse::new("t")
            .section(Section::kv("dup", vec![kv("a")]))
            .section(Section::kv("dup", vec![kv("b")]));
        assert!(kv_and_kv.is_error(), "two explicit kv sections with same name must fail");

        // Sugar `items()` + `kv_items()` (either order) and `status()` + `kv_items()` stay valid with distinct names.
        for r in [
            AgentResponse::new("t").items(vec![vec![Value::Int(1)]], &["a"]).kv_items(vec![kv("k")]),
            AgentResponse::new("t").kv_items(vec![kv("k")]).items(vec![vec![Value::Int(1)]], &["a"]),
            AgentResponse::new("status")
                .status(StatusResponse::new("tool", "desc", vec![]))
                .kv_items(vec![kv("extra")]),
        ] {
            assert!(!r.is_error(), "valid sugar composition failed: {}", r.render(OutputFormat::Text));
            let names: Vec<&str> = r.sections.iter().map(Section::name).collect();
            let unique: std::collections::HashSet<&str> = names.iter().copied().collect();
            assert_eq!(names.len(), unique.len(), "section names must be distinct: {names:?}");
        }
    }

    #[test]
    fn budget_truncated_is_true_when_any_toon_cell_was_cut() {
        let r = AgentResponse::new("t")
            .truncate_cells_at(10)
            .items(vec![vec![Value::from("x".repeat(50))]], &["c"])
            .budget(BudgetSummary::new().tokens_used(42));
        let text = r.render(OutputFormat::Text);
        assert!(text.contains("truncated[1]{row,field,removed}:"), "cell must be cut: {text}");
        assert!(
            text.contains("budget:\n  tokensUsed: 42\n  truncated: true"),
            "budget text must report truncated: true: {text}"
        );
        let json = r.render(OutputFormat::Json);
        assert!(
            json.contains("\"budget\":{\"tokensUsed\":42,\"truncated\":true}"),
            "budget JSON must report truncated: true: {json}"
        );
    }

    #[test]
    fn capacity_violations_are_toon_validation_errors_on_every_surface() {
        let fields: Vec<String> = (0..=crate::toon::MAX_FIELDS).map(|i| format!("f{i}")).collect();
        let field_refs: Vec<&str> = fields.iter().map(String::as_str).collect();
        let too_wide = AgentResponse::new("t").items(vec![], &field_refs);
        let long_hint = AgentResponse::new("t")
            .items(vec![vec![Value::from("x")]], &["a"])
            .truncation_hint("h".repeat(crate::toon::MAX_TRUNCATION_HINT_CHARS + 1));
        for (r, message) in [
            (too_wide, "fields length 1001 exceeds maximum of 1000"),
            (long_hint, "truncation_hint length 257 chars exceeds maximum of 256"),
        ] {
            assert!(r.is_error(), "{message}");
            let text = r.render(OutputFormat::Text);
            assert_eq!(text, format!("error: toon_validation_failed\nmessage: {message}"));
            assert!(r.render(OutputFormat::Json).contains("\"isError\":true"), "{message}");
            let result = r.to_call_tool_result(crate::mcp::StructuredContent::Include);
            assert!(result.is_error, "{message}");
            assert_eq!(result.content[0].text, text);
            assert!(
                result.structured_content.map(String::from).unwrap_or_default().contains("\"isError\":true"),
                "{message}"
            );
        }
    }

    #[test]
    fn is_error_agrees_with_the_rendered_flag_for_every_target() {
        use crate::kv::KvItem;
        use crate::toon::Value;
        let kv = |key: &str| KvItem { key: key.into(), value: Value::Int(1) };
        let cases = [
            AgentResponse::new("t"),
            AgentResponse::new("help"),
            AgentResponse::new("t").items(vec![vec![Value::Int(1)]], &["a"]),
            AgentResponse::new("t").items(vec![vec![Value::Int(1)]], &["a", "b"]),
            AgentResponse::new("t").kv_items(vec![]),
            AgentResponse::new("t").kv_items(vec![kv("a")]),
            AgentResponse::new("t").kv_items(vec![kv("a"), kv("a")]),
            AgentResponse::new("t")
                .kv_items(vec![kv("a")])
                .error(crate::DomainError::new(crate::ErrorCode::NotFound, "gone")),
        ];
        for r in cases {
            assert_eq!(r.is_error(), r.to_call_tool_result(crate::mcp::StructuredContent::Include).is_error, "{r:?}");
        }
    }

    #[test]
    fn empty_response_has_no_type_name_to_render() {
        let r = AgentResponse::empty();
        assert_eq!(r.render(OutputFormat::Text), "");
        assert_eq!(r.render(OutputFormat::Json), "{\"body\":\"\",\"hints\":[],\"recovery\":[],\"isError\":false}");
        assert!(!r.is_error());
        // Every named part renders as it does under any type name.
        let e = crate::DomainError::new(crate::ErrorCode::NotFound, "gone");
        for format in [OutputFormat::Text, OutputFormat::Json] {
            assert_eq!(
                AgentResponse::empty().error(e.clone()).render(format),
                AgentResponse::new("ignored").error(e.clone()).render(format)
            );
        }
    }

    #[test]
    fn an_empty_type_name_renders_as_empty() {
        let untouched = AgentResponse::new("");
        assert_eq!(untouched.render(OutputFormat::Text), "");
        assert_eq!(untouched.render(OutputFormat::Json), AgentResponse::empty().render(OutputFormat::Json));
        let hinted = AgentResponse::new("").hint("h");
        assert_eq!(hinted.render(OutputFormat::Text), "help[1]: h");
        assert_eq!(hinted.render(OutputFormat::Text), AgentResponse::empty().hint("h").render(OutputFormat::Text));
    }

    #[test]
    fn items_path_renders_toon() {
        let r = AgentResponse::new("issues").items(vec![vec![Value::Int(1), Value::from("open")]], &["id", "state"]);
        let out = r.render(OutputFormat::Text);
        assert!(out.starts_with("issues[1]{id,state}:\n  1,open"), "got: {out}");
    }

    // Unset target (no .items()/.kv_items() call) routes to TOON
    // rendering with zero rows/fields, not KV or an empty string.
    #[test]
    fn unset_target_renders_empty_toon_exactly() {
        let r = AgentResponse::new("widget");
        assert_eq!(r.render(OutputFormat::Text), "widget: []\ntotalCount: 0");
    }

    // The test above (items_path_renders_toon) only checks
    // starts_with, which would still pass if extra bytes followed the row.
    // Pin the exact full output for a builder with no hints/recovery set.
    #[test]
    fn items_path_renders_exact_toon_literal() {
        let r = AgentResponse::new("issues").items(vec![vec![Value::Int(1), Value::from("open")]], &["id", "state"]);
        assert_eq!(r.render(OutputFormat::Text), "issues[1]{id,state}:\n  1,open");
    }

    // Render(Text) via kv_items() matches the direct render_kv() call
    // for the same items, not TOON list structure.
    #[test]
    fn kv_items_path_matches_direct_render_kv_call() {
        use crate::kv::KvItem;
        use crate::toon::Value;
        let items = vec![KvItem { key: "id".into(), value: Value::Int(1) }];
        let r = AgentResponse::new("t").kv_items(items.clone());
        // Without hints or recovery the composed text is exactly the KV document.
        assert_eq!(Ok(r.render(OutputFormat::Text)), crate::kv::render_kv(&items));
    }

    #[test]
    fn kv_section_with_no_items_still_reports_a_larger_total() {
        let r = AgentResponse::new("t").section(Section::kv("k", vec![]).total_count(Some(3)));
        assert_eq!(r.render(OutputFormat::Text), "totalCount: 3");
        let json = r.render(OutputFormat::Json);
        assert!(json.starts_with("{\"body\":\"totalCount: 3\","), "{json}");
        let with_hint =
            AgentResponse::new("t").section(Section::kv("k", vec![]).total_count(Some(3))).hint("try another id");
        assert_eq!(with_hint.render(OutputFormat::Text), "totalCount: 3\nhelp[1]: try another id");
        assert_eq!(AgentResponse::new("t").kv_items(vec![]).render(OutputFormat::Text), "", "no count, no body");
    }

    #[test]
    fn render_json_basic_structure() {
        let r = AgentResponse::new("items").items(vec![vec![Value::from("hello world")]], &["name"]);
        let json = r.render_json();
        assert!(json.contains("\"isError\":false"), "got: {json}");
        assert!(json.contains("\"body\""), "got: {json}");
        assert!(json.contains("\"hints\":[]"), "got: {json}");
    }

    #[test]
    fn render_json_is_error_flag() {
        let r = AgentResponse::new("items")
            .items(vec![vec![Value::from("fail")]], &["name"])
            .error(crate::DomainError::new(crate::ErrorCode::NotFound, "gone"));
        let json = r.render_json();
        assert!(json.contains("\"isError\":true"), "got: {json}");
    }

    // Render(Json) parses as an object with exactly the 4 named top-level keys plus the envelope keys
    // (`sections`, `budget`, `provenance`) that were set, for every construction path. `items()` and `kv_items()`
    // add a section, so they add `sections`; a response with no body at all keeps exactly the four.
    #[test]
    #[cfg(feature = "serde")]
    fn render_json_top_level_keys_are_the_four_plus_the_envelope_keys_that_were_set() {
        use crate::{BudgetSummary, ProvenanceBlock, Section};
        let kv_item = || crate::kv::KvItem { key: "k".into(), value: crate::toon::Value::Int(1) };
        let section = || Section::text("note", "x");
        let base = ["body", "hints", "isError", "recovery"];
        let cases: Vec<(AgentResponse, Vec<&str>)> = vec![
            (AgentResponse::new("t"), vec![]),
            (AgentResponse::new("t").items(vec![vec![Value::from("x")]], &["a"]), vec!["sections"]),
            (AgentResponse::new("t").kv_items(vec![kv_item()]), vec!["sections"]),
            (AgentResponse::new("t").section(section()), vec!["sections"]),
            (AgentResponse::new("t").budget(BudgetSummary::new()), vec!["budget"]),
            (AgentResponse::new("t").provenance(ProvenanceBlock::new()), vec!["provenance"]),
            (
                AgentResponse::new("t")
                    .kv_items(vec![kv_item()])
                    .section(section())
                    .budget(BudgetSummary::new())
                    .provenance(ProvenanceBlock::new()),
                vec!["budget", "provenance", "sections"],
            ),
        ];
        for (r, extra) in cases {
            let mut want: Vec<&str> = base.iter().copied().chain(extra).collect();
            want.sort_unstable();
            for json in [
                r.render(OutputFormat::Json),
                r.to_call_tool_result(crate::mcp::StructuredContent::Include)
                    .structured_content
                    .map(String::from)
                    .unwrap_or_default(),
            ] {
                let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
                let obj = parsed.as_object().expect("top-level object");
                let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
                keys.sort_unstable();
                assert_eq!(keys, want, "{json}");
            }
        }
    }

    // Recovery array entries carry tool/params always, and reason
    // only when Some — key absent (not null) when None.
    #[test]
    #[cfg(feature = "serde")]
    fn recovery_json_entry_shape_and_reason_presence() {
        use crate::recovery::RecoveryHint;
        use crate::toon::Value;
        let with_reason = RecoveryHint::new("retry").param("n", Value::Int(1)).reason("why");
        let without_reason = RecoveryHint::new("retry2");
        let r = AgentResponse::new("t").recovery_hint(with_reason).recovery_hint(without_reason);
        let parsed: serde_json::Value = serde_json::from_str(&r.render_json()).expect("valid JSON");
        let recovery = parsed["recovery"].as_array().expect("recovery array");
        assert_eq!(recovery.len(), 2);
        assert_eq!(recovery[0]["tool"], serde_json::json!("retry"));
        assert_eq!(recovery[0]["params"], serde_json::json!({"n": 1}));
        assert_eq!(recovery[0]["reason"], serde_json::json!("why"));
        assert_eq!(recovery[1]["tool"], serde_json::json!("retry2"));
        assert!(recovery[1].as_object().unwrap().get("reason").is_none(), "got: {recovery:?}");
    }

    #[test]
    fn render_json_recovery_int_param_is_numeric_not_string() {
        use crate::recovery::RecoveryHint;
        use crate::toon::Value;
        let recovery = RecoveryHint::new("retry").param("limit", Value::Int(10));
        let r =
            AgentResponse::new("items").items(vec![vec![Value::from("hit limit")]], &["name"]).recovery_hint(recovery);
        let json = r.render_json();
        assert!(json.contains("\"limit\":10"), "Int param must be unquoted, got: {json}");
        assert!(!json.contains("\"limit\":\"10\""), "Int param must not be quoted string, got: {json}");
    }

    #[test]
    fn render_json_hint_with_quotes_is_escaped() {
        let r = AgentResponse::new("items").hint(r#"Use "get_item" instead"#);
        let json = r.render_json();
        assert!(json.contains("\\\"get_item\\\""), "quotes in hints must be escaped, got: {json}");
    }

    // The test above only exercises the quote-escaping half; the
    // embedded-newline half and the body-value escaping half were untested.
    #[test]
    #[cfg(feature = "serde")]
    fn hint_and_body_with_quote_backslash_newline_produce_valid_json() {
        let r = AgentResponse::new("items").hint("has \"quotes\" and \\backslash\nand newline").kv_items(vec![
            crate::kv::KvItem { key: "k".into(), value: crate::toon::Value::from("body \"quoted\" \\slash") },
        ]);
        let raw = r.render_json();
        let parsed: serde_json::Value = serde_json::from_str(&raw).expect("must be valid JSON");
        assert_eq!(parsed["hints"][0].as_str().unwrap(), "has \"quotes\" and \\backslash\nand newline");
        // The body is TOON text: the value is quoted and escaped per §7.1/§7.2, then JSON-escaped as a whole.
        assert_eq!(parsed["body"].as_str().unwrap(), "k: \"body \\\"quoted\\\" \\\\slash\"");
    }

    // Render(Text) for a lone kv_items() section is exactly the kv document.
    #[test]
    fn render_text_for_kv_items_is_the_kv_document() {
        use crate::kv::KvItem;
        use crate::toon::Value;
        let items = vec![KvItem { key: "id".into(), value: Value::Int(1) }];
        let r = AgentResponse::new("t").kv_items(items.clone());
        assert_eq!(Ok(r.render(OutputFormat::Text)), crate::kv::render_kv(&items));
    }

    // Null rendered via the AgentResponse Json body is the TOON
    // `null` literal embedded in the body string, not a nested JSON null.
    #[test]
    #[cfg(feature = "serde")]
    fn null_in_kv_items_json_body_is_embedded_null_literal() {
        use crate::kv::KvItem;
        use crate::toon::Value;
        let r = AgentResponse::new("t").kv_items(vec![KvItem { key: "k".into(), value: Value::Null }]);
        let parsed: serde_json::Value = serde_json::from_str(&r.render_json()).expect("valid JSON");
        assert_eq!(parsed["body"].as_str().unwrap(), "k: null");
    }

    // NaN/Inf/-Inf via the AgentResponse Json body are the TOON
    // `null` literal (§3) embedded in body text, not standalone JSON values.
    #[test]
    #[cfg(feature = "serde")]
    fn float_special_values_in_kv_items_json_body_are_embedded_null() {
        use crate::kv::KvItem;
        use crate::toon::Value;
        for (value, token) in [
            (Value::fixed(f64::NAN, 2), "null"),
            (Value::fixed(f64::INFINITY, 0), "null"),
            (Value::fixed(f64::NEG_INFINITY, 0), "null"),
        ] {
            let r = AgentResponse::new("t").kv_items(vec![KvItem { key: "k".into(), value }]);
            let parsed: serde_json::Value = serde_json::from_str(&r.render_json()).expect("valid JSON");
            assert_eq!(parsed["body"].as_str().unwrap(), format!("k: {token}"), "token: {token}");
        }
    }

    // Duration via the AgentResponse Json body is the literal '1.5s'
    // token embedded in body text.
    #[test]
    #[cfg(feature = "serde")]
    fn duration_in_kv_items_json_body_is_embedded_token() {
        use crate::kv::KvItem;
        use crate::toon::Value;
        let r = AgentResponse::new("t")
            .kv_items(vec![KvItem { key: "k".into(), value: Value::Duration(std::time::Duration::from_millis(1500)) }]);
        let parsed: serde_json::Value = serde_json::from_str(&r.render_json()).expect("valid JSON");
        assert_eq!(parsed["body"].as_str().unwrap(), "k: 1.5s");
    }

    // RecoveryHint params through AgentResponse's Json
    // path use json::push_value (bare null for null and non-finite floats, bare bool), in
    // contrast to kv_items' plain-text body rendering above.
    #[test]
    #[cfg(feature = "serde")]
    fn to_ac045_recovery_params_use_json_value_typing() {
        use crate::recovery::RecoveryHint;
        use crate::toon::Value;
        let cases: Vec<(Value, serde_json::Value)> = vec![
            (Value::Null, serde_json::Value::Null),
            (Value::fixed(f64::NAN, 2), serde_json::Value::Null),
            (Value::fixed(f64::INFINITY, 0), serde_json::Value::Null),
            (Value::fixed(f64::NEG_INFINITY, 0), serde_json::Value::Null),
            (Value::Duration(std::time::Duration::from_millis(1500)), serde_json::json!("1.5s")),
            (Value::Bool(true), serde_json::json!(true)),
        ];
        for (value, expected) in cases {
            let recovery = RecoveryHint::new("x").param("p", value.clone());
            let r = AgentResponse::new("t").recovery_hint(recovery);
            let parsed: serde_json::Value = serde_json::from_str(&r.render_json()).expect("valid JSON");
            assert_eq!(parsed["recovery"][0]["params"]["p"], expected, "value: {value:?}");
        }
    }

    #[test]
    fn to_call_tool_result_composes_correctly() {
        let r = AgentResponse::new("items")
            .items(vec![vec![Value::from("ok")]], &["name"])
            .error(crate::DomainError::new(crate::ErrorCode::NotFound, "gone"));
        let result = r.to_call_tool_result(crate::mcp::StructuredContent::Include);
        assert!(result.is_error);
        assert!(!result.content.is_empty(), "content must not be empty");
        assert!(
            result.structured_content.map(String::from).unwrap_or_default().starts_with('{'),
            "structured_content must be JSON object"
        );
    }

    // The test above only checks !content.is_empty(), which would
    // still pass with 2+ blocks or a wrong audience/text. Pin the exact shape.
    #[test]
    fn call_tool_result_has_exactly_one_assistant_block_matching_render_text() {
        let r = AgentResponse::new("items").items(vec![vec![Value::from("ok")]], &["name"]);
        let result = r.to_call_tool_result(crate::mcp::StructuredContent::Include);
        assert_eq!(result.content.len(), 1);
        assert_eq!(result.content[0].audience, vec![crate::audience::Audience::Assistant]);
        assert_eq!(result.content[0].text, r.render(OutputFormat::Text));
    }

    // Human_content set adds a second, User-tagged block whose text
    // equals the human_content value exactly.
    #[test]
    fn call_tool_result_adds_user_block_when_human_content_set() {
        let r = AgentResponse::new("items").human_content("For humans");
        let result = r.to_call_tool_result(crate::mcp::StructuredContent::Include);
        assert_eq!(result.content.len(), 2);
        assert_eq!(result.content[1].audience, vec![crate::audience::Audience::User]);
        assert_eq!(result.content[1].text, "For humans");
    }

    // Without human_content, to_call_tool_result does NOT fall
    // back to a text-output User block (unlike render_for, which does).
    #[test]
    fn call_tool_result_has_no_user_block_without_human_content() {
        let r = AgentResponse::new("items").items(vec![vec![Value::from("x")]], &["name"]);
        let result = r.to_call_tool_result(crate::mcp::StructuredContent::Include);
        assert_eq!(result.content.len(), 1);
        assert!(!result.content.iter().any(|c| c.audience == vec![crate::audience::Audience::User]));
    }

    // Structured_content equals render(Json) exactly, and is_error
    // mirrors is_error() in both directions.
    #[test]
    fn call_tool_result_structured_content_and_is_error_match_exactly() {
        let r = AgentResponse::new("items").items(vec![vec![Value::from("ok")]], &["name"]);
        let result = r.to_call_tool_result(crate::mcp::StructuredContent::Include);
        assert_eq!(result.structured_content.map(String::from).unwrap_or_default(), r.render(OutputFormat::Json));
        assert!(!result.is_error);

        let err = r.error(crate::DomainError::new(crate::ErrorCode::NotFound, "gone"));
        let err_result = err.to_call_tool_result(crate::mcp::StructuredContent::Include);
        assert_eq!(err_result.structured_content.map(String::from).unwrap_or_default(), err.render(OutputFormat::Json));
        assert!(err_result.is_error);
    }

    #[test]
    fn toon_body_returns_error_on_invalid_type_name() {
        let r = AgentResponse::new("help").items(vec![vec![Value::from("x")]], &["name"]);
        let out = r.render(OutputFormat::Text);
        assert!(out.contains("error:"), "expected error output for invalid type_name, got: {out}");
    }

    // The test above only checks the generic substring "error:",
    // which many unrelated messages could also contain. Pin the exact
    // required prefix.
    #[test]
    fn invalid_type_name_produces_the_exact_error_prefix() {
        let r = AgentResponse::new("totalCount");
        let out = r.render(OutputFormat::Text);
        assert!(out.starts_with("error: toon_validation_failed\nmessage: "), "got: {out}");
    }

    // A row whose length differs from fields.len() surfaces
    // RowLengthMismatch with row index, expected, and actual counts.
    #[test]
    fn row_length_mismatch_names_indices_and_counts() {
        let r = AgentResponse::new("t").items(vec![vec![Value::Int(1)]], &["a", "b"]);
        let out = r.render(OutputFormat::Text);
        assert_eq!(out, "error: toon_validation_failed\nmessage: row 0 has 1 values but 2 fields declared");
    }

    // A repeated field name surfaces InvalidFieldName naming the offending field; the message is quoted
    // because it contains `"` (TOON 4.4 §7.2).
    #[test]
    fn invalid_field_name_names_the_offending_field() {
        let r = AgentResponse::new("t").items(vec![], &["a", "a"]);
        let out = r.render(OutputFormat::Text);
        assert_eq!(out, "error: toon_validation_failed\nmessage: \"field \\\"a\\\" appears more than once\"");
    }

    #[test]
    fn render_hints_only_contains_help_block() {
        let r = AgentResponse::new("items").hint("Try again with fewer params");
        let out = r.render_hints_only();
        assert!(out.contains("help[1]:"), "expected help block, got: {out}");
        assert!(out.contains("Try again with fewer params"), "got: {out}");
    }

    #[test]
    fn render_hints_only_empty_when_no_hints() {
        let r = AgentResponse::new("items");
        assert!(r.render_hints_only().is_empty(), "no hints should produce empty string");
    }

    #[test]
    fn render_for_assistant_returns_text_output() {
        let r = AgentResponse::new("items").items(vec![vec![Value::from("ok")]], &["name"]);
        let out = r.render_for(crate::audience::Audience::Assistant);
        assert!(!out.is_empty(), "assistant render must not be empty");
        assert!(out.contains("items"), "got: {out}");
    }

    #[test]
    fn render_for_user_returns_human_content_when_set() {
        let r = AgentResponse::new("items").human_content("Human-readable summary.");
        let out = r.render_for(crate::audience::Audience::User);
        assert_eq!(out, "Human-readable summary.");
    }

    #[test]
    fn render_for_user_falls_back_to_text_when_no_human_content() {
        let r = AgentResponse::new("items").items(vec![vec![Value::from("x")]], &["name"]);
        let assistant_out = r.render_for(crate::audience::Audience::Assistant);
        let user_out = r.render_for(crate::audience::Audience::User);
        assert_eq!(assistant_out, user_out, "user render must match assistant render when no human_content set");
    }

    // The test above only proves assistant_out == user_out; the
    // criterion also requires both equal render(Text) — untested until now.
    #[test]
    fn render_for_fallback_matches_render_text_directly() {
        let r = AgentResponse::new("items").items(vec![vec![Value::from("x")]], &["name"]);
        let text_out = r.render(OutputFormat::Text);
        assert_eq!(r.render_for(crate::audience::Audience::Assistant), text_out);
        assert_eq!(r.render_for(crate::audience::Audience::User), text_out);
    }

    // A truncated cell's total char count (including any marker)
    // never exceeds the configured limit.
    #[test]
    fn truncate_cells_at_bounds_total_cell_length() {
        let r = AgentResponse::new("t").truncate_cells_at(5).items(vec![vec![Value::from("abcdefghij")]], &["name"]);
        let out = r.render(OutputFormat::Text);
        let row_line = out.lines().nth(1).expect("row line present");
        // A 5-char cap cannot hold the suffix, so the cell is 4 kept chars and an ellipsis.
        assert_eq!(row_line, "  abcd…");
    }

    #[test]
    fn truncation_hint_passes_through_to_toon_body() {
        let rows = vec![vec![Value::from("a".repeat(500))]];
        let without = AgentResponse::new("t").items(rows.clone(), &["c"]).render(OutputFormat::Text);
        let cut = format!("t[1]{{c}}:\n  {}\u{2026}\ntruncated[1]{{row,field,removed}}:\n  0,c,301", "a".repeat(199));
        assert_eq!(without, cut);
        let with = AgentResponse::new("t").truncation_hint("detail=full").items(rows, &["c"]);
        assert_eq!(
            with.render(OutputFormat::Text),
            format!("{cut}\nhelp[1]: Cut cells are listed in the truncated block; use detail=full for the full value")
        );
        assert!(with.render(OutputFormat::Json).contains("use detail=full"));
    }

    // Truncate_cells_at has no observable effect on the KV path.
    #[test]
    fn truncate_cells_at_does_not_affect_kv_path() {
        use crate::kv::KvItem;
        use crate::toon::Value;
        let long_value = "x".repeat(50);
        let r = AgentResponse::new("t")
            .truncate_cells_at(5)
            .kv_items(vec![KvItem { key: "k".into(), value: Value::from(long_value.clone()) }]);
        let out = r.render(OutputFormat::Text);
        assert!(out.contains(&long_value), "value must be untruncated, got: {out}");
    }

    // A section's total count reaches the text on both the KV and the TOON path, and only when it exceeds
    // the rows returned.
    #[test]
    fn section_total_count_is_rendered_on_both_paths_only_when_larger() {
        use crate::kv::KvItem;
        use crate::toon::Value;
        let kv = |total| Section::kv("k", vec![KvItem { key: "k".into(), value: Value::Int(1) }]).total_count(total);
        let toon = |total| Section::toon("t", vec!["c".into()], vec![vec![Value::from("x")]]).total_count(total);
        let text = |s: Section| AgentResponse::new("t").section(s).render(OutputFormat::Text);
        assert_eq!(text(kv(Some(3))), "k: 1\ntotalCount: 3");
        assert_eq!(text(toon(Some(3))), "t[1]{c}:\n  x\ntotalCount: 3");
        assert_eq!(text(kv(Some(1))), "k: 1", "a total equal to the rows adds nothing");
        assert_eq!(text(toon(None)), "t[1]{c}:\n  x");
    }

    // .hints() replaces the full hint list rather than appending to
    // hints previously added via .hint() — contrast with .recovery_hint()'s
    // append semantics.
    #[test]
    fn hints_replaces_rather_than_appends() {
        let r = AgentResponse::new("t").hint("a").hints(vec![Hint::from("b")]);
        let out = r.render_hints_only();
        assert!(out.contains('b'), "got: {out}");
        assert!(!out.contains('a'), "got: {out}");
    }

    // Json::push_str's generic below-0x20 control-
    // character branch (\u00XX), distinct from the dedicated \n/\r/\t arms.
    #[test]
    #[cfg(feature = "serde")]
    fn control_character_below_0x20_is_escaped_and_json_stays_valid() {
        let r = AgentResponse::new("t").hint("before\u{1}after");
        let raw = r.render_json();
        assert!(raw.contains(r"\u0001"), "got: {raw}");
        let parsed: serde_json::Value = serde_json::from_str(&raw).expect("must be valid JSON");
        assert_eq!(parsed["hints"][0].as_str().unwrap(), "before\u{1}after");
    }

    // DEFAULT_TRUNCATE_CELLS is a public constant equal to 200.
    #[test]
    fn default_truncate_cells_is_200() {
        assert_eq!(DEFAULT_TRUNCATE_CELLS, 200);
    }

    // Without an explicit .truncate_cells_at() call, the default
    // (200) boundary holds: 199 chars untruncated, 250 chars truncated.
    #[test]
    fn default_truncate_boundary_holds_without_explicit_call() {
        let untruncated = AgentResponse::new("t").items(vec![vec![Value::from("x".repeat(199))]], &["c"]);
        let out = untruncated.render(OutputFormat::Text);
        let cell_line = out.lines().nth(1).expect("row line present");
        assert!(cell_line.contains(&"x".repeat(199)), "199 chars must be untruncated, got: {cell_line:?}");

        let truncated = AgentResponse::new("t").items(vec![vec![Value::from("x".repeat(250))]], &["c"]);
        let out = truncated.render(OutputFormat::Text);
        let cell_line = out.lines().nth(1).expect("row line present");
        let value_part = cell_line.trim_start();
        assert!(
            value_part.chars().count() <= DEFAULT_TRUNCATE_CELLS,
            "got line with {} chars: {cell_line:?}",
            value_part.chars().count()
        );
    }

    #[test]
    fn has_human_content_false_when_empty() {
        let r = AgentResponse::new("items");
        assert!(!r.has_human_content());
    }

    #[test]
    fn has_human_content_true_when_set() {
        let r = AgentResponse::new("items").human_content("Some text for humans.");
        assert!(r.has_human_content());
    }
}
