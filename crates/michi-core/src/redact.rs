//! Best-effort redaction of secrets from text before it reaches an agent.
//!
//! Three helpers, all pure and dependency-free:
//!
//! - [`redact_secrets`] replaces values you already know are secret (a token you
//!   loaded, a password you were given). It is exact and reliable for those values.
//! - [`redact_url_userinfo`] removes the `user:password@` part of any URL in a
//!   text, including JSON-escaped (`https:\/\/`) and percent-encoded (`https%3A%2F%2F`) URLs.
//! - [`redact_common_shapes`] is the safety net
//!   [`DomainError::from_error`](crate::DomainError::from_error) applies: URL userinfo, the values of query-string and
//!   `key=value` pairs and `Key: value` headers whose key names a secret (`token`, `api_key`, `password`,
//!   `Authorization`, `Cookie`, ...), quoted or not, and a few well-known token shapes (`ghp_`, `github_pat_`, `npm_`,
//!   `pypi-`, `Bearer`, AWS access key ids, JWTs and PEM private key blocks).
//!
//! **What this does not cover.** A secret that is not a known value, not in a URL, not in a pair or header with a
//! telling key and not one of the listed token shapes passes through. Known gaps: a secret with a space in it
//! (`token=a b` loses only `a`), a value on the line after its key (YAML `password:` then an indented value), a
//! command-line flag (`--password hunter2`), an encoded separator (`token%3Dvalue`), a key spelled with lookalike
//! letters or zero-width characters, an AWS secret access key or another cloud's key outside a telling pair, a
//! connection string without `://`, a session id under a key that does not say so, and an encoded or split value. These helpers are a
//! second line of defense after keeping secrets out of messages in the first place. "Redacted" here means "we looked
//! for these shapes", never "safe to show".

use std::borrow::Cow;

/// What a redacted value is replaced with.
pub const REDACTED: &str = "[REDACTED]";

/// Replaces every occurrence of each secret in `text` with [`REDACTED`].
///
/// **Unstable:** no consumer redacts known secrets through michi yet. Stable once a tool passes its secrets to it.
///
/// Empty secrets are ignored. When one secret contains another, the longer one wins, so no part of it is left behind.
///
/// The text is scanned once, left to right. At each position a known secret that matches there is replaced, longest
/// first. Only where no secret matches is a [`REDACTED`] already in the text copied through, so a secret is never
/// matched starting inside the marker (`RED` does not turn `[REDACTED]` into `[[REDACTED]ACTED]`), while a secret that
/// starts with or contains the marker (`[REDACTED]private-tail`) is still removed whole.
///
/// Two guarantees, with their exact limits:
///
/// - **No known secret survives, except next to a marker.** An occurrence of a secret in the output always overlaps a
///   `[REDACTED]`. For a secret with no `[` or `]` that means it sits entirely inside a marker that was already in the
///   text (`RED` in `[REDACTED]`), which is the one place it is left alone.
/// - **Redacting twice equals redacting once, provided no secret contains `[`.** A secret that starts with `[` can
///   match the marker this function just wrote, so the second pass cuts further (`[REDACTED]x` after `tok` became a
///   marker). Secrets that contain `]`, `RED` and the like are fine.
///
/// ```
/// use michi_core::redact::redact_secrets;
///
/// assert_eq!(redact_secrets("auth failed for sk-live-1", &["sk-live-1"]), "auth failed for [REDACTED]");
/// ```
#[must_use]
pub fn redact_secrets(text: &str, secrets: &[&str]) -> String {
    let mut secrets: Vec<&str> = secrets.iter().copied().filter(|s| !s.is_empty()).collect();
    if secrets.is_empty() {
        return text.to_owned();
    }
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));

    // First-byte filter over all secrets and the marker. Every `&str` starts with a valid UTF-8 leading byte (never a
    // continuation byte 0x80..=0xBF), so any byte matching this set is guaranteed to sit on a UTF-8 char boundary.
    let mut first_bytes = [0u64; 4];
    for s in &secrets {
        if let Some(&b) = s.as_bytes().first() {
            first_bytes[usize::from(b >> 6)] |= 1u64 << (b & 63);
        }
    }
    if let Some(&b) = REDACTED.as_bytes().first() {
        first_bytes[usize::from(b >> 6)] |= 1u64 << (b & 63);
    }

    let bytes = text.as_bytes();
    let redacted_bytes = REDACTED.as_bytes();
    let mut out: Option<String> = None;
    let mut span_start = 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if (first_bytes[usize::from(b >> 6)] & (1u64 << (b & 63))) == 0 {
            i += 1;
            continue;
        }
        let rest = &bytes[i..];
        // Secrets first, longest first: a secret that starts with (or equals) the marker must not be cut short by it.
        if let Some(s) = secrets.iter().find(|s| rest.starts_with(s.as_bytes())) {
            let buf = out.get_or_insert_with(|| String::with_capacity(text.len()));
            buf.push_str(&text[span_start..i]);
            buf.push_str(REDACTED);
            i += s.len();
            span_start = i;
        } else if rest.starts_with(redacted_bytes) {
            i += redacted_bytes.len();
        } else {
            i += 1;
        }
    }
    match out {
        Some(mut buf) => {
            buf.push_str(&text[span_start..]);
            buf
        }
        None => text.to_owned(),
    }
}

