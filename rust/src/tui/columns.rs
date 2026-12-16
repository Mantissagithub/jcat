use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

use serde_json::value::RawValue;

use super::Entry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Column {
    Status,
    Title,
    Latency,
    TokensIn,
    TokensOut,
    Model,
    Time,
    Id,
}

const COLUMNS: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Status {
    #[default]
    Unscanned,
    None,
    Ok,
    Error,
}

/// one decoded value. Which of status, num and text matters depends on the
/// column.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Cell {
    pub(super) status: Status,
    pub(super) num: f64,
    pub(super) text: String,
}

/// a record's cells, indexed by column; None when the record lacks the value.
#[derive(Clone, Debug, Default)]
pub(super) struct Cells([Option<Cell>; COLUMNS]);

impl Cells {
    pub(super) fn get(&self, c: Column) -> Option<&Cell> {
        self.0[c as usize].as_ref()
    }
}

/// a candidate's decode gets None when the record lacks the path. It returns
/// None for a value of the wrong shape, so an object under "message" is
/// never taken for a title.
struct Candidate {
    path: &'static [&'static str],
    decode: fn(Option<&RawValue>) -> Option<Cell>,
}

const fn cand(
    path: &'static [&'static str],
    decode: fn(Option<&RawValue>) -> Option<Cell>,
) -> Candidate {
    Candidate { path, decode }
}

static CANDIDATES: [&[Candidate]; COLUMNS] = [
    &[
        cand(&["status"], word_status),
        cand(&["level"], word_status),
        cand(&["severity"], word_status),
        cand(&["ok"], bool_status),
        cand(&["success"], bool_status),
        cand(&["error"], presence_status),
    ],
    &[
        cand(&["task"], scalar_text),
        cand(&["title"], scalar_text),
        cand(&["name"], scalar_text),
        cand(&["event"], scalar_text),
        cand(&["message"], scalar_text),
        cand(&["summary"], scalar_text),
    ],
    &[
        cand(&["latency_ms"], millis),
        cand(&["duration_ms"], millis),
        cand(&["elapsed_ms"], millis),
        cand(&["duration"], millis_or_duration),
        cand(&["latency"], millis_or_duration),
    ],
    &[
        cand(&["usage", "input_tokens"], count),
        cand(&["usage", "prompt_tokens"], count),
        cand(&["usage", "total_tokens"], count),
        cand(&["tokens"], count),
        cand(&["total_tokens"], count),
    ],
    &[
        cand(&["usage", "output_tokens"], count),
        cand(&["usage", "completion_tokens"], count),
    ],
    &[cand(&["model"], scalar_text)],
    &[
        cand(&["timestamp"], scalar_text),
        cand(&["time"], scalar_text),
        cand(&["ts"], scalar_text),
        cand(&["created_at"], scalar_text),
        cand(&["started_at"], scalar_text),
    ],
    &[
        cand(&["id"], scalar_text),
        cand(&["run_id"], scalar_text),
        cand(&["trace_id"], scalar_text),
    ],
];

fn status_word(s: &str) -> Status {
    match s.trim().to_lowercase().as_str() {
        "ok" | "success" | "succeeded" | "pass" | "passed" | "done" | "complete" | "completed"
        | "info" | "debug" => Status::Ok,
        "error" | "err" | "fail" | "failed" | "failure" | "fatal" | "critical" | "exception"
        | "timeout" | "timed_out" => Status::Error,
        _ => Status::None,
    }
}

/// a JSON string; null reads as empty, as Go's decoder does.
fn string_of(v: &RawValue) -> Option<String> {
    if v.get() == "null" {
        return Some(String::new());
    }
    serde_json::from_str(v.get()).ok()
}

fn word_status(v: Option<&RawValue>) -> Option<Cell> {
    let text = string_of(v?)?;
    Some(Cell {
        status: status_word(&text),
        text,
        ..Cell::default()
    })
}

fn bool_status(v: Option<&RawValue>) -> Option<Cell> {
    let ok = match v?.get() {
        "true" => true,
        "false" | "null" => false,
        _ => return None,
    };
    let status = if ok { Status::Ok } else { Status::Error };
    Some(Cell {
        status,
        ..Cell::default()
    })
}

