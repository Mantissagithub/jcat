package main

import (
	"bufio"
	"bytes"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"unicode/utf8"

	tea "charm.land/bubbletea/v2"
	"charm.land/huh/v2"
	"charm.land/lipgloss/v2"
	"github.com/charmbracelet/x/ansi"
)

const previewLimit = 72
const summaryCacheLimit = 128

type entry struct {
	offset     int64
	length     int
	sourceLine int
	preview    string
}
type focus int

const (
	listFocus focus = iota
	inspectorFocus
)

type searchTarget int

const (
	listSearch searchTarget = iota
	inspectorSearch
)

type match struct{ line, column int }

type messageAnchor struct {
	row  int
	role string
}

type model struct {
	path                        string
	file                        *os.File
	entries                     []entry
	visible                     []int
	selected                    int
	focus                       focus
	leftQuery, rightQuery       string
	promptForm                  *huh.Form
	promptValue                 string
	promptTarget                searchTarget
	help                        bool
	helpScroll                  int
	width, height               int
	inspectorScroll, horizontal int
	cachedWidth                 int
	cachedRaw                   bool
	cachedEntry                 int
	cachedLines                 []displayLine
	messages                    []messageAnchor
	cachedError                 string
	matches                     []match
	matchCursor                 int
	previews                    map[int]string
	color                       bool
	done                        bool

	screen, home screen
	size         int64
	sel          selection
	chat         chatState

	schema   schema
	metrics  []metrics
	agg      aggregate
	scanNext int
}

func newModel(path string, file *os.File, entries []entry, color bool) *model {
	m := &model{path: path, file: file, entries: entries, focus: listFocus, cachedEntry: -1, previews: make(map[int]string), color: color}
	m.visible = make([]int, len(entries))
	for i := range entries {
		m.visible[i] = i
	}
	m.schema = detectSchema(file, entries)
	m.metrics = make([]metrics, len(entries))
	m.agg.done = !m.schema.scans() || len(entries) == 0
	return m
}

func indexFile(file *os.File) ([]entry, error) {
	if _, err := file.Seek(0, 0); err != nil {
		return nil, err
	}
	r := bufio.NewReader(file)
	var entries []entry
	offset := int64(0)
	lineNo := 0
	var raw []byte
	for {
		var eof bool
		var err error
		raw, eof, err = readLine(r, raw)
		if len(raw) == 0 && eof {
			break
		}
		if err != nil {
			return nil, err
		}
		lineNo++
		start := offset
		offset += int64(len(raw))
		content := bytes.TrimRight(raw, "\r\n")
		if len(bytes.TrimSpace(content)) > 0 {
			preview := safePreview(content)
			entries = append(entries, entry{start, len(raw), lineNo, preview})
		}
		if eof {
			break
		}
	}
	return entries, nil
}

func summary(raw []byte) string {
	var obj map[string]json.RawMessage
	if json.Unmarshal(raw, &obj) != nil {
		return safePreview(raw)
	}
	pick := func(keys ...string) string {
		for _, key := range keys {
			raw, ok := obj[key]
			if !ok {
				continue
			}
			var s string
			if json.Unmarshal(raw, &s) == nil {
				return s
			}
			if len(raw) > 0 && raw[0] != '{' && raw[0] != '[' {
				return string(raw)
			}
		}
		return ""
	}
	primary := pick("event", "type", "role", "name", "method")
	if primary == "" {
		return safePreview(raw)
	}
	parts := []string{primary}
	if x := pick("message", "content", "path", "service", "status", "duration_ms"); x != "" {
		parts = append(parts, x)
	}
	if x := pick("level", "severity"); x != "" {
		parts = append(parts, x)
	}
	return truncateRunes(strings.Join(parts, " · "), previewLimit)
}
func safePreview(raw []byte) string {
	var b strings.Builder
	count := 0
	for len(raw) > 0 && count < previewLimit {
		r, size := utf8.DecodeRune(raw)
		if size < 1 {
			size = 1
		}
		raw = raw[size:]
		if r < 0x20 {
			continue
		}
		b.WriteRune(r)
		count++
	}
	if len(raw) > 0 {
		b.WriteRune('…')
	}
	return b.String()
}
func truncateRunes(s string, n int) string {
	if n <= 0 {
		return ""
	}
	var b strings.Builder
	count := 0
	for _, r := range s {
		if count >= n-1 {
			b.WriteRune('…')
			return b.String()
		}
		b.WriteRune(r)
		count++
	}
	return b.String()
}
func (m *model) cacheVisiblePreviews() {
	rows := m.listRows()
	first := m.selected - (rows - 1)
	if first < 0 {
		first = 0
	}
	end := first + rows
	if end > len(m.visible) {
		end = len(m.visible)
	}
	for _, i := range m.visible[first:end] {
		_, cached := m.previews[i]
		unscanned := m.metrics != nil && m.metrics[i].status == unscanned
		if cached && !unscanned {
			continue
		}
		if len(m.previews) >= summaryCacheLimit {
			m.previews = make(map[int]string)
		}
		e := m.entries[i]
		raw := make([]byte, e.length)
		if _, err := m.file.ReadAt(raw, e.offset); err != nil {
			m.previews[i] = e.preview
			continue
		}
		raw = bytes.TrimRight(raw, "\r\n")
		cells := extract(raw, m.schema)
		if unscanned {
			m.metrics[i] = metricsOf(cells)
		}
		if cells[titleCol].set {
			m.previews[i] = truncateRunes(cells[titleCol].text, previewLimit)
		} else {
			m.previews[i] = summary(raw)
		}
	}
}

