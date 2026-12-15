package main

import (
	"fmt"
	"strings"

	"charm.land/lipgloss/v2"
	"github.com/charmbracelet/x/ansi"
)

// chatCursor is a position in the conversation, not a screen row, so
// resizing and folding keep the reader on the same message.
type chatCursor struct{ msg, line int }

type chatBlock struct {
	role    string
	label   string
	preview string
	body    []string
}

// chatState caches the rendered conversation for one record at one width.
// Folds and the cursor survive a resize and reset on another record.
type chatState struct {
	built  bool
	entry  int
	width  int
	theme  *theme
	blocks []chatBlock
	folds  []bool
	cursor chatCursor
}

func (m *model) syncChat(idx int) {
	c := &m.chat
	width := max(8, m.layout().chat.innerW()-2)
	if !c.built || c.entry != idx {
		c.folds = make([]bool, len(m.sel.messages))
		for i, msg := range m.sel.messages {
			c.folds[i] = msg.role == "system"
		}
		c.cursor = chatCursor{}
	} else if c.width == width && c.theme == m.th() {
		return
	}
	c.built, c.entry, c.width, c.theme = true, idx, width, m.th()
	c.blocks = buildChat(m.th(), m.sel.messages, width)
	c.clamp()
}

func buildChat(t *theme, msgs []traceMessage, width int) []chatBlock {
	blocks := make([]chatBlock, len(msgs))
	for i, msg := range msgs {
		label := strings.ToUpper(msg.role)
		if msg.name != "" {
			label += "  " + msg.name
		}
		preview := ansi.Truncate(messagePreview(msg.text), max(1, width-lipgloss.Width(label)-16), "…")
		blocks[i] = chatBlock{role: msg.role, label: label, preview: preview, body: messageBody(t, msg, width)}
	}
	return blocks
}

// messageBody renders Markdown and XML the way the fields inspector does;
// tool output reads as a code block and system prompts recede.
func messageBody(t *theme, msg traceMessage, width int) []string {
	if msg.text == "" {
		var rows []string
		for _, f := range msg.node.fields {
			if f.key != "role" && f.key != "name" {
				rows = append(rows, t.label.Render(safeText(f.key))+" "+t.sub.Render(nodePreview(f.value)))
			}
		}
		return rows
	}
	if msg.role != "tool" && msg.role != "system" {
		if rendered := renderField(msg.text); len(rendered) > 0 {
			var rows []string
			for _, row := range rendered {
				plain := ansi.Strip(row)
				segments := wrapSegments(plain, width)
				if t.pal == nil {
					for _, seg := range segments {
						rows = append(rows, seg.text)
					}
					continue
				}
				rows = append(rows, wrapStyles(row, segments)...)
			}
			return rows
		}
	}
	style := t.text
	switch msg.role {
	case "tool":
		style = t.code
	case "system":
		style = t.dim.Italic(true)
	}
	var rows []string
	for _, seg := range wrapSegments(safeText(strings.ReplaceAll(msg.text, "\t", "    ")), width) {
		text := seg.text
		if msg.role == "tool" {
			text += strings.Repeat(" ", max(0, width-lipgloss.Width(text)))
		}
		rows = append(rows, style.Render(text))
	}
	return rows
}

func (c *chatState) rowsOf(i int) int {
	if c.folds[i] {
		return 2
	}
	return 2 + len(c.blocks[i].body)
}

// clamp keeps the cursor inside the conversation; the last message may
// scroll up to the top of the pane but no further.
func (c *chatState) clamp() {
	last := len(c.blocks) - 1
	if last < 0 {
		c.cursor = chatCursor{}
		return
	}
	c.cursor.msg = max(0, min(c.cursor.msg, last))
	limit := c.rowsOf(c.cursor.msg) - 1
	if c.cursor.msg == last {
		limit = max(0, limit-1)
	}
	c.cursor.line = max(0, min(c.cursor.line, limit))
}

