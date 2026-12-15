package main

import (
	"strings"
	"testing"

	"charm.land/lipgloss/v2"
)

func TestInspectorWrapsAtTheWidthItIsDrawnAt(t *testing.T) {
	if got := computeLayout(120, 32, fieldsScreen).inspector.innerW(); got != 74 {
		t.Fatalf("inspector inner width at 120 cols = %d, want 74", got)
	}
}

func TestEveryRowFitsTheTerminal(t *testing.T) {
	long := `{"key_` + strings.Repeat("k", 90) + `":"` + strings.Repeat("value ", 60) + `","n":` + strings.Repeat("9", 150) + `}`
	for _, size := range [][2]int{{120, 32}, {80, 24}, {60, 12}} {
		m := openTestModel(t, true, size[0], size[1], long, traceRecord)
		for _, keys := range [][]string{{}, {"r"}, {"r", "tab", "l"}} {
			for _, k := range keys {
				m.key(k)
			}
			view := m.View().Content
			lines := strings.Split(view, "\n")
			if len(lines) != size[1] {
				t.Errorf("%dx%d after %v: %d rows", size[0], size[1], keys, len(lines))
			}
			for i, line := range lines {
				if w := lipgloss.Width(line); w > size[0] {
					t.Errorf("%dx%d after %v: row %d is %d cells wide", size[0], size[1], keys, i, w)
				}
			}
		}
	}
}

func TestPagingMovesByTheRowsDrawn(t *testing.T) {
	m := openTestModel(t, false, 120, 32, `{"a":"`+strings.Repeat(`line\n`, 200)+`"}`)
	m.focus = inspectorFocus
	m.key("pgdown")
	view := m.rightPanel(m.layout().inspector.w, m.layout().inspector.h)
	drawn := strings.Count(view, "\n") + 1 - 3
	if m.inspectorScroll != drawn {
		t.Fatalf("pgdown scrolled %d rows, panel shows %d", m.inspectorScroll, drawn)
	}
}