/// Replaces the `user:password@` part of every `scheme://…` URL in `text` with [`REDACTED`], keeping the rest.
///
/// **Unstable:** no consumer calls it directly yet. Stable once a tool does.
///
/// A URL runs from its `://` to the next whitespace, quote, backtick, `<` or `>`. Inside it, everything up to the
/// **last** `@` counts as userinfo, so a password that contains `@` or `/` is removed whole. The cost is that a URL
/// with no userinfo but an `@` later in its path (`https://host/pkg@1.2`) loses its host and path up to that `@`;
/// over-redacting is the safe direction here. Bare email addresses are not URLs and are left alone.
///
/// Three more shapes are covered:
///
/// - The JSON-escaped separator `:\/\/` (PHP and Java encoders emit it, and error bodies echo it).
/// - The percent-encoded separator `%3A%2F%2F` (either case), where the userinfo ends at the last `@` or `%40`.
/// - A quote inside the password (`postgres://u:p"w@host/db`). A quote ends a URL, so when the part before it holds no
///   `@`, the text after the quote is searched for one, as long as no `/`, `\`, `?` or `#` comes first. The cost is
///   that `"https://host","k":"a@b"` is over-redacted up to the `@`.
///
/// ```
/// use michi_core::redact::redact_url_userinfo;
///
/// assert_eq!(
///     redact_url_userinfo("clone of https://bot:ghp_x@github.com/o/r failed"),
///     "clone of https://[REDACTED]@github.com/o/r failed"
/// );
/// ```
#[must_use]
pub fn redact_url_userinfo(text: &str) -> String {
    settle(text, userinfo_pass)
}

/// Runs `pass` until the text stops changing, so the result is a fixed point and redacting it again changes nothing.
///
/// One pass can expose a shape another pass then matches (a URL nested in a password, a marker beside a quote). Each
/// change replaces non-marker text with a marker, so this settles fast; the cap only bounds hostile input. When the
/// first pass borrows the input unchanged, no further pass is needed.
fn settle(text: &str, pass: fn(&str) -> Cow<'_, str>) -> String {
    const MAX_PASSES: usize = 8;
    let Cow::Owned(mut current) = pass(text) else {
        return text.to_owned();
    };
    for _ in 0..MAX_PASSES {
        match pass(&current) {
            Cow::Borrowed(_) => break,
            Cow::Owned(next) if next == current => break,
            Cow::Owned(next) => current = next,
        }
    }
    current
}

/// One forward pass over `text`: every byte is examined a bounded number of times, however many URLs there are.
///
/// Each search the pass needs (the next separator, a URL's end and its last `@`, the end of a quote's region) starts
/// where the one before it left off, or reuses what the one before it found, so no suffix is scanned twice.
fn userinfo_pass(text: &str) -> Cow<'_, str> {
    let mut out: Option<String> = None;
    let mut scan = UrlScan::new(text);
    let mut written = 0;
    let mut pos = 0;
    while let Some((i, len, encoded)) = next_separator(text, pos) {
        let start = i + len;
        // A userinfo that would be empty (the URL starts with `@`) is not redacted.
        match scan.userinfo_end(start, encoded).filter(|at| *at > start) {
            Some(at) => {
                if &text[start..at] != REDACTED {
                    let buf = out.get_or_insert_with(|| String::with_capacity(text.len()));
                    buf.push_str(&text[written..start]);
                    buf.push_str(REDACTED);
                    written = at;
                }
                // Resume at the `@`: the rest of the URL is kept and scanned for further URLs.
                pos = at;
            }
            // No userinfo here; keep scanning right after the separator, so a URL inside this one is still seen.
            None => pos = start,
        }
    }
    match out {
        Some(mut buf) => {
            buf.push_str(&text[written..]);
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(text),
    }
}

/// The earliest URL separator at or after `from`: its byte offset, its length, and whether it is percent-encoded.
///
/// One scan for all three forms (`://`, `:\/\/`, and `%3A%2F%2F` in either case). The next call starts after this
/// match, so a form that is absent costs one scan of the text, not one per URL.
fn next_separator(text: &str, from: usize) -> Option<(usize, usize, bool)> {
    let bytes = text.as_bytes();
    (from..bytes.len()).find_map(|i| match bytes[i] {
        b':' if bytes[i + 1..].starts_with(b"//") => Some((i, 3, false)),
        b':' if bytes[i + 1..].starts_with(b"\\/\\/") => Some((i, 5, false)),
        b'%' if bytes.get(i..i + 9).is_some_and(|s| s.eq_ignore_ascii_case(b"%3A%2F%2F")) => Some((i, 9, true)),
        _ => None,
    })
}