// selection is everything parsed from the selected record. The inspector,
// the overview summary and chat all derive from it, so a record is read and
// parsed once per visit.
type selection struct {
	valid    bool
	entry    int
	raw      []byte
	root     *jsonNode
	err      string
	cells    [numColumns]cell
	messages []traceMessage
}

func (m *model) readSelection(idx int) selection {
	e := m.entries[idx]
	sel := selection{valid: true, entry: idx}
	data := make([]byte, e.length)
	if _, err := m.file.ReadAt(data, e.offset); err != nil {
		sel.err = "Read error: " + err.Error()
		return sel
	}
	sel.raw = bytes.TrimRight(data, "\r\n")
	root, err := parseNode(sel.raw)
	if err != nil {
		sel.err = fmt.Sprintf("Invalid JSON at physical line %d: %v", e.sourceLine, err)
		return sel
	}
	sel.root = root
	sel.cells = extract(sel.raw, m.schema)
	sel.messages = traceMessages(root)
	return sel
}

// loadSelected brings the caches in line with the selected record, the
// screen and the terminal size. Each step is a no-op when its key matches.
func (m *model) loadSelected() {
	idx, ok := m.selectedEntry()
	if !ok {
		m.sel = selection{}
		m.cachedEntry = -1
		m.cachedLines = nil
		m.messages = nil
		m.cachedError = ""
		m.matches = nil
		return
	}
	if !m.sel.valid || m.sel.entry != idx {
		m.sel = m.readSelection(idx)
	}
	switch m.screen {
	case fieldsScreen, rawScreen:
		m.loadInspector(idx)
	case chatScreen:
		m.syncChat(idx)
	}
}

func (m *model) loadInspector(idx int) {
	width := m.layout().inspector.innerW()
	raw := m.screen == rawScreen
	if idx == m.cachedEntry && width == m.cachedWidth && raw == m.cachedRaw {
		return
	}
	message, offset := -1, 0
	if idx == m.cachedEntry && raw == m.cachedRaw {
		message = m.currentMessage()
		if message >= 0 {
			offset = m.inspectorScroll - m.messages[message].row
		}
	}
	m.cachedLines = nil
	m.cachedError = m.sel.err
	if raw && m.sel.raw != nil {
		var pretty bytes.Buffer
		if err := jsonIndent(&pretty, m.sel.raw); err != nil {
			m.cachedError = fmt.Sprintf("Invalid JSON at physical line %d: %v", m.entries[idx].sourceLine, err)
		} else {
			m.cachedError = ""
			for _, line := range strings.Split(pretty.String(), "\n") {
				m.cachedLines = append(m.cachedLines, displayLine{value: line, kind: rawLine})
			}
		}
	} else if !raw && m.sel.root != nil {
		m.cachedLines = fieldLines(m.sel.root, m.sel.messages, width)
	}
	m.cachedEntry = idx
	m.cachedWidth = width
	m.cachedRaw = raw
	m.messages = m.messages[:0]
	for row, line := range m.cachedLines {
		if line.messageRole != "" {
			m.messages = append(m.messages, messageAnchor{row: row, role: line.messageRole})
		}
	}
	m.rebuildMatches()
	if message >= 0 && message < len(m.messages) {
		end := len(m.cachedLines)
		if message+1 < len(m.messages) {
			end = m.messages[message+1].row
		}
		m.inspectorScroll = min(m.messages[message].row+offset, end-1)
		m.horizontal = 0
	}
}

func (m *model) currentMessage() int {
	for i := len(m.messages) - 1; i >= 0; i-- {
		if m.messages[i].row <= m.inspectorScroll {
			return i
		}
	}
	return -1
}

