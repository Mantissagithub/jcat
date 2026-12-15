package main

import (
	"bytes"
	"encoding/json"
	"math"
	"os"
	"strings"
	"time"

	tea "charm.land/bubbletea/v2"
)

type column uint8

const (
	statusCol column = iota
	titleCol
	latencyCol
	tokensInCol
	tokensOutCol
	modelCol
	timeCol
	idCol
	numColumns
)

type statusKind uint8

const (
	unscanned statusKind = iota
	statusNone
	statusOK
	statusError
)

// cell is one decoded value. Which of status, num and text matters depends
// on the column; set is false when the record lacks the value.
type cell struct {
	set    bool
	status statusKind
	num    float64
	text   string
}

// A candidate's decode is called with nil when the record lacks the path.
// It reports false for a value of the wrong shape, so an object under
// "message" is never taken for a title.
type candidate struct {
	path   []string
	decode func(json.RawMessage) (cell, bool)
}

func cand(path string, decode func(json.RawMessage) (cell, bool)) candidate {
	return candidate{strings.Split(path, "."), decode}
}

var candidates = [numColumns][]candidate{
	statusCol:    {cand("status", wordStatus), cand("level", wordStatus), cand("severity", wordStatus), cand("ok", boolStatus), cand("success", boolStatus), cand("error", presenceStatus)},
	titleCol:     {cand("task", scalarText), cand("title", scalarText), cand("name", scalarText), cand("event", scalarText), cand("message", scalarText), cand("summary", scalarText)},
	latencyCol:   {cand("latency_ms", millis), cand("duration_ms", millis), cand("elapsed_ms", millis), cand("duration", millisOrDuration), cand("latency", millisOrDuration)},
	tokensInCol:  {cand("usage.input_tokens", count), cand("usage.prompt_tokens", count), cand("usage.total_tokens", count), cand("tokens", count), cand("total_tokens", count)},
	tokensOutCol: {cand("usage.output_tokens", count), cand("usage.completion_tokens", count)},
	modelCol:     {cand("model", scalarText)},
	timeCol:      {cand("timestamp", scalarText), cand("time", scalarText), cand("ts", scalarText), cand("created_at", scalarText), cand("started_at", scalarText)},
	idCol:        {cand("id", scalarText), cand("run_id", scalarText), cand("trace_id", scalarText)},
}

func statusWord(s string) statusKind {
	switch strings.ToLower(strings.TrimSpace(s)) {
	case "ok", "success", "succeeded", "pass", "passed", "done", "complete", "completed", "info", "debug":
		return statusOK
	case "error", "err", "fail", "failed", "failure", "fatal", "critical", "exception", "timeout", "timed_out":
		return statusError
	}
	return statusNone
}

func wordStatus(v json.RawMessage) (cell, bool) {
	var s string
	if v == nil || json.Unmarshal(v, &s) != nil {
		return cell{}, false
	}
	return cell{set: true, status: statusWord(s), text: s}, true
}

func boolStatus(v json.RawMessage) (cell, bool) {
	var b bool
	if v == nil || json.Unmarshal(v, &b) != nil {
		return cell{}, false
	}
	if b {
		return cell{set: true, status: statusOK}, true
	}
	return cell{set: true, status: statusError}, true
}

// presenceStatus reads an "error" field: absent or empty means success.
func presenceStatus(v json.RawMessage) (cell, bool) {
	switch strings.TrimSpace(string(v)) {
	case "", "null", "false", `""`, "{}", "[]":
		return cell{set: true, status: statusOK}, true
	}
	return cell{set: true, status: statusError}, true
}

func scalarText(v json.RawMessage) (cell, bool) {
	var s string
	if v != nil && json.Unmarshal(v, &s) == nil {
		s = strings.Join(strings.Fields(safeText(s)), " ")
		return cell{set: s != "", text: s}, s != ""
	}
	if f, ok := number(v); ok {
		return cell{set: true, num: f, text: string(v)}, true
	}
	return cell{}, false
}

func number(v json.RawMessage) (float64, bool) {
	var f float64
	if len(v) == 0 || v[0] != '-' && (v[0] < '0' || v[0] > '9') || json.Unmarshal(v, &f) != nil {
		return 0, false
	}
	return f, true
}

func millis(v json.RawMessage) (cell, bool) {
	f, ok := number(v)
	return cell{set: ok, num: f}, ok
}

// Bare numbers are milliseconds; strings are Go durations such as "1.5s".
func millisOrDuration(v json.RawMessage) (cell, bool) {
	if c, ok := millis(v); ok {
		return c, true
	}
	var s string
	if v == nil || json.Unmarshal(v, &s) != nil {
		return cell{}, false
	}
	d, err := time.ParseDuration(strings.TrimSpace(s))
	if err != nil {
		return cell{}, false
	}
	return cell{set: true, num: float64(d) / float64(time.Millisecond)}, true
}

