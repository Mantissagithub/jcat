package main

import (
	"fmt"
	"strings"
	"unicode/utf8"

	"charm.land/lipgloss/v2"
)

func (m *model) leftPanel(width, height int) string {
	inner := max(1, width-4)
	contentRows := max(1, height-2)
	rows := make([]string, 0, contentRows)
	first := max(0, m.selected-(contentRows-1))
	end := min(first+contentRows-1, len(m.visible))
	title := fmt.Sprintf("Records %d/%d", len(m.visible), len(m.entries))
	if m.leftQuery != "" {
		title += " /" + m.leftQuery
	}
	rows = append(rows, m.th().title.Render(truncateRunes(title, inner)))
	if len(m.visible) == 0 {
		rows = append(rows, "No records match this filter")
	} else {
		for _, idx := range m.visible[first:end] {
			preview := m.previews[idx]
			line := fmt.Sprintf("#%d %s", idx+1, preview)
			line = truncateRunes(line, inner)
			if idx == m.visible[m.selected] {
				line = m.th().selected.Render(padRunes(line, inner))
			}
			rows = append(rows, line)
		}
	}
	return panel(m.th(), rect{width, height}, m.focus == listFocus, "", "", strings.Join(rows, "\n"))
}
func (m *model) rightPanel(width, height int) string {
	t := m.th()
	inner := max(1, width-4)
	rows := make([]string, 0, max(1, height-2))
	idx, ok := m.selectedEntry()
	title := "Fields · no records"
	if m.screen == rawScreen {
		title = "Raw JSON · no records"
	}
	if ok {
		mode := "Fields"
		if m.screen == rawScreen {
			mode = "Raw JSON"
		}
		title = fmt.Sprintf("%s · record %d · source line %d", mode, idx+1, m.entries[idx].sourceLine)
		if message := m.currentMessage(); message >= 0 {
			title = fmt.Sprintf("Message %d/%d · %s · %s", message+1, len(m.messages), m.messages[message].role, title)
		}
		if m.rightQuery != "" {
			if len(m.matches) == 0 {
				title += " · no matches"
			} else {
				title += " · matches"
			}
		}
	}
	rows = append(rows, t.title.Render(truncateRunes(title, inner)))
	if m.cachedError != "" {
		rows = append(rows, truncateRunes(m.cachedError, inner))
	} else if len(m.cachedLines) == 0 {
		if len(m.entries) == 0 {
			rows = append(rows, "Empty file")
		} else if len(m.visible) == 0 {
			rows = append(rows, "No records match this filter")
		}
	} else {
		end := min(m.inspectorScroll+max(0, height-3), len(m.cachedLines))
		for i := m.inspectorScroll; i < end; i++ {
			item := m.cachedLines[i]
			line := item.value
			if item.kind != rawLine {
				indent := strings.Repeat(" ", item.depth*2)
				padding := max(0, item.labelWidth-lipgloss.Width(item.label))
				label := item.label
				if label != "" {
					label = t.label.Render(label)
				}
				if item.kind == keyLine {
					line = indent + label
				} else {
					value := t.value[item.kind].Render(line)
					if m.color && item.styled != "" {
						value = item.styled
					}
					line = indent + label + strings.Repeat(" ", padding) + "  " + value
				}
			} else {
				line = runeSlice(line, m.horizontal, inner-6)
				line = syntax(line, t)
			}
			prefix := ""
			if m.screen == rawScreen {
				prefix = fmt.Sprintf("%4d │ ", i+1)
			}
			styled := prefix + line
			lineMatched := false
			for _, hit := range m.matches {
				if hit.line == i {
					lineMatched = true
					break
				}
			}
			if m.rightQuery != "" && lineMatched {
				styled = t.match.Render(line)
			}
			rows = append(rows, styled)
		}
	}
	return panel(t, rect{width, height}, m.focus == inspectorFocus, "", "", strings.Join(rows, "\n"))
}
func padRunes(s string, n int) string {
	r := utf8.RuneCountInString(s)
	if r >= n {
		return s
	}
	return s + strings.Repeat(" ", n-r)
}
func runeSlice(s string, skip, take int) string {
	if skip < 0 {
		skip = 0
	}
	if take <= 0 {
		return ""
	}
	var b strings.Builder
	seen := 0
	for _, r := range s {
		if seen >= skip && seen < skip+take {
			b.WriteRune(r)
		}
		seen++
		if seen >= skip+take {
			break
		}
	}
	return b.String()
}