/// A search for the first character at or after `x` that matches, remembered: while the next query is not past the
/// match, the answer is the same and nothing is scanned.
struct Memo {
    from: usize,
    at: usize,
}

impl Memo {
    /// Holds no answer: `from` is past every `at`.
    const EMPTY: Self = Self { from: usize::MAX, at: 0 };

    /// Offset of the first match in `text` at or after `x`, or `text.len()`. Queries that never go backwards scan each
    /// byte once.
    fn find(&mut self, text: &str, x: usize, is_match: impl Fn(char) -> bool) -> usize {
        if !(self.from <= x && x <= self.at) {
            self.from = x;
            self.at = text[x..].find(is_match).map_or(text.len(), |i| x + i);
        }
        self.at
    }
}

/// What one scan of a URL found: where it ends and the last of each character that matters inside it. Positions are
/// offsets into the text. The scan began at `from`, so it answers for any start from there up to `end`.
struct Run {
    from: usize,
    end: usize,
    last_at: Option<usize>,
    last_pct: Option<usize>,
    /// The last `/`, `\`, `?` or `#`, which end an authority.
    last_stop: Option<usize>,
}

/// What one scan past a quote found: where the authority ends (`stop`) and the last `@` or `%40` before it.
struct Region {
    from: usize,
    stop: usize,
    last: Option<usize>,
}

/// The searches `userinfo_pass` makes after each separator, each remembered so that starts moving forward through the
/// text never rescan it.
struct UrlScan<'a> {
    text: &'a str,
    run: Run,
    region: Region,
    /// The first `@` at or after a position, for a quote's region in a plain URL.
    at: Memo,
}

impl<'a> UrlScan<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            run: Run { from: usize::MAX, end: 0, last_at: None, last_pct: None, last_stop: None },
            region: Region { from: usize::MAX, stop: 0, last: None },
            at: Memo::EMPTY,
        }
    }

    /// Offset of the `@` (or, in a percent-encoded URL, `%40`) that ends the userinfo of the URL whose separator ends
    /// at `start`, if it has one. For a URL with an `@`, the last one before its end. For one without, a quote that
    /// ends it can hide the `@`: see [`redact_url_userinfo`]. `start` never decreases between calls.
    fn userinfo_end(&mut self, start: usize, encoded: bool) -> Option<usize> {
        if !(self.run.from <= start && start <= self.run.end) {
            self.run = self.scan_run(start);
        }
        let run = &self.run;
        let last = if encoded { run.last_at.max(run.last_pct) } else { run.last_at };
        // A last `@` before `start` belongs to an earlier URL that this one begins inside.
        if let Some(at) = last.filter(|at| *at >= start) {
            return Some(at);
        }
        let end = run.end;
        let ended_by_quote = self.text[end..].starts_with(['"', '\'']);
        // A `/`, `\`, `?` or `#` before the quote already ended the authority.
        if !ended_by_quote || run.last_stop.is_some_and(|stop| stop >= start) {
            return None;
        }
        self.at_past_quote(end, encoded)
    }

    /// The `@` after the quote at `end` that still belongs to the URL: before the next whitespace, backtick, `<`, `>`,
    /// `/`, `\`, `?` or `#`. The first one for a plain URL, the last `@` or `%40` for a percent-encoded one.
    fn at_past_quote(&mut self, end: usize, encoded: bool) -> Option<usize> {
        if !(self.region.from <= end && end <= self.region.stop) {
            self.region = self.scan_region(end);
        }
        let stop = self.region.stop;
        if encoded {
            return self.region.last.filter(|at| *at >= end);
        }
        let at = self.at.find(self.text, end, |c| c == '@');
        (at < stop).then_some(at)
    }

    /// One pass over the URL that starts at `start`: its end, and the last `@`, `%40` and authority-ending character.
    fn scan_run(&self, start: usize) -> Run {
        let bytes = self.text.as_bytes();
        let mut run = Run { from: start, end: self.text.len(), last_at: None, last_pct: None, last_stop: None };
        for (offset, c) in self.text[start..].char_indices() {
            let i = start + offset;
            if is_url_end(c) {
                run.end = i;
                break;
            }
            match c {
                '@' => run.last_at = Some(i),
                // The two characters after `%` cannot end the URL, so a match is inside it.
                '%' if bytes[i + 1..].starts_with(b"40") => run.last_pct = Some(i),
                '/' | '?' | '#' => run.last_stop = Some(i),
                // A JSON-escaped `\"` inside a password is a quote, not a path separator ending the authority.
                '\\' if bytes.get(i + 1) != Some(&b'"') => run.last_stop = Some(i),
                _ => {}
            }
        }
        run
    }

    /// One pass from `from` (the quote that ended a URL) to the first character that ends the authority.
    fn scan_region(&self, from: usize) -> Region {
        let bytes = self.text.as_bytes();
        let mut region = Region { from, stop: self.text.len(), last: None };
        for (offset, c) in self.text[from..].char_indices() {
            let i = from + offset;
            if c.is_whitespace() || matches!(c, '`' | '<' | '>' | '/' | '\\' | '?' | '#') {
                region.stop = i;
                break;
            }
            if c == '@' || (c == '%' && bytes[i + 1..].starts_with(b"40")) {
                region.last = Some(i);
            }
        }
        region
    }
}

