package main

import (
	"strings"

	"charm.land/lipgloss/v2"
	"github.com/charmbracelet/x/ansi"
)

// railWidth fits four-digit record numbers and a status dot.
const railWidth = 10

// rect is a panel's outer size, border included.
type rect struct{ w, h int }

func (r rect) innerW() int { return max(1, r.w-4) }
func (r rect) rows() int   { return max(1, r.h-2) }

type layout struct {
	width    int
	tooSmall bool

	list, inspector rect

	stats, table, summary rect

	rail, chat, outline rect
}

// computeLayout is the only place that turns a terminal size into panel
// sizes; wrapping, paging and drawing all read the same rects.
func computeLayout(width, height int, s screen) layout {
	l := layout{width: width, tooSmall: width < 50 || height < 10}
	body := height - 2
	switch s {
	case overviewScreen:
		table := width * 52 / 100
		l.stats = rect{width, 3}
		l.table = rect{table, body - 3}
		l.summary = rect{width - table, body - 3}
	case chatScreen:
		l.rail = rect{railWidth, body}
		if width >= 100 {
			l.outline = rect{max(22, width/4), body}
		}
		l.chat = rect{width - l.rail.w - l.outline.w, body}
	default:
		list := width * 35 / 100
		l.list = rect{list, body}
		l.inspector = rect{width - list, body}
	}
	return l
}

func (m *model) layout() layout { return computeLayout(m.width, m.height, m.screen) }

// listRows is how many records the screen's record list shows; one row of
// each list panel is its title or column header.
func (m *model) listRows() int {
	l := m.layout()
	switch m.screen {
	case overviewScreen:
		return max(1, l.table.rows()-1)
	case chatScreen:
		return l.rail.rows()
	}
	return max(1, l.list.rows()-1)
}

func (m *model) inspectorRows() int {
	l := computeLayout(m.width, m.height, fieldsScreen)
	return max(1, l.inspector.rows()-1)
}

// panel draws a rounded box of exactly r, clipping body rows to fit. A title
// is set into the top border.
func panel(t *theme, r rect, focused bool, title, rtitle, body string) string {
	inner := r.innerW()
	lines := strings.Split(body, "\n")
	if len(lines) > r.rows() {
		lines = lines[:r.rows()]
	}
	for i, line := range lines {
		lines[i] = ansi.Truncate(line, inner, "")
	}
	style := lipgloss.NewStyle().Border(lipgloss.RoundedBorder()).BorderForeground(t.border(focused)).Padding(0, 1).Width(r.w)
	if title == "" && rtitle == "" {
		return style.Height(r.h).Render(strings.Join(lines, "\n"))
	}
	edge := t.fg(lipgloss.NewStyle(), faintSlot)
	head := t.fg(lipgloss.NewStyle(), subSlot)
	if focused {
		edge = t.fg(edge, accSlot)
		head = t.fg(head.Bold(true), accSlot)
	}
	title = ansi.Truncate(title, max(0, r.w-6), "…")
	rtitle = ansi.Truncate(rtitle, max(0, r.w-10-lipgloss.Width(title)), "…")
	fill := r.w - 5 - lipgloss.Width(title) - lipgloss.Width(rtitle)
	if rtitle != "" {
		fill -= 3
	}
	top := edge.Render("╭─ ") + head.Render(title) + edge.Render(" "+strings.Repeat("─", max(0, fill)))
	if rtitle != "" {
		top += " " + t.fg(lipgloss.NewStyle(), dimSlot).Render(rtitle) + edge.Render(" ─")
	}
	top += edge.Render("╮")
	rest := style.Border(lipgloss.RoundedBorder(), false, true, true, true).Height(r.h - 1).Render(strings.Join(lines, "\n"))
	return top + "\n" + rest
}