func (c *chatState) scroll(delta int) {
	for ; delta > 0 && len(c.blocks) > 0; delta-- {
		switch {
		case c.cursor.line+1 < c.rowsOf(c.cursor.msg):
			c.cursor.line++
		case c.cursor.msg+1 < len(c.blocks):
			c.cursor = chatCursor{c.cursor.msg + 1, 0}
		}
	}
	for ; delta < 0; delta++ {
		switch {
		case c.cursor.line > 0:
			c.cursor.line--
		case c.cursor.msg > 0:
			c.cursor.msg--
			c.cursor.line = c.rowsOf(c.cursor.msg) - 1
		}
	}
	c.clamp()
}

func (c *chatState) jump(delta int) {
	if next := c.cursor.msg + delta; next >= 0 && next < len(c.blocks) {
		c.cursor = chatCursor{next, 0}
	}
}

func (c *chatState) toggleFold() {
	if len(c.blocks) > 0 {
		c.folds[c.cursor.msg] = !c.folds[c.cursor.msg]
		c.cursor.line = 0
	}
}

// fieldsAtMessage opens fields on the message being read; anchors and chat
// blocks come from the same traceMessages, so their indexes agree.
func (m *model) fieldsAtMessage() {
	msg := m.chat.cursor.msg
	m.setScreen(fieldsScreen)
	if msg < len(m.messages) {
		m.inspectorScroll = m.messages[msg].row
		m.horizontal = 0
		m.focus = inspectorFocus
	}
}

func (m *model) chatBody(l layout) string {
	body := lipgloss.JoinHorizontal(lipgloss.Top, m.recordRail(l.rail), m.chatPane(l.chat))
	if l.outline.w > 0 {
		body = lipgloss.JoinHorizontal(lipgloss.Top, body, m.outlinePane(l.outline))
	}
	return body
}

func (m *model) recordRail(r rect) string {
	t := m.th()
	inner := r.innerW()
	first := max(0, m.selected-(r.rows()-1))
	end := min(first+r.rows(), len(m.visible))
	var rows []string
	for pos := first; pos < end; pos++ {
		idx := m.visible[pos]
		num := fmt.Sprint(idx + 1)
		if len(num) > inner-2 {
			num = "…" + num[len(num)-(inner-3):]
		}
		glyph, style := t.status(m.rowMetrics(idx).status)
		on := pos == m.selected
		numStyle := t.dim
		if on {
			numStyle = t.keyHint
		}
		rows = append(rows, t.row(on, inner, span{numStyle, padLeft(num, inner-2)}, span{t.dim, " "}, span{style, glyph}))
	}
	return panel(t, r, false, "", "", strings.Join(rows, "\n"))
}

func (m *model) chatTitles() (string, string) {
	idx, _ := m.selectedEntry()
	title, rtitle := m.previews[idx], fmt.Sprintf("line %d", m.entries[idx].sourceLine)
	if m.sel.cells[titleCol].set {
		title = m.sel.cells[titleCol].text
	}
	if m.sel.cells[idCol].set {
		rtitle = m.sel.cells[idCol].text
	}
	return title, rtitle
}

func (m *model) chatPane(r rect) string {
	t := m.th()
	if _, ok := m.selectedEntry(); !ok {
		return panel(t, r, true, "chat", "", t.dim.Render("No records match this filter"))
	}
	title, rtitle := m.chatTitles()
	c := &m.chat
	if m.sel.err != "" {
		return panel(t, r, true, title, rtitle, t.fg(lipgloss.NewStyle(), errSlot).Render(m.sel.err))
	}
	if len(c.blocks) == 0 {
		hint := t.dim.Render("no trace messages · ") + t.keyHint.Render("f") + t.dim.Render(" fields · ") + t.keyHint.Render("r") + t.dim.Render(" raw")
		return panel(t, r, true, title, rtitle, "\n"+hint)
	}
	inner := r.innerW()
	room := r.rows() - 1
	var rows []string
	for i := c.cursor.msg; i < len(c.blocks) && len(rows) < room; i++ {
		block := m.blockRows(i, inner)
		if i == c.cursor.msg {
			block = block[c.cursor.line:]
		}
		rows = append(rows, block...)
	}
	// Near the end of a conversation, fill the pane with what came before
	// rather than leave it empty below the last message.
	for i, skipped := c.cursor.msg, c.cursor.line; len(rows) < room && i >= 0; i-- {
		block := m.blockRows(i, inner)
		if i == c.cursor.msg {
			block = block[:skipped]
		}
		block = block[max(0, len(block)-(room-len(rows))):]
		rows = append(block, rows...)
	}
	return panel(t, r, true, title, rtitle, "\n"+strings.Join(rows, "\n"))
}