fn is_url_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>')
}

/// The safety net for text copied from an error: URL userinfo ([`redact_url_userinfo`]), the values of `key=value`
/// pairs whose key names a secret, and well-known token shapes. Used by
/// [`DomainError::from_error`](crate::DomainError::from_error) and the pipeline's `ExecutionError` conversion.
///
/// Covered:
///
/// - Everything [`redact_url_userinfo`] covers.
/// - A value after `key=` or `key:` (query string, form body, log line, HTTP header, JSON or Python-repr field; also
///   the fullwidth `＝` and `：`, blanks around the separator, and a quoted or JSON-escaped key) when the key,
///   lowercased with `-` read as `_`, is `key`, `sig`, `auth`, `pwd`, ends in `_key`, `_sig` or `_auth`, starts with
///   `auth_`, or contains `token`, `secret`, `passw`, `signature`, `apikey`, `api_key`, `credential`, `authoriz` or
///   `cookie`. Other keys (`page`, `status_code`, `monkey`) are kept.
/// - How far that value runs. A quoted value (`"`, `'` or the JSON-escaped `\"`) runs to its closing quote, honoring
///   `\` escapes and stopping at a newline if unclosed; the quotes stay. After a scheme word (`Basic`, `Bearer`,
///   `Token`, `Negotiate`, `NTLM`, `Bot`, `Digest`, either case) the credential is redacted and the word kept
///   (`Authorization: Basic [REDACTED]`); `Digest` takes the rest of the line, and so does a cookie key. Otherwise the
///   value runs to whitespace, `&`, a quote, a backtick, `)`, `<` or `>`. `scheme://` after a `:` is a URL, not a
///   value.
/// - `ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_`, `github_pat_`, `npm_` and `pypi-` followed by at least 16 token
///   characters, and `Bearer` (any ASCII case) followed by spaces or tabs and at least 16. A short lookalike
///   (`pypi-mirror`) is kept.
/// - AWS access key ids (`AKIA` or `ASIA` and 16 uppercase letters or digits), JWTs (three or five dot-joined base64url
///   segments starting `eyJ`; a `.txt` after one is kept) and private key blocks (`-----BEGIN ... PRIVATE
///   KEY-----` or `-----BEGIN PGP PRIVATE KEY BLOCK-----` through its `-----END` line, or to the end of the text when
///   unclosed), wherever they appear. Certificates, public keys and PGP signatures and messages are kept.
/// - Where a token starts. Every shape but the PEM block must not start inside an ASCII word, so `xAKIA…` in an
///   identifier is kept. Right after a non-ASCII letter (`密钥AKIA…`) or a JSON escape (`\nAKIA…`, `\t`, `\u003c`)
///   it is redacted: in the decoded text that is a new word.
///
/// Not covered: see the module docs. A match is a heuristic; this never makes text safe to show, it removes the
/// shapes that leaked in practice.
///
/// Redacting twice gives the same text as redacting once.
///
/// ```
/// use michi_core::redact::redact_common_shapes;
///
/// assert_eq!(
///     redact_common_shapes("GET https://api.x.com/v1?page=2&access_token=abc123 failed"),
///     "GET https://api.x.com/v1?page=2&access_token=[REDACTED] failed"
/// );
/// ```
#[must_use]
pub fn redact_common_shapes(text: &str) -> String {
    settle(text, redact_pass)
}

fn redact_pass(text: &str) -> Cow<'_, str> {
    // Token shapes first: a `Bearer` token inside `auth=Bearer xyz` would otherwise be left behind when the key=value
    // pass only takes the word after the `=`. Userinfo goes before the key=value pass so a `?` inside a password
    // cannot be read as a query.
    let shaped = redact_token_shapes(text);
    let userinfo = match shaped {
        Cow::Borrowed(s) => userinfo_pass(s),
        Cow::Owned(s) => match userinfo_pass(&s) {
            Cow::Borrowed(_) => Cow::Owned(s),
            Cow::Owned(u) => Cow::Owned(u),
        },
    };
    match userinfo {
        Cow::Borrowed(s) => redact_secret_pairs(s),
        Cow::Owned(s) => match redact_secret_pairs(&s) {
            Cow::Borrowed(_) => Cow::Owned(s),
            Cow::Owned(p) => Cow::Owned(p),
        },
    }
}

/// Prefixes of well-known token formats, redacted whole.
const TOKEN_PREFIXES: [&str; 8] = ["github_pat_", "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "npm_", "pypi-"];
/// Fewest token characters after a prefix for it to count as a token and not a word.
const MIN_TOKEN_TAIL: usize = 16;

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '=' | '+' | '/' | '~')
}

