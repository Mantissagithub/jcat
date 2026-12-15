package main

import (
	"fmt"
	"strings"
	"testing"

	"github.com/charmbracelet/x/ansi"
)

func scanAll(m *model) {
	for cmd := m.Init(); cmd != nil; {
		_, cmd = m.Update(cmd())
	}
}

func lineWith(view, needle string) string {
	for _, line := range strings.Split(view, "\n") {
		if strings.Contains(ansi.Strip(line), needle) {
			return line
		}
	}
	return ""
}

func TestOverviewPaintsBeforeTheScanFinishes(t *testing.T) {
	m := openOverview(t, 120, 32, traceRecord, plainRecord)
	view := ansi.Strip(m.View().Content)
	for _, want := range []string{"scanning 0%", "fix flaky retry test", "48.2s", "18.3k", "✕ triage OOM in worker pool"} {
		if !strings.Contains(view, want) {
			t.Fatalf("first paint is missing %q:\n%s", want, view)
		}
	}
	scanAll(m)
	view = ansi.Strip(m.View().Content)
	for _, want := range []string{"1 ok", "1 error 50%", "latency p50", "p95", "tokens 45.3k in  7.2k out", "model agent-large"} {
		if !strings.Contains(view, want) {
			t.Fatalf("stats strip is missing %q after the scan:\n%s", want, view)
		}
	}
	if strings.Contains(view, "scanning") {
		t.Fatal("stats strip still says scanning")
	}
}

func TestOverviewSummaryPreviewsTheSelectedRecord(t *testing.T) {
	m := openOverview(t, 120, 32, traceRecord, plainRecord)
	view := ansi.Strip(m.View().Content)
	for _, want := range []string{"run-0001", "conversation", "5 messages", "1 system", "4 tool · bash", "Task · The retry test fails.", "c open chat"} {
		if !strings.Contains(view, want) {
			t.Fatalf("trace summary is missing %q:\n%s", want, view)
		}
	}
	press(m, "j")
	view = ansi.Strip(m.View().Content)
	for _, want := range []string{"record 2", "fields", "error", "killed"} {
		if !strings.Contains(view, want) {
			t.Fatalf("plain record summary is missing %q:\n%s", want, view)
		}
	}
	if strings.Contains(view, "open chat") {
		t.Fatal("a record without a trace should not offer chat")
	}
}

func TestOverviewMarksTheSlowestRows(t *testing.T) {
	var records []string
	for i := 1; i <= 12; i++ {
		records = append(records, fmt.Sprintf(`{"status":"ok","latency_ms":%d,"task":"task %02d"}`, i*1000, i))
	}
	m := openOverview(t, 120, 32, records...)
	m.color = true
	scanAll(m)
	view := m.View().Content
	slow := "38;2;255;250;194"
	if !strings.Contains(lineWith(view, "task 12"), slow) {
		t.Fatal("the slowest record should be marked")
	}
	if strings.Contains(lineWith(view, "task 05"), slow) {
		t.Fatal("a typical record should not be marked slow")
	}
}

func TestOverviewFilterNarrowsTheTable(t *testing.T) {
	m := openOverview(t, 120, 32, traceRecord, plainRecord)
	m.leftQuery = "OOM"
	if err := m.filter(); err != nil {
		t.Fatal(err)
	}
	view := ansi.Strip(m.View().Content)
	if strings.Contains(view, "fix flaky retry test") || !strings.Contains(view, "1/2 /OOM") {
		t.Fatalf("filtered table:\n%s", view)
	}
	press(m, "esc")
	if len(m.visible) != 2 || m.screen != overviewScreen {
		t.Fatal("Esc should clear the record filter and stay on the overview")
	}
}

func TestOverviewNamesTheTitleColumnAfterItsField(t *testing.T) {
	m := openOverview(t, 120, 32, `{"level":"info","event":"service_started"}`, `{"level":"error","event":"upstream_timeout"}`)
	view := ansi.Strip(m.View().Content)
	if !strings.Contains(view, " #   event") || !strings.Contains(view, "service_started") {
		t.Fatalf("title column should be headed by its field name:\n%s", view)
	}
}