func (m *model) blockRows(i, width int) []string {
	t := m.th()
	c := &m.chat
	b := c.blocks[i]
	gutter := t.role(b.role).Render("┃") + " "
	on := i == c.cursor.msg
	count := fmt.Sprintf("%d/%d", i+1, len(c.blocks))
	countStyle := t.dim
	if on {
		countStyle = t.keyHint
	}
	role := t.role(b.role).Bold(true)
	head := []span{{role, b.label}}
	if c.folds[i] {
		head = []span{{t.dim, "▸ "}, {role, strings.ToUpper(b.role)}, {t.dim.Italic(true), "  " + b.preview}}
	}
	used := 0
	for _, s := range head {
		used += lipgloss.Width(s.text)
	}
	head = append(head, span{t.dim, strings.Repeat(" ", max(1, width-2-used-len(count)))}, span{countStyle, count})
	rows := []string{gutter + t.row(on, width-2, head...)}
	if !c.folds[i] {
		for _, line := range b.body {
			rows = append(rows, gutter+line)
		}
	}
	return append(rows, "")
}

func (m *model) outlinePane(r rect) string {
	t := m.th()
	inner := r.innerW()
	c := &m.chat
	rows := []string{""}
	stats := m.runStats(inner)
	room := r.rows() - len(stats) - 3
	for i, b := range c.blocks {
		if len(rows) >= room {
			rows = append(rows, t.dim.Render(fmt.Sprintf("  … %d more", len(c.blocks)-i)))
			break
		}
		msg := m.sel.messages[i]
		label := msg.role
		if msg.name != "" {
			label += "·" + msg.name
		}
		on := i == c.cursor.msg
		marker := span{t.dim, " "}
		if on {
			marker = span{t.fg(lipgloss.NewStyle(), accSlot), "▏"}
		}
		size := fmt.Sprintf("%dL", len(b.body))
		labelW := max(1, inner-6-len(size))
		rows = append(rows, t.row(on, inner, marker, span{t.role(msg.role), "┃ "}, span{t.dim, fmt.Sprintf("%-2d ", i+1)},
			span{t.role(msg.role).Bold(on), padRight(label, labelW)}, span{t.dim, size}))
	}
	if len(c.blocks) > 0 {
		rows = append(rows, "", t.faint.Render(strings.Repeat("─", inner)))
	}
	rows = append(rows, stats...)
	return panel(t, r, false, "outline", "", strings.Join(rows, "\n"))
}

func (m *model) runStats(width int) []string {
	t := m.th()
	idx, ok := m.selectedEntry()
	if !ok {
		return nil
	}
	cells := m.sel.cells
	var rows []string
	add := func(label, value string) {
		rows = append(rows, t.dim.Render(label)+padLeft(value, width-lipgloss.Width(label)))
	}
	rows = append(rows, "")
	if cells[statusCol].set {
		glyph, style := t.status(cells[statusCol].status)
		word := cells[statusCol].text
		if word == "" {
			word = map[statusKind]string{statusOK: "ok", statusError: "error", statusNone: "none"}[cells[statusCol].status]
		}
		add("status", style.Render(glyph+" "+word))
	}
	if cells[latencyCol].set {
		add("latency", t.text.Render(fmtLatency(float32(cells[latencyCol].num))))
	}
	if cells[tokensInCol].set {
		add("tokens in", t.text.Render(fmtCount(cells[tokensInCol].num)))
	}
	if cells[tokensOutCol].set {
		add("tokens out", t.text.Render(fmtCount(cells[tokensOutCol].num)))
	}
	if cells[modelCol].set {
		add("model", t.text.Render(ansi.Truncate(cells[modelCol].text, width-8, "…")))
	}
	add("line", t.text.Render(fmt.Sprint(m.entries[idx].sourceLine)))
	if len(m.sel.messages) > 0 {
		rows = append(rows, "", t.dim.Render("share by length"), roleStrip(t, roleShares(m.sel.messages), width))
	}
	return rows
}