/// Length of the token characters at the start of `s`.
fn token_tail_len(s: &str) -> usize {
    s.find(|c: char| !is_token_char(c)).unwrap_or(s.len())
}

/// Where a match over `text[from..to]` must stop so it does not swallow the start of another secret: before a PEM
/// header, or before a `bearer` credential that starts after a non-alphanumeric byte inside it. Token tails and JWT
/// segments run over `-`, `=` and letters, so without this `npm_x=Bearer <credential>` or `<token>-----BEGIN … KEY`
/// would end the match inside the next shape and leave that secret in the output. Returns `to` when nothing starts
/// inside. Matches never overlap, so over a whole scan this reads each byte a bounded number of times.
fn cut_before_next_shape(text: &str, from: usize, to: usize) -> usize {
    let bytes = text.as_bytes();
    (from + 1..to)
        .find(|&j| {
            text.is_char_boundary(j)
                && (text[j..].starts_with("-----BEGIN ")
                    || (!bytes[j - 1].is_ascii_alphanumeric() && match_bearer_prefix(&text[j..]).is_some()))
        })
        .unwrap_or(to)
}

/// Length of an ASCII-case-insensitive `bearer` prefix plus one or more spaces or tabs, if `rest` starts with one.
fn match_bearer_prefix(rest: &str) -> Option<usize> {
    const BEARER: &str = "bearer";
    let head = rest.get(..BEARER.len()).filter(|h| h.eq_ignore_ascii_case(BEARER))?;
    let after = &rest[head.len()..];
    let blanks = after.len() - after.trim_start_matches([' ', '\t']).len();
    (blanks > 0).then_some(head.len() + blanks)
}

/// Length of an AWS access key id (`AKIA` or `ASIA` and 16 uppercase letters or digits) at the start of `rest`, when no
/// ASCII letter or digit follows it.
fn aws_key_id_len(rest: &str) -> Option<usize> {
    const LEN: usize = 20;
    if !(rest.starts_with("AKIA") || rest.starts_with("ASIA")) {
        return None;
    }
    let body = rest.as_bytes().get(4..LEN)?;
    let whole = body.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && !rest.as_bytes().get(LEN).is_some_and(u8::is_ascii_alphanumeric);
    whole.then_some(LEN)
}

/// A byte inside one base64url segment of a JWT.
fn is_segment_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')
}

/// The ends of the next few base64url segments, shared by every JWT candidate in a run of JWT characters.
///
/// Where a segment ends depends only on the text, not on where the candidate started, so a later candidate reuses the
/// ends an earlier one found and only scans past them. Candidates only move forward, so each byte is scanned once:
/// trying every `eyJ` in `-eyJ…-eyJ…` or `.eyJ….eyJ…` stays linear.
struct JwtSegments {
    /// Any candidate from here up to `ends[0]` is in the segment that ends at `ends[0]`.
    from: usize,
    /// Offsets of the `.` (or the first other non-segment byte, or the text's end) closing each segment. All but the
    /// last are `.`.
    ends: [usize; 5],
    len: usize,
}

impl JwtSegments {
    const fn new() -> Self {
        Self { from: 0, ends: [0; 5], len: 0 }
    }

    /// Length of a JWT at offset `at` of `text`: three or five base64url segments joined by `.` (signed or encrypted),
    /// the first starting `eyJ` (base64 of `{"`) and the first two at least 8 characters long. The last of three may
    /// be empty (`alg: none`).
    ///
    /// Where more segments follow, the token is the first three or five and the rest is kept: a `.txt` after it is a
    /// file name, a `.` a sentence's end, and a fourth segment starting `eyJ` the next token (`<jwt>.<jwt>`). Five
    /// segments are read as one encrypted token only when the fourth does not start `eyJ` and the third and fifth (IV
    /// and tag, 16 or more characters in practice) have at least 8, so `<jwt>.txt.gz` keeps its `.txt.gz`.
    fn jwt_len(&mut self, text: &str, at: usize) -> Option<usize> {
        const MIN_SEGMENT: usize = 8;
        let bytes = text.as_bytes();
        if !bytes[at..].starts_with(b"eyJ") {
            return None;
        }
        let is_dot = |end: usize| bytes.get(end) == Some(&b'.');
        // Drop the segments that end before `at`. A dropped end that is not a `.` closed the run: start afresh.
        while self.len > 0 && self.ends[0] < at {
            let gone = self.ends[0];
            self.ends.copy_within(1.., 0);
            self.len -= 1;
            self.from = gone + 1;
            if !is_dot(gone) {
                self.len = 0;
            }
        }
        if self.len == 0 {
            self.from = at;
        }
        while self.len < self.ends.len() && (self.len == 0 || is_dot(self.ends[self.len - 1])) {
            let start = if self.len == 0 { self.from } else { self.ends[self.len - 1] + 1 };
            let run = bytes[start..].iter().position(|&b| !is_segment_byte(b)).unwrap_or(bytes.len() - start);
            self.ends[self.len] = start + run;
            self.len += 1;
        }
        let ends = &self.ends[..self.len];
        let dots = ends.iter().take_while(|&&end| is_dot(end)).count();
        let segment = |k: usize| ends[k] - if k == 0 { at } else { ends[k - 1] + 1 };
        let signed = dots >= 2 && segment(0) >= MIN_SEGMENT && segment(1) >= MIN_SEGMENT;
        let encrypted = signed
            && dots >= 4
            && segment(2) >= MIN_SEGMENT
            && segment(3) > 0
            && !bytes[ends[2] + 1..].starts_with(b"eyJ")
            && segment(4) >= MIN_SEGMENT;
        if encrypted {
            Some(ends[4] - at)
        } else {
            signed.then(|| ends[2] - at)
        }
    }
}

