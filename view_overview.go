package main

import (
	"fmt"
	"math"
	"strings"

	"charm.land/lipgloss/v2"
	"github.com/charmbracelet/x/ansi"
)

// span is one styled run of a row. Rows are built from spans so a selected
// row can carry its highlight under every run.
type span struct {
	style lipgloss.Style
	text  string
}

func (t *theme) row(selected bool, width int, spans ...span) string {
	var b strings.Builder
	used := 0
	for _, s := range spans {
		style := s.style
		if selected {
			style = t.onSel(style)
		}
		text := ansi.Truncate(s.text, max(0, width-used), "")
		b.WriteString(style.Render(text))
		used += lipgloss.Width(text)
	}
	if selected && used < width {
		b.WriteString(t.onSel(lipgloss.NewStyle()).Render(strings.Repeat(" ", width-used)))
	}
	return b.String()
}

func padLeft(s string, w int) string {
	return strings.Repeat(" ", max(0, w-lipgloss.Width(s))) + s
}

func padRight(s string, w int) string {
	s = ansi.Truncate(s, w, "…")
	return s + strings.Repeat(" ", max(0, w-lipgloss.Width(s)))
}

func fmtLatency(ms float32) string {
	switch {
	case ms < 1000:
		return fmt.Sprintf("%.0fms", ms)
	case ms < 600_000:
		return fmt.Sprintf("%.1fs", ms/1000)
	}
	return fmt.Sprintf("%.1fm", ms/60_000)
}

func fmtCount(n float64) string {
	switch {
	case n < 1000:
		return fmt.Sprintf("%.0f", n)
	case n < 1_000_000:
		return fmt.Sprintf("%.1fk", n/1000)
	case n < 1_000_000_000:
		return fmt.Sprintf("%.1fM", n/1_000_000)
	}
	return fmt.Sprintf("%.1fB", n/1_000_000_000)
}

func (m *model) rowMetrics(i int) metrics {
	if m.metrics == nil {
		return metrics{}
	}
	return m.metrics[i]
}

func (m *model) overviewBody(l layout) string {
	return m.statsStrip(l.stats) + "\n" + lipgloss.JoinHorizontal(lipgloss.Top, m.recordTable(l.table), m.recordSummary(l.summary))
}

func (m *model) statsStrip(r rect) string {
	t := m.th()
	a := &m.agg
	var parts []string
	if m.schema.has(statusCol) {
		part := t.statusGlyph(statusOK) + t.sub.Render(fmt.Sprintf(" %d ok   ", a.ok)) + t.statusGlyph(statusError) + t.sub.Render(fmt.Sprintf(" %d error", a.errors))
		if a.scanned > 0 {
			part += t.fg(lipgloss.NewStyle().Bold(true), errSlot).Render(fmt.Sprintf(" %d%%", a.errors*100/a.scanned))
		}
		parts = append(parts, part)
	}
	if m.schema.has(latencyCol) && a.latency.n > 0 {
		parts = append(parts, t.dim.Render("latency p50 ")+t.keyHint.Render(fmtLatency(a.latency.quantile(0.5)))+
			t.dim.Render("  p95 ")+t.slow.Render(fmtLatency(a.latency.quantile(0.95))))
	}
	if m.schema.has(tokensInCol) {
		part := t.dim.Render("tokens ") + t.keyHint.Render(fmtCount(float64(a.tokensIn))) + t.dim.Render(" in")
		if a.hasTokensOut {
			part += "  " + t.keyHint.Render(fmtCount(float64(a.tokensOut))) + t.dim.Render(" out")
		}
		parts = append(parts, part)
	}
	if model := a.topModel(); model != "" {
		parts = append(parts, t.dim.Render("model ")+t.text.Render(model))
	}
	if len(parts) == 0 {
		parts = append(parts, t.dim.Render("no status, latency or token fields found"))
	}
	title := fmt.Sprintf("%d records", len(m.entries))
	if m.leftQuery != "" {
		title = fmt.Sprintf("%d of %d records match /%s", len(m.visible), len(m.entries), m.leftQuery)
	}
	if !a.done && len(m.entries) > 0 {
		title += fmt.Sprintf(" · scanning %d%%", a.scanned*100/len(m.entries))
	}
	line := parts[0]
	for _, part := range parts[1:] {
		next := line + t.faint.Render("   │   ") + part
		if lipgloss.Width(next) > r.innerW() {
			break
		}
		line = next
	}
	return panel(t, r, false, title, "", line)
}

const barWidth = 10

// latencyBar draws frac of w cells in eighth blocks over a faint rule.
func latencyBar(t *theme, style lipgloss.Style, frac float64, w int) []span {
	eighths := int(math.Round(max(0, min(1, frac)) * float64(w*8)))
	var full strings.Builder
	cells := 0
	for ; cells < w && eighths >= 8; cells++ {
		full.WriteString("█")
		eighths -= 8
	}
	if cells < w && eighths > 0 {
		full.WriteString(string([]rune("▏▎▍▌▋▊▉")[eighths-1]))
		cells++
	}
	return []span{{style, full.String()}, {t.faint, strings.Repeat("─", w-cells)}}
}