func (m *model) jumpMessage(delta int) {
	index := m.currentMessage() + delta
	if index >= 0 && index < len(m.messages) {
		m.inspectorScroll = m.messages[index].row
		m.horizontal = 0
		m.focus = inspectorFocus
	}
}
func (m *model) selectedEntry() (int, bool) {
	if m.selected < 0 || m.selected >= len(m.visible) {
		return 0, false
	}
	return m.visible[m.selected], true
}
func (m *model) filter() error {
	query := strings.ToLower(m.leftQuery)
	m.visible = m.visible[:0]
	var raw []byte
	for i, e := range m.entries {
		if query == "" {
			m.visible = append(m.visible, i)
			continue
		}
		if cap(raw) < e.length {
			raw = make([]byte, e.length)
		} else {
			raw = raw[:e.length]
		}
		if _, err := m.file.ReadAt(raw, e.offset); err != nil {
			return fmt.Errorf("search read error at physical line %d: %w", e.sourceLine, err)
		}
		if strings.Contains(strings.ToLower(string(raw)), query) {
			m.visible = append(m.visible, i)
		}
	}
	m.selected = 0
	m.inspectorScroll = 0
	m.horizontal = 0
	m.cachedEntry = -1
	m.matches = nil
	m.loadSelected()
	return nil
}
func (m *model) rebuildMatches() {
	m.matches = nil
	m.matchCursor = 0
	if m.rightQuery == "" {
		return
	}
	q := strings.ToLower(m.rightQuery)
	seen := make(map[int]bool)
	for i, line := range m.cachedLines {
		if line.kind == rawLine {
			if byte := foldedIndex(line.value, q); byte >= 0 {
				m.matches = append(m.matches, match{i, lipgloss.Width(line.value[:byte])})
			}
			continue
		}
		if seen[line.sourceID] {
			continue
		}
		seen[line.sourceID] = true
		if line.kind == keyLine {
			if keyAt := foldedIndex(line.searchText, q); keyAt >= line.start && keyAt < line.end {
				column := line.depth*2 + lipgloss.Width(line.label[:keyAt-line.start])
				m.matches = append(m.matches, match{i, column})
			}
			continue
		}
		if line.label != "" {
			if keyAt := foldedIndex(line.label, q); keyAt >= 0 {
				m.matches = append(m.matches, match{i, line.depth*2 + lipgloss.Width(line.label[:keyAt])})
				continue
			}
		}
		byte := foldedIndex(line.searchText, q)
		if byte >= 0 {
			row := i
			for j := i; j < len(m.cachedLines); j++ {
				candidate := m.cachedLines[j]
				if candidate.sourceID != line.sourceID {
					break
				}
				if candidate.start <= byte && byte < candidate.end || (byte == len(line.searchText) && candidate.end == len(line.searchText)) {
					row = j
					break
				}
			}
			segment := m.cachedLines[row]
			column := segment.depth*2 + segment.labelWidth + 2 + lipgloss.Width(line.searchText[segment.start:byte])
			if segment.label != "" {
				column = segment.depth*2 + segment.labelWidth + 2 + lipgloss.Width(line.searchText[segment.start:byte])
			}
			m.matches = append(m.matches, match{row, column})
		}
	}
	if len(m.matches) > 0 {
		m.inspectorScroll = m.matches[0].line
		m.horizontal = m.matches[0].column
	} else {
		m.inspectorScroll = 0
		m.horizontal = 0
	}
}

func (m *model) startSearch(target searchTarget) tea.Cmd {
	m.promptTarget = target
	m.promptValue = ""
	scope := "fields"
	if target == listSearch {
		scope = "records"
	} else if m.screen == rawScreen {
		scope = "raw JSON"
	}
	input := huh.NewInput().Title("Search " + scope).Description("Literal text · Enter apply · Esc cancel").Value(&m.promptValue)
	formWidth := min(72, max(20, m.width-12))
	m.promptForm = huh.NewForm(huh.NewGroup(input)).WithTheme(m.th().huh).WithWidth(formWidth).WithHeight(8)
	return m.promptForm.Init()
}

func (m *model) updateSearchForm(msg tea.Msg) tea.Cmd {
	updated, cmd := m.promptForm.Update(msg)
	if form, ok := updated.(*huh.Form); ok {
		m.promptForm = form
	}
	if m.promptForm != nil && m.promptForm.State == huh.StateCompleted {
		m.commitSearch()
	}
	return cmd
}

func (m *model) commitSearch() {
	m.promptForm = nil
	if m.promptTarget == listSearch {
		m.leftQuery = m.promptValue
		if err := m.filter(); err != nil {
			m.cachedError = err.Error()
		}
	} else {
		m.rightQuery = m.promptValue
		m.rebuildMatches()
	}
	m.promptValue = ""
}