/// Length of the JWT at offset `at` of `text`, `len` long, extended over every JWT glued inside it.
///
/// A segment runs over `_`, `-` and letters, so in `<jwt>_<jwt>` the first token's last segment swallows the second
/// token's header and the match stops at its `.`, and the second token's payload and signature would be kept. The same
/// happens inside any segment after the first (`<jwt>_<encrypted jwt>` reads as one five-segment token whose third
/// segment holds the second header). So an `eyJ` inside a later segment, but not at its start (`<jwt>.<jwt>` and
/// `<jwt>.txt` keep their `.`), extends the match over the JWT it starts. Every `eyJ` in one segment ends where that
/// segment ends and shares the segments after it, so the first one (the longest header) decides for its segment: one
/// check per segment, and the search only moves forward.
fn jwt_chain_len(text: &str, at: usize, len: usize) -> usize {
    let bytes = text.as_bytes();
    let mut end = at + len;
    // Search from the second segment of the latest JWT in the chain.
    let mut from = text[at..end].find('.').map_or(end, |dot| at + dot + 1);
    while let Some(inner) = text[from..end].find("eyJ").map(|k| from + k) {
        let next_segment = || text[inner..].find('.').map_or(text.len(), |dot| inner + dot + 1);
        if bytes[inner - 1] == b'.' {
            from = inner + 1;
            continue;
        }
        match JwtSegments::new().jwt_len(text, inner) {
            Some(n) if inner + n > end => {
                end = inner + n;
                from = next_segment();
            }
            _ => from = next_segment(),
        }
        if from >= end {
            break;
        }
    }
    end - at
}

/// Length of a PEM private key block at the start of `rest`: from `-----BEGIN <label>PRIVATE KEY-----` (or the PGP
/// armor header `-----BEGIN PGP PRIVATE KEY BLOCK-----`) through the closing `-----END ...-----`, or to the end of the
/// text when the block is not closed, so a message cut short still hides the key. Certificates, public keys and PGP
/// signatures and messages are not secret and are kept.
fn pem_private_key_len(rest: &str) -> Option<usize> {
    const BEGIN: &str = "-----BEGIN ";
    const END: &str = "-----END ";
    const DASHES: &str = "-----";
    // Labels are short (`ENCRYPTED PRIVATE KEY`); bounding the search keeps a text of many unclosed headers linear.
    const MAX_LABEL: usize = 64;
    let after_begin = rest.strip_prefix(BEGIN)?;
    let window = &after_begin.as_bytes()[..after_begin.len().min(MAX_LABEL)];
    let label_len = window.windows(DASHES.len()).position(|w| w == DASHES.as_bytes())?;
    // `label_len` is the offset of an ASCII `-`, so it is a char boundary.
    let label = &after_begin[..label_len];
    if label.contains(['\n', '\r']) || !(label.ends_with("PRIVATE KEY") || label == "PGP PRIVATE KEY BLOCK") {
        return None;
    }
    let body_start = BEGIN.len() + label_len + DASHES.len();
    let Some(end) = rest[body_start..].find(END) else { return Some(rest.len()) };
    let footer = body_start + end + END.len();
    Some(rest[footer..].find(DASHES).map_or(rest.len(), |close| footer + close + DASHES.len()))
}

/// Letters that end a JSON string escape (`\n`, `\t`, `\r`, `\b`, `\f`).
const ESCAPE_LETTERS: [char; 5] = ['n', 't', 'r', 'b', 'f'];