func (m *model) recordTable(r rect) string {
	t := m.th()
	inner := r.innerW()
	numW := len(fmt.Sprint(len(m.entries)))
	latency, tokens := m.schema.has(latencyCol), m.schema.has(tokensInCol)
	right := 0
	if latency {
		right += 1 + barWidth + 8
	}
	if tokens {
		right += 8
	}
	titleW := max(4, inner-1-numW-3-right)
	header := " " + padLeft("#", numW) + "   " + padRight("task", titleW)
	if !m.schema.hasTable() {
		header = " " + padLeft("#", numW) + "   record"
	}
	if latency {
		header += " " + padRight("latency", barWidth+8)
	}
	if tokens {
		header += padLeft("tokens", 8)
	}
	rows := []string{t.dim.Render(header)}
	scale := m.agg.maxLatency
	first := max(0, m.selected-(m.listRows()-1))
	end := min(first+m.listRows(), len(m.visible))
	for _, idx := range m.visible[first:end] {
		scale = max(scale, m.rowMetrics(idx).latencyMS)
	}
	p95 := m.agg.latency.quantile(0.95)
	for pos := first; pos < end; pos++ {
		idx := m.visible[pos]
		row := m.rowMetrics(idx)
		on := pos == m.selected
		marker, num, title := span{t.dim, " "}, span{t.dim, padLeft(fmt.Sprint(idx+1), numW)}, span{t.sub, padRight(m.previews[idx], titleW)}
		if on {
			marker = span{t.fg(lipgloss.NewStyle(), accSlot), "▏"}
			num.style, title.style = t.keyHint, t.keyHint
		}
		if row.status == statusError {
			title.style = t.fg(title.style, errSlot)
		}
		glyph, glyphStyle := t.status(row.status)
		spans := []span{marker, num, {t.dim, " "}, {glyphStyle, glyph}, {t.dim, " "}, title}
		if latency {
			bar, value := []span{{t.dim, strings.Repeat(" ", barWidth)}}, ""
			if row.latencyMS >= 0 && row.status != unscanned {
				style := t.dim
				switch {
				case m.agg.latency.n >= 10 && row.latencyMS >= p95:
					style = t.slow
				case on:
					style = t.fg(lipgloss.NewStyle(), accSlot)
				}
				bar = latencyBar(t, style, float64(row.latencyMS/max(scale, 1)), barWidth)
				value = fmtLatency(row.latencyMS)
			}
			spans = append(spans, span{t.dim, " "})
			spans = append(spans, bar...)
			spans = append(spans, span{t.sub, padLeft(value, 8)})
		}
		if tokens {
			value := ""
			if row.tokensIn >= 0 && row.status != unscanned {
				value = fmtCount(float64(row.tokensIn))
			}
			spans = append(spans, span{t.sub, padLeft(value, 8)})
		}
		rows = append(rows, t.row(on, inner, spans...))
	}
	if len(m.visible) == 0 {
		rows = append(rows, t.dim.Render(" No records match this filter"))
	}
	rtitle := fmt.Sprintf("%d/%d", len(m.visible), len(m.entries))
	if m.leftQuery != "" {
		rtitle += " /" + m.leftQuery
	}
	return panel(t, r, true, "records", rtitle, strings.Join(rows, "\n"))
}

func (m *model) recordSummary(r rect) string {
	t := m.th()
	inner := r.innerW()
	idx, ok := m.selectedEntry()
	if !ok {
		return panel(t, r, false, "no record", "", "")
	}
	sel := &m.sel
	cells := sel.cells
	title := fmt.Sprintf("record %d", idx+1)
	if cells[idCol].set {
		title = cells[idCol].text
	}
	rows := []string{""}
	heading := m.previews[idx]
	if cells[titleCol].set {
		heading = cells[titleCol].text
	}
	rows = append(rows, t.keyHint.Render(heading))
	var facts []string
	if cells[statusCol].set {
		word := cells[statusCol].text
		if word == "" {
			word = map[statusKind]string{statusOK: "ok", statusError: "error"}[cells[statusCol].status]
		}
		glyph, style := t.status(cells[statusCol].status)
		facts = append(facts, style.Render(glyph+" "+word))
	}
	if cells[latencyCol].set {
		facts = append(facts, t.dim.Render(fmtLatency(float32(cells[latencyCol].num))))
	}
	if cells[tokensInCol].set {
		tok := fmtCount(cells[tokensInCol].num) + " in"
		if cells[tokensOutCol].set {
			tok += " / " + fmtCount(cells[tokensOutCol].num) + " out"
		}
		facts = append(facts, t.dim.Render(tok))
	}
	if cells[modelCol].set {
		facts = append(facts, t.dim.Render(cells[modelCol].text))
	}
	if len(facts) > 0 {
		rows = append(rows, strings.Join(facts, t.dim.Render("  ·  ")))
	}
	if cells[timeCol].set {
		rows = append(rows, t.dim.Render(cells[timeCol].text))
	}
	rows = append(rows, "")
	hints := t.keyHint.Render("f") + t.dim.Render(" all fields   ") + t.keyHint.Render("r") + t.dim.Render(" raw")
	room := r.rows() - len(rows) - 2
	switch {
	case sel.err != "":
		for _, seg := range wrapSegments(sel.err, inner) {
			rows = append(rows, t.fg(lipgloss.NewStyle(), errSlot).Render(seg.text))
		}
	case len(sel.messages) > 0:
		rows = append(rows, m.conversationPreview(inner, room)...)
		hints = t.keyHint.Render("c") + t.dim.Render(" open chat   ") + hints
	default:
		rows = append(rows, firstFields(t, sel.root, inner, room)...)
	}
	rows = append(rows, "", hints)
	return panel(t, r, false, title, fmt.Sprintf("line %d", m.entries[idx].sourceLine), strings.Join(rows, "\n"))
}