/// an "error" field: absent or empty means success.
fn presence_status(v: Option<&RawValue>) -> Option<Cell> {
    let empty = matches!(
        v.map_or("", |v| v.get().trim()),
        "" | "null" | "false" | "\"\"" | "{}" | "[]"
    );
    let status = if empty { Status::Ok } else { Status::Error };
    Some(Cell {
        status,
        ..Cell::default()
    })
}

fn scalar_text(v: Option<&RawValue>) -> Option<Cell> {
    let v = v?;
    if let Some(s) = string_of(v) {
        let text = super::fields::safe_text(&s)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        return (!text.is_empty()).then(|| Cell {
            text,
            ..Cell::default()
        });
    }
    number(v).map(|num| Cell {
        num,
        text: v.get().to_owned(),
        ..Cell::default()
    })
}

fn number(v: &RawValue) -> Option<f64> {
    let s = v.get();
    if !s.starts_with(|c: char| c == '-' || c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn millis(v: Option<&RawValue>) -> Option<Cell> {
    number(v?).map(|num| Cell {
        num,
        ..Cell::default()
    })
}

/// bare numbers are milliseconds; strings are Go durations such as "1.5s".
fn millis_or_duration(v: Option<&RawValue>) -> Option<Cell> {
    millis(v).or_else(|| {
        go_duration_ms(string_of(v?)?.trim()).map(|num| Cell {
            num,
            ..Cell::default()
        })
    })
}

fn count(v: Option<&RawValue>) -> Option<Cell> {
    millis(v).filter(|c| c.num >= 0.0)
}

/// parses Go's time.ParseDuration syntax, such as "1h2m" or "-1.5s", into
/// milliseconds.
fn go_duration_ms(s: &str) -> Option<f64> {
    let (sign, mut rest) = match s.strip_prefix('-') {
        Some(r) => (-1.0, r),
        None => (1.0, s.strip_prefix('+').unwrap_or(s)),
    };
    if rest == "0" {
        return Some(0.0);
    }
    if rest.is_empty() {
        return None;
    }
    let mut total = 0.0;
    while !rest.is_empty() {
        let digits = rest
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(rest.len());
        let value: f64 = rest[..digits].parse().ok()?;
        rest = &rest[digits..];
        let unit = rest
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .unwrap_or(rest.len());
        let scale = match &rest[..unit] {
            "ns" => 1e-6,
            "us" | "µs" | "μs" => 1e-3,
            "ms" => 1.0,
            "s" => 1e3,
            "m" => 60e3,
            "h" => 3600e3,
            _ => return None,
        };
        total += value * scale;
        rest = &rest[unit..];
    }
    Some(sign * total)
}

/// per column, the index of the chosen candidate. The default detects
/// nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Schema([Option<u8>; COLUMNS]);

impl Schema {
    pub(super) fn has(self, c: Column) -> bool {
        self.0[c as usize].is_some()
    }

    /// names a detected column after its source field, e.g. "event".
    pub(super) fn label(self, c: Column, fallback: &'static str) -> &'static str {
        match self.0[c as usize] {
            Some(i) => CANDIDATES[c as usize][i as usize].path.last().unwrap(),
            None => fallback,
        }
    }

    pub(super) fn has_table(self) -> bool {
        [
            Column::Status,
            Column::Title,
            Column::Latency,
            Column::TokensIn,
        ]
        .into_iter()
        .any(|c| self.has(c))
    }

    pub(super) fn scans(self) -> bool {
        [
            Column::Status,
            Column::Latency,
            Column::TokensIn,
            Column::TokensOut,
            Column::Model,
        ]
        .into_iter()
        .any(|c| self.has(c))
    }

    #[cfg(test)]
    pub(super) fn chosen(self, c: Column) -> Option<String> {
        self.0[c as usize].map(|i| CANDIDATES[c as usize][i as usize].path.join("."))
    }
}

const SAMPLE_RECORDS: usize = 256;
const SAMPLE_BYTES: u64 = 8 << 20;
pub(super) const SCAN_CHUNK_RECORDS: usize = 2048;
const SCAN_CHUNK_BYTES: u64 = 4 << 20;

/// reads entries [start, end) in one read, stopping at max_records or once
/// max_bytes is exceeded (always at least one record).
fn read_span(
    mut file: &File,
    entries: &[Entry],
    start: usize,
    max_records: usize,
    max_bytes: u64,
) -> io::Result<(Vec<u8>, usize)> {
    let base = entries[start].offset;
    let mut end = start + 1;
    while end < entries.len()
        && end - start < max_records
        && entries[end].offset + entries[end].len - base <= max_bytes
    {
        end += 1;
    }
    let last = &entries[end - 1];
    let mut buf = vec![0; (last.offset + last.len - base) as usize];
    file.seek(SeekFrom::Start(base))?;
    file.read_exact(&mut buf)?;
    Ok((buf, end))
}

fn record_bytes<'a>(buf: &'a [u8], base: u64, e: &Entry) -> &'a [u8] {
    let start = (e.offset - base) as usize;
    let mut raw = &buf[start..start + e.len as usize];
    while let [rest @ .., b'\n' | b'\r'] = raw {
        raw = rest;
    }
    raw
}

/// decodes a record's top level only, and a nested object only along the
/// paths asked for.
struct Record<'a>(Option<HashMap<String, &'a RawValue>>);