fn redact_token_shapes(text: &str) -> Cow<'_, str> {
    let mut out: Option<String> = None;
    let mut pos = 0;
    // The ASCII-prefixed shapes (`ghp_`, `Bearer`, `AKIA`, `eyJ`) must not start inside a word, so `xAKIA…` in an
    // identifier is kept. Only an ASCII letter or digit glues to them: a CJK or accented letter is never part of an
    // ASCII token, and text such as `密钥AKIA…` has no space to separate them. The letter of a JSON escape (`\n`, `\t`,
    // `\u003c`) does not glue either, because in the decoded text it is a newline, a tab or a `<`. A backslash counts
    // only when the run of backslashes before the letter is odd: `\\n` is an escaped backslash and a plain `n`.
    let mut prev_glues = false;
    let mut odd_backslashes = false;
    // Offset just past a `\uXXXX` escape, where a shape may start after its last hex digit.
    let mut escape_end = usize::MAX;
    let mut jwt = JwtSegments::new();
    for (i, c) in text.char_indices() {
        let at_boundary = !prev_glues || i == escape_end;
        let escaped = odd_backslashes;
        prev_glues = c.is_ascii_alphanumeric() && !(escaped && ESCAPE_LETTERS.contains(&c));
        if escaped && c == 'u' && text.as_bytes().get(i + 1..i + 5).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit))
        {
            escape_end = i + 5;
        }
        odd_backslashes = c == '\\' && !odd_backslashes;
        if i < pos {
            continue;
        }
        let rest = &text[i..];
        // `(redact from, redact to)`: Bearer keeps its word and whitespace, the other shapes are redacted whole.
        let hit = at_boundary
            .then(|| {
                match_bearer_prefix(rest)
                    .map(|len| (i + len, i + len))
                    .or_else(|| TOKEN_PREFIXES.iter().find(|p| rest.starts_with(**p)).map(|p| (i, i + p.len())))
                    .and_then(|(from, tail_start)| {
                        let end = cut_before_next_shape(text, from, tail_start + token_tail_len(&text[tail_start..]));
                        (end >= tail_start + MIN_TOKEN_TAIL).then_some((from, end))
                    })
                    .or_else(|| {
                        aws_key_id_len(rest)
                            .or_else(|| jwt.jwt_len(text, i).map(|len| jwt_chain_len(text, i, len)))
                            .map(|len| (i, cut_before_next_shape(text, i, i + len)))
                    })
            })
            .flatten()
            // A PEM header is unmistakable, so it needs no boundary: `blob-----BEGIN RSA PRIVATE KEY-----` is a key.
            .or_else(|| pem_private_key_len(rest).map(|len| (i, i + len)));
        let Some((redact_from, redact_to)) = hit else { continue };
        let buf = out.get_or_insert_with(|| String::with_capacity(text.len()));
        buf.push_str(&text[pos..redact_from]);
        buf.push_str(REDACTED);
        pos = redact_to;
    }
    match out {
        Some(mut buf) => {
            buf.push_str(&text[pos..]);
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(text),
    }
}

fn is_key_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

fn is_value_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, '&' | '"' | '\'' | '`' | ')' | '<' | '>')
}

enum KeyKind {
    Other,
    Secret,
    Cookie,
}

fn classify_key(key: &str) -> KeyKind {
    let mut stack = [0u8; 64];
    let owned;
    let normalized: &str = if key.len() <= stack.len() {
        for (dst, &b) in stack.iter_mut().zip(key.as_bytes()) {
            *dst = if b == b'-' { b'_' } else { b.to_ascii_lowercase() };
        }
        // Replacing ASCII `-` and uppercase ASCII letters with ASCII bytes preserves UTF-8 validity.
        std::str::from_utf8(&stack[..key.len()]).unwrap_or("")
    } else {
        owned = key.to_ascii_lowercase().replace('-', "_");
        &owned
    };
    if normalized.contains("cookie") {
        return KeyKind::Cookie;
    }
    const CONTAINS: [&str; 8] =
        ["token", "secret", "passw", "signature", "apikey", "api_key", "credential", "authoriz"];
    let is_secret = CONTAINS.iter().any(|w| normalized.contains(w))
        || matches!(normalized, "key" | "sig" | "auth" | "pwd")
        || normalized.ends_with("_key")
        || normalized.ends_with("_sig")
        || normalized.ends_with("_auth")
        || normalized.starts_with("auth_");
    if is_secret {
        KeyKind::Secret
    } else {
        KeyKind::Other
    }
}

/// Separators between a key and its value: `=`, `:` (headers, JSON) and the fullwidth forms of both.
const PAIR_SEPARATORS: [char; 4] = ['=', ':', '\u{FF1D}', '\u{FF1A}'];

/// Authentication scheme words: the credential after one is the secret, the word is kept.
/// `digest` carries several comma-separated parameters, so its credential is the rest of the line.
const AUTH_SCHEMES: [&str; 7] = ["basic", "bearer", "token", "negotiate", "ntlm", "bot", "digest"];

