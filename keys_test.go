package main

import (
	"strings"
	"testing"

	"charm.land/lipgloss/v2"
	"github.com/charmbracelet/x/ansi"
)

func openOverview(t *testing.T, width, height int, records ...string) *model {
	t.Helper()
	m := openTestModel(t, false, width, height, records...)
	m.screen, m.home = overviewScreen, overviewScreen
	m.loadSelected()
	return m
}

func press(m *model, keys ...string) {
	for _, k := range keys {
		m.key(k)
	}
}

func TestEnterOpensChatForTracesAndFieldsOtherwise(t *testing.T) {
	m := openOverview(t, 120, 32, traceRecord, plainRecord)
	press(m, "enter")
	if m.screen != chatScreen {
		t.Fatalf("Enter on a trace opened screen %d, want chat", m.screen)
	}
	press(m, "esc", "j", "enter")
	if m.screen != fieldsScreen || m.selected != 1 {
		t.Fatalf("Enter on a plain record opened screen %d (selected %d), want fields", m.screen, m.selected)
	}
	press(m, "esc")
	if m.screen != overviewScreen {
		t.Fatal("Esc with no search should return to the overview")
	}
}

func TestScreenKeysFromOverview(t *testing.T) {
	m := openOverview(t, 120, 32, traceRecord)
	for _, step := range []struct {
		key  string
		want screen
	}{{"r", rawScreen}, {"r", fieldsScreen}, {"esc", overviewScreen}, {"f", fieldsScreen}, {"c", chatScreen}, {"r", rawScreen}, {"c", chatScreen}, {"esc", overviewScreen}} {
		press(m, step.key)
		if m.screen != step.want {
			t.Fatalf("after %q: screen %d, want %d", step.key, m.screen, step.want)
		}
	}
}

func TestEscClearsTheFocusedSearchBeforeLeaving(t *testing.T) {
	m := openOverview(t, 120, 32, traceRecord)
	press(m, "f", "tab")
	m.rightQuery = "retry"
	m.rebuildMatches()
	press(m, "esc")
	if m.rightQuery != "" || m.screen != fieldsScreen {
		t.Fatalf("first Esc should clear the search and stay: query %q screen %d", m.rightQuery, m.screen)
	}
	press(m, "esc")
	if m.screen != overviewScreen {
		t.Fatal("second Esc should return to the overview")
	}

	plain := openTestModel(t, false, 120, 32, traceRecord)
	press(plain, "esc")
	if plain.screen != fieldsScreen {
		t.Fatal("a session that started on fields has no overview to return to")
	}
}

func TestHeaderLightsTheCurrentScreenTab(t *testing.T) {
	m := openOverview(t, 120, 32, traceRecord)
	for _, k := range []string{"", "c", "f", "r"} {
		press(m, k)
		header := strings.Split(m.View().Content, "\n")[0]
		for _, s := range tabs {
			lit := strings.Contains(header, plainTheme.tabOn.Render(screens[s].tab))
			if lit != (s == m.screen) {
				t.Fatalf("on screen %q, tab %q lit = %v: %q", screens[m.screen].tab, screens[s].tab, lit, header)
			}
		}
	}
}

func TestFooterDropsHintsToFitTheWidth(t *testing.T) {
	m := openOverview(t, 200, 32, traceRecord)
	if footer := ansi.Strip(m.footer(200)); !strings.Contains(footer, "q quit") || !strings.Contains(footer, "Enter open") {
		t.Fatalf("wide footer is missing hints: %q", footer)
	}
	for _, w := range []int{50, 64, 80} {
		for _, s := range []screen{overviewScreen, fieldsScreen, rawScreen, chatScreen} {
			m.screen = s
			footer := m.footer(w)
			if lipgloss.Width(footer) > w || strings.HasSuffix(footer, "   ") {
				t.Fatalf("footer for screen %d at %d cols is %d wide: %q", s, w, lipgloss.Width(footer), footer)
			}
		}
	}
}

func TestHelpListsTheScreensBindings(t *testing.T) {
	m := openOverview(t, 120, 32, traceRecord)
	press(m, "?")
	view := m.View().Content
	if !strings.Contains(view, "Filter records by literal text") || !strings.Contains(view, "SEARCH MANUAL") {
		t.Fatalf("help does not list the overview keys:\n%s", view)
	}
	press(m, "?", "f", "?")
	if view := m.View().Content; !strings.Contains(view, "Toggle Fields / Raw JSON") {
		t.Fatalf("help does not list the fields keys:\n%s", view)
	}
}