func (m *model) jumpMatch(forward bool) {
	if len(m.matches) == 0 {
		return
	}
	if forward {
		m.matchCursor = (m.matchCursor + 1) % len(m.matches)
	} else {
		m.matchCursor = (m.matchCursor + len(m.matches) - 1) % len(m.matches)
	}
	m.inspectorScroll = m.matches[m.matchCursor].line
	m.horizontal = m.matches[m.matchCursor].column
}
func (m *model) Init() tea.Cmd {
	if m.agg.done {
		return nil
	}
	return scanCmd(m.file, m.entries, m.schema, 0)
}
func (m *model) Update(msg tea.Msg) (tea.Model, tea.Cmd) {
	switch msg := msg.(type) {
	case scanChunkMsg:
		return m, m.onScanChunk(msg)
	case tea.WindowSizeMsg:
		m.width = msg.Width
		m.height = msg.Height
		if m.promptForm != nil {
			m.promptForm.WithWidth(min(72, max(20, m.width-12))).WithHeight(8)
			cmd := m.updateSearchForm(msg)
			m.loadSelected()
			return m, cmd
		}
		m.loadSelected()
		m.clampInspector()
	case tea.KeyPressMsg:
		if msg.String() == "ctrl+c" {
			return m, tea.Quit
		}
		if m.promptForm != nil {
			if msg.String() == "esc" {
				m.promptForm = nil
				m.promptValue = ""
				return m, nil
			}
			cmd := m.updateSearchForm(msg)
			return m, cmd
		}
		cmd := m.key(msg.String())
		if m.done {
			return m, tea.Quit
		}
		return m, cmd
	default:
		if m.promptForm != nil {
			return m, m.updateSearchForm(msg)
		}
	}
	return m, nil
}
func (m *model) move(delta int) {
	if len(m.visible) == 0 {
		return
	}
	m.selected = max(0, min(len(m.visible)-1, m.selected+delta))
	m.inspectorScroll = 0
	m.horizontal = 0
	m.loadSelected()
}
func (m *model) clampInspector() {
	m.inspectorScroll = max(0, min(m.inspectorScroll, m.lastInspectorRow()))
}
func (m *model) lastInspectorRow() int {
	last := len(m.cachedLines) - m.inspectorRows()
	if len(m.messages) > 0 {
		last = max(last, m.messages[len(m.messages)-1].row)
	}
	return max(0, last)
}
func (m *model) View() tea.View {
	l := m.layout()
	if l.tooSmall {
		return tea.View{Content: "Resize terminal to at least 50 columns × 10 rows (q quits).", AltScreen: true}
	}
	m.cacheVisiblePreviews()
	t := m.th()
	var body string
	switch m.screen {
	case overviewScreen:
		body = m.overviewBody(l)
	case chatScreen:
		body = m.chatBody(l)
	default:
		body = lipgloss.JoinHorizontal(lipgloss.Top, m.leftPanel(l.list.w, l.list.h), m.rightPanel(l.inspector.w, l.inspector.h))
	}
	if m.help {
		bodyHeight := m.height - 2
		hlines := strings.Split(m.helpText(), "\n")
		from := min(m.helpScroll, len(hlines))
		to := min(from+max(1, bodyHeight-2), len(hlines))
		body = panel(t, rect{m.width - 8, bodyHeight}, true, "", "", strings.Join(hlines[from:to], "\n"))
	}
	content := m.header(l.width) + "\n" + body + "\n" + m.footer(l.width)
	if m.promptForm != nil {
		panelWidth := min(76, max(24, m.width-4))
		formView := m.promptForm.View()
		if !m.color {
			formView = ansi.Strip(formView)
		}
		box := panel(t, rect{panelWidth, lipgloss.Height(formView) + 2}, true, "", "", formView)
		content = lipgloss.Place(m.width, m.height, lipgloss.Center, lipgloss.Center, box)
	}
	// The terminal's own colours (OSC 10/11), not SGR, so they are unset
	// with colour off.
	return tea.View{Content: content, AltScreen: true, BackgroundColor: t.color(bgSlot), ForegroundColor: t.color(txtSlot)}
}
func runTUI(path string, color bool) error {
	file, err := os.Open(path)
	if err != nil {
		return fmt.Errorf("%s: %w", path, err)
	}
	entries, err := indexFile(file)
	if err != nil {
		file.Close()
		return fmt.Errorf("%s: %w", path, err)
	}
	info, err := file.Stat()
	if err != nil {
		file.Close()
		return fmt.Errorf("%s: %w", path, err)
	}
	m := newModel(filepath.Base(path), file, entries, color)
	m.size = info.Size()
	m.screen, m.home = overviewScreen, overviewScreen
	m.loadSelected()
	m.cacheVisiblePreviews()
	p := tea.NewProgram(m)
	_, err = p.Run()
	file.Close()
	return err
}