impl<'a> Record<'a> {
    fn new(raw: &'a [u8]) -> Self {
        Self(serde_json::from_slice(raw).ok())
    }

    fn lookup(&self, path: &[&str]) -> Option<&'a RawValue> {
        let v = *self.0.as_ref()?.get(path[0])?;
        match path {
            [_] => Some(v),
            [_, key] => {
                let nested: HashMap<String, &'a RawValue> = serde_json::from_str(v.get()).ok()?;
                nested.get(*key).copied()
            }
            _ => None,
        }
    }
}

/// picks, for each column, the first candidate that decodes on any record at
/// the head of the file. The sample is bounded so opening a large file stays
/// fast.
pub(super) fn detect_schema(file: &File, entries: &[Entry]) -> Schema {
    let mut schema = Schema::default();
    if entries.is_empty() {
        return schema;
    }
    let Ok((buf, end)) = read_span(file, entries, 0, SAMPLE_RECORDS, SAMPLE_BYTES) else {
        return schema;
    };
    let mut best = CANDIDATES.map(<[Candidate]>::len);
    for e in &entries[..end] {
        let record = Record::new(record_bytes(&buf, entries[0].offset, e));
        for (c, candidates) in CANDIDATES.iter().enumerate() {
            if let Some(i) = candidates[..best[c]].iter().position(|cand| {
                record
                    .lookup(cand.path)
                    .and_then(|v| (cand.decode)(Some(v)))
                    .is_some()
            }) {
                best[c] = i;
            }
        }
    }
    for (c, i) in best.into_iter().enumerate() {
        if i < CANDIDATES[c].len() {
            schema.0[c] = Some(i as u8);
        }
    }
    schema
}

/// serves the background scan, the visible-row fill and the selected record
/// alike.
pub(super) fn extract(raw: &[u8], schema: Schema) -> Cells {
    let mut cells = Cells::default();
    if schema == Schema::default() {
        return cells;
    }
    let record = Record::new(raw);
    if record.0.is_none() {
        return cells;
    }
    for (c, chosen) in schema.0.iter().enumerate() {
        if let Some(i) = chosen {
            let cand = &CANDIDATES[c][*i as usize];
            cells.0[c] = (cand.decode)(record.lookup(cand.path));
        }
    }
    cells
}

/// the numeric row kept for every record of the file; text lives in the
/// bounded previews cache instead.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Metrics {
    pub(super) status: Status,
    pub(super) latency_ms: Option<f32>,
    pub(super) tokens_in: Option<u32>,
}