func count(v json.RawMessage) (cell, bool) {
	f, ok := number(v)
	return cell{set: ok, num: f}, ok && f >= 0
}

// schema holds, per column, 1 + the index of the chosen candidate. The zero
// value detects nothing, so a model built without detection shows today's
// record summaries.
type schema [numColumns]uint8

func (s schema) has(c column) bool { return s[c] > 0 }

// label names a detected column after its source field, e.g. "event".
func (s schema) label(c column, fallback string) string {
	if !s.has(c) {
		return fallback
	}
	path := candidates[c][s[c]-1].path
	return path[len(path)-1]
}

func (s schema) hasTable() bool {
	return s.has(statusCol) || s.has(titleCol) || s.has(latencyCol) || s.has(tokensInCol)
}

func (s schema) scans() bool {
	return s.has(statusCol) || s.has(latencyCol) || s.has(tokensInCol) || s.has(tokensOutCol) || s.has(modelCol)
}

const (
	sampleRecords    = 256
	sampleBytes      = 8 << 20
	scanChunkRecords = 2048
	scanChunkBytes   = 4 << 20
)

// readSpan reads entries [start, end) with one ReadAt, stopping early at
// maxRecords or once maxBytes is exceeded (always at least one record).
func readSpan(f *os.File, entries []entry, start, maxRecords int, maxBytes int64) ([]byte, int, error) {
	end := start
	base := entries[start].offset
	for end < len(entries) && end-start < maxRecords {
		if end > start && entries[end].offset+int64(entries[end].length)-base > maxBytes {
			break
		}
		end++
	}
	last := entries[end-1]
	buf := make([]byte, last.offset+int64(last.length)-base)
	_, err := f.ReadAt(buf, base)
	return buf, end, err
}

func recordBytes(buf []byte, base int64, e entry) []byte {
	start := e.offset - base
	return bytes.TrimRight(buf[start:start+int64(e.length)], "\r\n")
}

// detectSchema picks, for each column, the first candidate that decodes on
// any record at the head of the file. The sample is bounded so opening a
// large file stays fast.
func detectSchema(f *os.File, entries []entry) schema {
	var s schema
	if len(entries) == 0 {
		return s
	}
	buf, end, err := readSpan(f, entries, 0, sampleRecords, sampleBytes)
	if err != nil {
		return s
	}
	var best [numColumns]int
	for c := range best {
		best[c] = len(candidates[c])
	}
	for _, e := range entries[:end] {
		r := newRecord(recordBytes(buf, entries[0].offset, e))
		for c := range candidates {
			for i := 0; i < best[c]; i++ {
				if v := r.lookup(candidates[c][i].path); v != nil {
					if _, ok := candidates[c][i].decode(v); ok {
						best[c] = i
						break
					}
				}
			}
		}
	}
	for c := range best {
		if best[c] < len(candidates[c]) {
			s[c] = uint8(best[c] + 1)
		}
	}
	return s
}

// record decodes one JSON object a level at a time, only along the paths
// asked for.
type record struct {
	top    map[string]json.RawMessage
	nested map[string]map[string]json.RawMessage
}

func newRecord(raw []byte) record {
	var r record
	_ = json.Unmarshal(raw, &r.top)
	return r
}

func (r *record) lookup(path []string) json.RawMessage {
	v := r.top[path[0]]
	if len(path) == 1 || v == nil {
		return v
	}
	obj, ok := r.nested[path[0]]
	if !ok {
		_ = json.Unmarshal(v, &obj)
		if r.nested == nil {
			r.nested = make(map[string]map[string]json.RawMessage)
		}
		r.nested[path[0]] = obj
	}
	return obj[path[1]]
}

// extract serves the background scan, the visible-row fill and the selected
// record alike.
func extract(raw []byte, s schema) [numColumns]cell {
	var cells [numColumns]cell
	if s == (schema{}) {
		return cells
	}
	r := newRecord(raw)
	if r.top == nil {
		return cells
	}
	for c := range cells {
		if !s.has(column(c)) {
			continue
		}
		cand := candidates[c][s[c]-1]
		if v, ok := cand.decode(r.lookup(cand.path)); ok {
			cells[c] = v
		}
	}
	return cells
}

// metrics is the numeric row kept for every record of the file; text lives
// in the bounded previews cache instead.
type metrics struct {
	status    statusKind
	latencyMS float32
	tokensIn  int32
}

