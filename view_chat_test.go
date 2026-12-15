package main

import (
	"strings"
	"testing"

	tea "charm.land/bubbletea/v2"
	"github.com/charmbracelet/x/ansi"
)

func chatView(m *model) string { return ansi.Strip(m.View().Content) }

func TestChatShowsTheConversationWithSystemFolded(t *testing.T) {
	m := openOverview(t, 120, 32, traceRecord, plainRecord)
	press(m, "enter")
	view := chatView(m)
	for _, want := range []string{"fix flaky retry test", "run-0001", "▸ SYSTEM  You are a coding agent.", "USER", "2/5", "• reproduce it", "TOOL  bash", "--- FAIL: TestRetry (0.10s)", "<plan>", "outline", "share by length", "agent-large"} {
		if !strings.Contains(view, want) {
			t.Fatalf("chat is missing %q:\n%s", want, view)
		}
	}
	if strings.Contains(view, "## Task") {
		t.Fatal("Markdown should be rendered, not shown as source")
	}
	press(m, "space")
	if view := chatView(m); strings.Contains(view, "▸ SYSTEM") || !strings.Contains(view, "┃ You are a coding agent.") {
		t.Fatalf("space should unfold the system prompt:\n%s", view)
	}
}

func TestChatBracketsMoveBetweenMessages(t *testing.T) {
	m := openOverview(t, 120, 32, traceRecord)
	press(m, "c", "]", "]", "]")
	if !strings.Contains(chatView(m), "▏┃ 4  tool·bash") {
		t.Fatalf("outline should mark message 4:\n%s", chatView(m))
	}
	press(m, "[")
	if !strings.Contains(chatView(m), "▏┃ 3  assistant") {
		t.Fatal("[ should go back one message")
	}
	press(m, "j", "j")
	m.Update(tea.WindowSizeMsg{Width: 140, Height: 40})
	if m.chat.cursor.msg != 2 || !strings.Contains(chatView(m), "▏┃ 3  assistant") {
		t.Fatal("resizing lost the current message")
	}
	press(m, "f")
	if m.screen != fieldsScreen || !strings.Contains(m.View().Content, "Message 3/5 · assistant") {
		t.Fatalf("f should open fields at the message being read:\n%s", chatView(m))
	}
}

func TestChatRecordKeysAndPlaceholder(t *testing.T) {
	m := openOverview(t, 120, 32, traceRecord, plainRecord, traceRecord)
	press(m, "enter", "]", "J")
	view := chatView(m)
	if m.selected != 1 || !strings.Contains(view, "no trace messages · f fields · r raw") || !strings.Contains(view, "triage OOM in worker pool") {
		t.Fatalf("J onto a plain record should show the placeholder:\n%s", view)
	}
	press(m, "J")
	if m.selected != 2 || m.chat.cursor.msg != 0 || !strings.Contains(chatView(m), "▸ SYSTEM") {
		t.Fatal("J onto a trace should open it from the first message, folds reset")
	}
	press(m, "K", "K")
	if m.selected != 0 || m.screen != chatScreen {
		t.Fatal("K should move back while staying in chat")
	}
	press(m, "esc")
	if m.screen != overviewScreen || m.selected != 0 {
		t.Fatal("Esc should return to the overview on the same record")
	}
}

func TestChatHidesTheOutlineOnNarrowTerminals(t *testing.T) {
	m := openOverview(t, 99, 30, traceRecord)
	press(m, "c")
	view := chatView(m)
	if strings.Contains(view, "outline") || !strings.Contains(view, "USER") {
		t.Fatalf("outline should hide below 100 columns:\n%s", view)
	}
	for _, line := range strings.Split(view, "\n") {
		if w := len([]rune(line)); w > 99 {
			t.Fatalf("row is %d wide at 99 columns: %q", w, line)
		}
	}
}

func TestChatScrollStaysInsideTheConversation(t *testing.T) {
	m := openOverview(t, 120, 32, traceRecord)
	press(m, "c", "k", "pgup")
	if m.chat.cursor != (chatCursor{}) {
		t.Fatalf("scrolling up from the top moved to %+v", m.chat.cursor)
	}
	press(m, "end", "pgdown", "pgdown", "j")
	if m.chat.cursor.msg != 4 || !strings.Contains(chatView(m), "5/5") {
		t.Fatalf("scrolling past the end left the cursor at %+v", m.chat.cursor)
	}
	press(m, "home")
	if m.chat.cursor != (chatCursor{}) {
		t.Fatal("home should return to the first message")
	}
}
