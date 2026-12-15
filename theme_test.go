package main

import (
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

func TestColoursComeOnlyFromTheTheme(t *testing.T) {
	literal := regexp.MustCompile(`lipgloss\.Color\(|#[0-9a-fA-F]{6}\b|\\x1b\[[349]|\\033\[[349]`)
	files, err := filepath.Glob("*.go")
	if err != nil {
		t.Fatal(err)
	}
	for _, name := range files {
		if name == "theme.go" || name == "main.go" || strings.HasSuffix(name, "_test.go") {
			continue
		}
		src, err := os.ReadFile(name)
		if err != nil {
			t.Fatal(err)
		}
		for i, line := range strings.Split(string(src), "\n") {
			if literal.MatchString(line) {
				t.Errorf("%s:%d names a colour outside theme.go: %s", name, i+1, strings.TrimSpace(line))
			}
		}
	}
}

const traceRecord = `{"run_id":"run-0001","status":"ok","latency_ms":48211,"usage":{"input_tokens":18342,"output_tokens":3057},"model":"agent-large","task":"fix flaky retry test","traces":[{"nodes":[` +
	`{"message":{"role":"system","content":"You are a coding agent."}},` +
	`{"message":{"role":"user","content":"## Task\nThe ` + "`retry`" + ` test **fails**.\n\n- reproduce it"}},` +
	`{"message":{"role":"assistant","content":"<plan><step id=\"1\">Run it</step></plan>"}},` +
	`{"message":{"role":"tool","name":"bash","content":"--- FAIL: TestRetry (0.10s)\nFAIL"}},` +
	`{"message":{"role":"assistant","content":"Fixed with one timestamp."}}]}]}`

const plainRecord = `{"status":"error","latency_ms":91550,"usage":{"input_tokens":26990,"output_tokens":4100},"task":"triage OOM in worker pool","error":"killed"}`

func writeRecords(t *testing.T, records ...string) string {
	t.Helper()
	path := filepath.Join(t.TempDir(), "traces.jsonl")
	if err := os.WriteFile(path, []byte(strings.Join(records, "\n")+"\n"), 0600); err != nil {
		t.Fatal(err)
	}
	return path
}

func openTestModel(t *testing.T, color bool, width, height int, records ...string) *model {
	t.Helper()
	file, err := os.Open(writeRecords(t, records...))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { file.Close() })
	entries, err := indexFile(file)
	if err != nil {
		t.Fatal(err)
	}
	m := newModel("traces.jsonl", file, entries, color)
	m.width, m.height = width, height
	m.loadSelected()
	return m
}

func TestNoColourScreensNeverEmitColourEscapes(t *testing.T) {
	m := openTestModel(t, false, 120, 32, traceRecord, plainRecord)
	views := map[string]string{"fields": m.View().Content}
	m.setScreen(overviewScreen)
	views["overview"] = m.View().Content
	m.setScreen(chatScreen)
	views["chat"] = m.View().Content
	m.setScreen(fieldsScreen)
	m.key("r")
	views["raw"] = m.View().Content
	m.key("?")
	views["help"] = m.View().Content
	m.key("?")
	m.startSearch(inspectorSearch)
	views["search"] = m.View().Content
	for name, view := range views {
		if strings.Contains(view, "\x1b[38;") || strings.Contains(view, "\x1b[48;") {
			t.Errorf("%s screen emitted a colour escape with colour off: %q", name, view)
		}
	}
}

func TestColourScreensUseThePalette(t *testing.T) {
	m := openTestModel(t, true, 120, 32, traceRecord)
	view := m.View().Content
	if !strings.Contains(view, "38;2;93;228;199") {
		t.Fatalf("expected the Poimandres accent in the colour view: %q", view)
	}
}
