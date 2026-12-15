package main

import (
	"fmt"
	"os"
	"strings"
	"testing"
)

func detected(t *testing.T, records ...string) schema {
	t.Helper()
	file, err := os.Open(writeRecords(t, records...))
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	entries, err := indexFile(file)
	if err != nil {
		t.Fatal(err)
	}
	return detectSchema(file, entries)
}

func chosen(s schema, c column) string {
	if !s.has(c) {
		return ""
	}
	return strings.Join(candidates[c][s[c]-1].path, ".")
}

func TestDetectSchemaPicksFirstCandidateThatDecodes(t *testing.T) {
	cases := []struct {
		name    string
		records []string
		want    map[column]string
	}{
		{"agent trace", []string{traceRecord}, map[column]string{statusCol: "status", titleCol: "task", latencyCol: "latency_ms", tokensInCol: "usage.input_tokens", tokensOutCol: "usage.output_tokens", modelCol: "model", idCol: "run_id"}},
		{"object message is not a title", []string{`{"message":{"role":"user"},"summary":"short"}`}, map[column]string{titleCol: "summary"}},
		{"field on a later record", []string{`{"event":"a"}`, `{"event":"b","level":"warn","duration":"1.5s"}`}, map[column]string{titleCol: "event", statusCol: "level", latencyCol: "duration"}},
		{"higher priority wins across records", []string{`{"name":"n"}`, `{"task":"t"}`}, map[column]string{titleCol: "task"}},
		{"bool status", []string{`{"ok":false,"tokens":12}`}, map[column]string{statusCol: "ok", tokensInCol: "tokens"}},
		{"error presence", []string{`{"error":null}`, `{"error":"boom"}`}, map[column]string{statusCol: "error"}},
		{"nothing recognised", []string{`{"foo":1}`, `[1,2]`, `not json`}, map[column]string{}},
	}
	for _, tc := range cases {
		s := detected(t, tc.records...)
		for c := column(0); c < numColumns; c++ {
			if got := chosen(s, c); got != tc.want[c] {
				t.Errorf("%s: column %d = %q, want %q", tc.name, c, got, tc.want[c])
			}
		}
		if s.hasTable() != (len(tc.want) > 0) {
			t.Errorf("%s: hasTable = %v", tc.name, s.hasTable())
		}
	}
}

func TestExtractDecodesUnitsAndStatus(t *testing.T) {
	var s schema
	s[statusCol] = 1  // status
	s[latencyCol] = 4 // duration
	s[titleCol] = 1   // task
	cases := []struct {
		raw     string
		status  statusKind
		latency float32
		title   string
	}{
		{`{"status":"FAILED","duration":250,"task":"a  b"}`, statusError, 250, "a b"},
		{`{"status":"ok","duration":"1.5s"}`, statusOK, 1500, ""},
		{`{"status":"warn","duration":null}`, statusNone, -1, ""},
		{`{}`, statusNone, -1, ""},
		{`{bad`, statusNone, -1, ""},
	}
	for _, tc := range cases {
		cells := extract([]byte(tc.raw), s)
		row := metricsOf(cells)
		if row.status != tc.status || row.latencyMS != tc.latency || cells[titleCol].text != tc.title {
			t.Errorf("%s: got status %d latency %v title %q", tc.raw, row.status, row.latencyMS, cells[titleCol].text)
		}
	}
}

func TestLatencyHistogramQuantilesStayWithinBucketWidth(t *testing.T) {
	var h latencyHistogram
	for i := 1; i <= 1000; i++ {
		h.add(float32(i * 10))
	}
	for _, c := range []struct{ q, want float64 }{{0.5, 5010}, {0.95, 9510}} {
		got := float64(h.quantile(c.q))
		if got < c.want*0.97 || got > c.want*1.03 {
			t.Errorf("p%v = %v, want about %v", c.q*100, got, c.want)
		}
	}
}

func TestScanChunksMergeOnceAndInOrder(t *testing.T) {
	records := make([]string, scanChunkRecords+500)
	for i := range records {
		status := "ok"
		if i%10 == 0 {
			status = "error"
		}
		records[i] = fmt.Sprintf(`{"status":%q,"latency_ms":%d,"usage":{"input_tokens":2,"output_tokens":1},"task":"t%d"}`, status, i+1, i)
	}
	m := openTestModel(t, false, 120, 32, records...)
	m.cacheVisiblePreviews()
	if m.metrics[0].status != statusError || m.metrics[1].status != statusOK {
		t.Fatal("visible rows should have metrics before the scan reaches them")
	}
	first := m.Init()().(scanChunkMsg)
	second := scanCmd(m.file, m.entries, m.schema, len(first.rows))().(scanChunkMsg)
	if cmd := m.onScanChunk(second); cmd != nil || m.agg.scanned != 0 {
		t.Fatal("a chunk arriving before its predecessor must be ignored")
	}
	next := m.onScanChunk(first)
	m.onScanChunk(first)
	if m.agg.scanned != len(first.rows) || next == nil || m.agg.done {
		t.Fatalf("after first chunk: scanned %d, done %v", m.agg.scanned, m.agg.done)
	}
	m.Update(next())
	if !m.agg.done || m.agg.scanned != len(records) || m.agg.errors != (len(records)+9)/10 || m.agg.tokensIn != int64(2*len(records)) {
		t.Fatalf("after scan: done %v scanned %d errors %d tokens %d", m.agg.done, m.agg.scanned, m.agg.errors, m.agg.tokensIn)
	}
	if p95 := m.agg.latency.quantile(0.95); p95 < 2350 || p95 > 2500 {
		t.Fatalf("p95 = %v", p95)
	}
}