func (m *model) conversationPreview(width, room int) []string {
	t := m.th()
	msgs := m.sel.messages
	count := fmt.Sprintf("%d messages", len(msgs))
	rows := []string{t.heading.Render("conversation") + padLeft(t.dim.Render(count), width-len("conversation")),
		roleStrip(t, roleShares(msgs), width)}
	var legend []string
	seen := map[string]bool{}
	for _, msg := range msgs {
		if !seen[msg.role] {
			seen[msg.role] = true
			glyph := t.roleGlyph(msg.role)
			if t.pal != nil {
				glyph = "■"
			}
			legend = append(legend, t.role(msg.role).Render(glyph)+" "+t.dim.Render(msg.role))
		}
	}
	rows = append(rows, strings.Join(legend, "   "), "")
	room -= len(rows)
	for i, msg := range msgs {
		if room < 2 || room < 3 && i < len(msgs)-1 {
			rows = append(rows, t.dim.Render(fmt.Sprintf("  … %d more", len(msgs)-i)))
			break
		}
		gutter := t.role(msg.role).Render("┃") + " "
		label := msg.role
		if msg.name != "" {
			label += " · " + msg.name
		}
		rows = append(rows, gutter+t.dim.Render(fmt.Sprint(i+1))+" "+t.role(msg.role).Bold(true).Render(label),
			gutter+t.sub.Render(ansi.Truncate(messagePreview(msg.text), width-2, "…")))
		room -= 2
	}
	return rows
}

var markdownMarks = strings.NewReplacer("**", "", "__", "", "`", "")

// messagePreview flattens a message to one line for previews.
func messagePreview(text string) string {
	var parts []string
	for _, line := range strings.Split(markdownMarks.Replace(text), "\n") {
		line = strings.TrimSpace(strings.TrimLeft(strings.TrimSpace(line), "#>-*"))
		if line != "" {
			parts = append(parts, strings.Join(strings.Fields(safeText(line)), " "))
		}
	}
	return strings.Join(parts, " · ")
}

func roleStrip(t *theme, shares []roleShare, width int) string {
	var b strings.Builder
	used := 0
	for i, s := range shares {
		n := max(1, int(math.Round(s.share*float64(width))))
		if i == len(shares)-1 {
			n = width - used
		}
		n = max(0, min(n, width-used))
		b.WriteString(t.role(s.role).Render(strings.Repeat(t.roleGlyph(s.role), n)))
		used += n
	}
	return b.String()
}

// firstFields previews a record that is not a trace: its top-level fields,
// one row each.
func firstFields(t *theme, root *jsonNode, width, room int) []string {
	if root == nil {
		return nil
	}
	rows := []string{t.heading.Render("fields")}
	if root.kind != objectNode {
		return append(rows, t.sub.Render(ansi.Truncate(nodePreview(root), width, "…")))
	}
	labelW := 0
	for _, f := range root.fields {
		labelW = max(labelW, lipgloss.Width(safeText(f.key)))
	}
	labelW = min(labelW, width/3)
	for i, f := range root.fields {
		if len(rows) >= room {
			rows = append(rows, t.dim.Render(fmt.Sprintf("… %d more", len(root.fields)-i)))
			break
		}
		rows = append(rows, t.label.Render(padRight(safeText(f.key), labelW))+"  "+t.sub.Render(ansi.Truncate(nodePreview(f.value), max(1, width-labelW-2), "…")))
	}
	return rows
}

func nodePreview(n *jsonNode) string {
	switch n.kind {
	case objectNode:
		return fmt.Sprintf("Object · %d fields", len(n.fields))
	case arrayNode:
		return fmt.Sprintf("Array · %d items", len(n.items))
	case stringNode:
		return strings.Join(strings.Fields(safeText(n.text)), " ")
	}
	return n.text
}