/// If `rest` begins with a quoted value (`\"`, `"`, or `'`), returns `Some(inner_span)` where `inner_span` is `None`
/// for an empty quoted value and `Some((from, to))` for a non-empty one (keeping the opening and closing quotes).
/// Returns `None` when `rest` does not start with a quote.
fn quoted_value_span(rest: &str) -> Option<Option<(usize, usize)>> {
    let is_eol = |c: char| matches!(c, '\n' | '\r');
    // An escaped quote (`\"`, JSON inside a JSON string) closes at `\"` with `bs % 4 == 1` (1, 5, ... backslashes),
    // while `\\\"` (`bs % 4 == 3`) is an escaped quote inside the JSON-in-JSON value and continues.
    if let Some(inner) = rest.strip_prefix("\\\"") {
        let mut end = inner.len();
        let mut backslashes = 0usize;
        for (i, c) in inner.char_indices() {
            if is_eol(c) {
                end = i;
                break;
            }
            if c == '"' && backslashes % 4 == 1 {
                end = i - 1;
                break;
            }
            if c == '\\' {
                backslashes += 1;
            } else {
                backslashes = 0;
            }
        }
        return Some((end > 0).then_some((2, 2 + end)));
    }
    if let Some(q) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let inner = &rest[1..];
        let mut end = inner.len();
        let mut chars = inner.char_indices();
        while let Some((i, c)) = chars.next() {
            if is_eol(c) || c == q {
                end = i;
                break;
            }
            if c == '\\' {
                chars.next();
            }
        }
        return Some((end > 0).then_some((1, 1 + end)));
    }
    None
}

/// Offsets (relative to `rest`, the text after a separator and its blanks) of the part of a value to replace, or `None`
/// when there is nothing to replace. Text before the start (an opening quote, a scheme word) and after the end (a
/// closing quote) is kept. `line_value` takes the rest of the line (a cookie, whose value holds `;` and spaces).
fn value_span(rest: &str, line_value: bool) -> Option<(usize, usize)> {
    // Each scan below stops at the value's own end (or a newline) and the caller resumes after it, so a long text of
    // `key="` pairs costs one pass, not one pass per pair.
    if let Some(span) = quoted_value_span(rest) {
        return span;
    }
    if line_value {
        let eol = rest.find(['\n', '\r']).unwrap_or(rest.len());
        return (eol > 0).then_some((0, eol));
    }
    for scheme in AUTH_SCHEMES {
        let Some(head) = rest.get(..scheme.len()).filter(|h| h.eq_ignore_ascii_case(scheme)) else { continue };
        let after = &rest[head.len()..];
        let blanks = after.len() - after.trim_start_matches([' ', '\t']).len();
        if blanks == 0 {
            continue;
        }
        let start = head.len() + blanks;
        let credential = &after[blanks..];
        if scheme == "digest" {
            let len = credential.find(['\n', '\r']).unwrap_or(credential.len());
            if len > 0 {
                return Some((start, start + len));
            }
        } else if let Some(span) = quoted_value_span(credential) {
            return span.map(|(from, to)| (start + from, start + to));
        } else {
            let len = credential.find(is_value_end).unwrap_or(credential.len());
            if len > 0 {
                return Some((start, start + len));
            }
        }
    }
    let len = rest.find(is_value_end).unwrap_or(rest.len());
    (len > 0).then_some((0, len))
}

fn redact_secret_pairs(text: &str) -> Cow<'_, str> {
    let bytes = text.as_bytes();
    let mut out: Option<String> = None;
    let mut written = 0;
    let mut floor = 0;
    let mut search = 0;
    while let Some((i, sep)) =
        text[search..].char_indices().find(|(_, c)| PAIR_SEPARATORS.contains(c)).map(|(i, c)| (search + i, c))
    {
        search = i + sep.len_utf8();
        // The key may be quoted (`"token":` or, JSON-escaped, `\"token\":`): look before the closing quote.
        let before = text[..i].trim_end_matches([' ', '\t']);
        let key_end =
            before.len() - if before.ends_with("\\\"") { 2 } else { usize::from(before.ends_with(['"', '\''])) };
        if key_end < floor {
            continue;
        }
        let mut key_start = key_end;
        while key_start > floor && is_key_char(bytes[key_start - 1]) {
            key_start -= 1;
        }
        if key_start == key_end {
            continue;
        }
        let line_value = match classify_key(&text[key_start..key_end]) {
            KeyKind::Other => continue,
            KeyKind::Secret => false,
            KeyKind::Cookie => true,
        };
        let after = &text[search..];
        // `scheme://` is a URL, not a header: the URL pass owns it.
        if sep == ':' && (after.starts_with("//") || after.starts_with("\\/")) {
            continue;
        }
        let blanks = after.len() - after.trim_start_matches([' ', '\t']).len();
        let Some((from, to)) = value_span(&after[blanks..], line_value) else { continue };
        let val_start = search + blanks + from;
        let val_end = search + blanks + to;
        if &text[val_start..val_end] != REDACTED {
            let buf = out.get_or_insert_with(|| String::with_capacity(text.len()));
            buf.push_str(&text[written..val_start]);
            buf.push_str(REDACTED);
            written = val_end;
        }
        floor = val_end;
        search = val_end;
    }
    match out {
        Some(mut buf) => {
            buf.push_str(&text[written..]);
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(text),
    }
}