func metricsOf(cells [numColumns]cell) metrics {
	row := metrics{status: statusNone, latencyMS: -1, tokensIn: -1}
	if cells[statusCol].set {
		row.status = cells[statusCol].status
	}
	if cells[latencyCol].set {
		row.latencyMS = float32(cells[latencyCol].num)
	}
	if cells[tokensInCol].set {
		row.tokensIn = int32(min(cells[tokensInCol].num, math.MaxInt32))
	}
	return row
}

type aggregate struct {
	scanned, ok, errors int
	tokensIn, tokensOut int64
	hasTokensOut        bool
	maxLatency          float32
	models              map[string]int
	latency             latencyHistogram
	done                bool
}

func (a *aggregate) add(row metrics, cells [numColumns]cell) {
	a.scanned++
	switch row.status {
	case statusOK:
		a.ok++
	case statusError:
		a.errors++
	}
	if row.tokensIn >= 0 {
		a.tokensIn += int64(row.tokensIn)
	}
	if cells[tokensOutCol].set {
		a.tokensOut += int64(cells[tokensOutCol].num)
		a.hasTokensOut = true
	}
	if row.latencyMS >= 0 {
		a.latency.add(row.latencyMS)
		a.maxLatency = max(a.maxLatency, row.latencyMS)
	}
	if cells[modelCol].set {
		if a.models == nil {
			a.models = make(map[string]int)
		}
		a.models[cells[modelCol].text]++
	}
}

func (a *aggregate) merge(b *aggregate) {
	a.scanned += b.scanned
	a.ok += b.ok
	a.errors += b.errors
	a.tokensIn += b.tokensIn
	a.tokensOut += b.tokensOut
	a.hasTokensOut = a.hasTokensOut || b.hasTokensOut
	a.maxLatency = max(a.maxLatency, b.maxLatency)
	for k, v := range b.models {
		if a.models == nil {
			a.models = make(map[string]int)
		}
		a.models[k] += v
	}
	a.latency.merge(&b.latency)
}

func (a *aggregate) topModel() string {
	best, n := "", 0
	for k, v := range a.models {
		if v > n || v == n && k < best {
			best, n = k, v
		}
	}
	return best
}

// latencyHistogram buckets latencies on a log scale (2% wide), so
// percentiles update while the scan runs without keeping every value.
type latencyHistogram struct {
	counts [1100]uint32
	n      int
}

const histBase = 1.02

func (h *latencyHistogram) add(ms float32) {
	i := 0
	if ms >= 1 {
		i = min(len(h.counts)-1, 1+int(math.Log(float64(ms))/math.Log(histBase)))
	}
	h.counts[i]++
	h.n++
}

func (h *latencyHistogram) merge(o *latencyHistogram) {
	for i, c := range o.counts {
		h.counts[i] += c
	}
	h.n += o.n
}

func (h *latencyHistogram) quantile(q float64) float32 {
	if h.n == 0 {
		return 0
	}
	rank := min(h.n-1, int(q*float64(h.n)))
	seen := 0
	for i, c := range h.counts {
		seen += int(c)
		if seen > rank {
			if i == 0 {
				return 0
			}
			// The bucket's lower edge, so every value counted in it compares >= the quantile.
			return float32(math.Pow(histBase, float64(i-1)))
		}
	}
	return 0
}

// scanChunkMsg carries the metrics of entries [start, start+len(rows)).
// The command that builds it reads only immutable inputs; Update alone
// writes the model.
type scanChunkMsg struct {
	start int
	rows  []metrics
	part  aggregate
	err   error
}

func scanCmd(f *os.File, entries []entry, s schema, start int) tea.Cmd {
	return func() tea.Msg {
		buf, end, err := readSpan(f, entries, start, scanChunkRecords, scanChunkBytes)
		msg := scanChunkMsg{start: start, err: err}
		if err != nil {
			return msg
		}
		msg.rows = make([]metrics, 0, end-start)
		for _, e := range entries[start:end] {
			cells := extract(recordBytes(buf, entries[start].offset, e), s)
			row := metricsOf(cells)
			msg.rows = append(msg.rows, row)
			msg.part.add(row, cells)
		}
		return msg
	}
}

// onScanChunk merges a chunk only when it is the next one expected, so a
// replayed or stale chunk cannot count twice.
func (m *model) onScanChunk(msg scanChunkMsg) tea.Cmd {
	if msg.start != m.scanNext || msg.err != nil {
		return nil
	}
	for i, row := range msg.rows {
		if m.metrics[msg.start+i].status == unscanned {
			m.metrics[msg.start+i] = row
		}
	}
	m.agg.merge(&msg.part)
	m.scanNext += len(msg.rows)
	if m.scanNext >= len(m.entries) {
		m.agg.done = true
		return nil
	}
	return scanCmd(m.file, m.entries, m.schema, m.scanNext)
}