impl Metrics {
    pub(super) fn of(cells: &Cells) -> Self {
        Self {
            status: cells.get(Column::Status).map_or(Status::None, |c| c.status),
            latency_ms: cells.get(Column::Latency).map(|c| c.num as f32),
            tokens_in: cells
                .get(Column::TokensIn)
                .map(|c| c.num.min(u32::MAX as f64) as u32),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Aggregate {
    pub(super) scanned: usize,
    pub(super) ok: usize,
    pub(super) errors: usize,
    pub(super) tokens_in: u64,
    pub(super) tokens_out: u64,
    pub(super) has_tokens_out: bool,
    pub(super) max_latency: f32,
    pub(super) models: HashMap<String, usize>,
    pub(super) latency: LatencyHistogram,
    pub(super) done: bool,
}

impl Aggregate {
    fn add(&mut self, row: Metrics, cells: &Cells) {
        self.scanned += 1;
        match row.status {
            Status::Ok => self.ok += 1,
            Status::Error => self.errors += 1,
            Status::None | Status::Unscanned => {}
        }
        self.tokens_in += u64::from(row.tokens_in.unwrap_or(0));
        if let Some(out) = cells.get(Column::TokensOut) {
            self.tokens_out += out.num as u64;
            self.has_tokens_out = true;
        }
        if let Some(ms) = row.latency_ms {
            self.latency.add(ms);
            self.max_latency = self.max_latency.max(ms);
        }
        if let Some(model) = cells.get(Column::Model) {
            *self.models.entry(model.text.clone()).or_default() += 1;
        }
    }

    fn merge(&mut self, b: Aggregate) {
        self.scanned += b.scanned;
        self.ok += b.ok;
        self.errors += b.errors;
        self.tokens_in += b.tokens_in;
        self.tokens_out += b.tokens_out;
        self.has_tokens_out |= b.has_tokens_out;
        self.max_latency = self.max_latency.max(b.max_latency);
        for (k, v) in b.models {
            *self.models.entry(k).or_default() += v;
        }
        self.latency.merge(&b.latency);
    }

    pub(super) fn top_model(&self) -> Option<&str> {
        self.models
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
            .map(|(k, _)| k.as_str())
    }
}

/// buckets latencies on a log scale (2% wide), so percentiles update while
/// the scan runs without keeping every value.
#[derive(Clone, Debug)]
pub(super) struct LatencyHistogram {
    counts: Vec<u32>,
    pub(super) n: usize,
}

impl Default for LatencyHistogram {
    fn default() -> Self {
        Self {
            counts: vec![0; 1100],
            n: 0,
        }
    }
}

const HIST_BASE: f64 = 1.02;

impl LatencyHistogram {
    pub(super) fn add(&mut self, ms: f32) {
        let i = if ms >= 1.0 {
            (1 + (f64::from(ms).ln() / HIST_BASE.ln()) as usize).min(self.counts.len() - 1)
        } else {
            0
        };
        self.counts[i] += 1;
        self.n += 1;
    }

    fn merge(&mut self, o: &LatencyHistogram) {
        for (a, b) in self.counts.iter_mut().zip(&o.counts) {
            *a += b;
        }
        self.n += o.n;
    }

    pub(super) fn quantile(&self, q: f64) -> f32 {
        if self.n == 0 {
            return 0.0;
        }
        let rank = ((q * self.n as f64) as usize).min(self.n - 1);
        let mut seen = 0;
        for (i, c) in self.counts.iter().enumerate() {
            seen += *c as usize;
            if seen > rank {
                // the bucket's lower edge, so every value counted in it compares >= the quantile
                return if i == 0 {
                    0.0
                } else {
                    HIST_BASE.powi(i as i32 - 1) as f32
                };
            }
        }
        0.0
    }
}

/// the metrics of entries [start, start + rows.len()).
pub(super) struct ScanChunk {
    pub(super) start: usize,
    pub(super) rows: Vec<Metrics>,
    pub(super) part: Aggregate,
}

pub(super) fn scan_chunk(
    file: &File,
    entries: &[Entry],
    schema: Schema,
    start: usize,
) -> io::Result<ScanChunk> {
    let (buf, end) = read_span(file, entries, start, SCAN_CHUNK_RECORDS, SCAN_CHUNK_BYTES)?;
    let mut chunk = ScanChunk {
        start,
        rows: Vec::with_capacity(end - start),
        part: Aggregate::default(),
    };
    for e in &entries[start..end] {
        let cells = extract(record_bytes(&buf, entries[start].offset, e), schema);
        let row = Metrics::of(&cells);
        chunk.rows.push(row);
        chunk.part.add(row, &cells);
    }
    Ok(chunk)
}

impl super::State {
    /// merges a chunk only when it is the next one expected, so a replayed or
    /// stale chunk cannot count twice.
    pub(super) fn on_scan_chunk(&mut self, chunk: ScanChunk) {
        if chunk.start != self.scan_next {
            return;
        }
        for (i, row) in chunk.rows.iter().enumerate() {
            let m = &mut self.metrics[chunk.start + i];
            if m.status == Status::Unscanned {
                *m = *row;
            }
        }
        self.scan_next += chunk.rows.len();
        self.agg.merge(chunk.part);
        self.agg.done = self.scan_next >= self.entries.len();
    }
}
