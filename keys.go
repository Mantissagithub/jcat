package main

import (
	"fmt"
	"strings"

	tea "charm.land/bubbletea/v2"
	"charm.land/lipgloss/v2"
	"github.com/charmbracelet/x/ansi"
)

// screen is what the body shows. The zero value is the records list beside
// the fields inspector, so a bare model literal opens on today's layout.
type screen uint8

const (
	fieldsScreen screen = iota
	rawScreen
	overviewScreen
	chatScreen
	numScreens
)

// binding is one row of the key table. Dispatch, the footer, the help text
// and the header tabs all read the table. Rows earlier in a screen's list
// keep their footer hint longest when the terminal is narrow.
type binding struct {
	keys  []string
	label string
	hint  string
	help  string
	do    func(m *model) tea.Cmd
}

type screenSpec struct {
	tab      string
	bindings []binding
}

var (
	screens [numScreens]screenSpec
	global  []binding
	tabs    = []screen{overviewScreen, chatScreen, fieldsScreen, rawScreen}
)

func keys(k ...string) []string { return k }

func act(f func(m *model)) func(m *model) tea.Cmd {
	return func(m *model) tea.Cmd { f(m); return nil }
}

func goTo(s screen) func(m *model) tea.Cmd { return act(func(m *model) { m.setScreen(s) }) }

// The table is built in init because its actions reach code that reads it.
func init() {
	global = []binding{
		{keys: keys("?"), label: "?", hint: "help", help: "Show or hide this help", do: act(func(m *model) { m.help = true })},
		{keys: keys("q"), label: "q", hint: "quit", help: "Quit (also Ctrl-C)", do: act(func(m *model) { m.done = true })},
	}
	screens[overviewScreen] = screenSpec{tab: "overview", bindings: []binding{
		{keys: keys("enter"), label: "Enter", hint: "open", help: "Open the record: chat for traces, fields otherwise", do: (*model).open},
		{keys: keys("j", "down"), label: "j/k", hint: "move", help: "Select the next or previous record", do: act(func(m *model) { m.move(1) })},
		{keys: keys("k", "up"), do: act(func(m *model) { m.move(-1) })},
		{keys: keys("c"), label: "c", hint: "chat", help: "Read the record as a conversation", do: goTo(chatScreen)},
		{keys: keys("f"), label: "f", hint: "fields", help: "Inspect every field", do: goTo(fieldsScreen)},
		{keys: keys("r"), label: "r", hint: "raw", help: "Show the record as JSON", do: goTo(rawScreen)},
		{keys: keys("/"), label: "/", hint: "filter", help: "Filter records by literal text", do: func(m *model) tea.Cmd { return m.startSearch(listSearch) }},
		{keys: keys("esc"), label: "Esc", help: "Clear the record filter", do: act(func(m *model) {
			if m.leftQuery != "" {
				m.clearQuery(listFocus)
			}
		})},
		{keys: keys("pgdown"), label: "PgUp/PgDn", help: "Move a page", do: act(func(m *model) { m.move(m.listRows()) })},
		{keys: keys("pgup"), do: act(func(m *model) { m.move(-m.listRows()) })},
		{keys: keys("home"), label: "Home/End", help: "First or last record", do: act(func(m *model) { m.move(-len(m.visible)) })},
		{keys: keys("end"), do: act(func(m *model) { m.move(len(m.visible)) })},
	}}
	screens[fieldsScreen] = screenSpec{tab: "fields", bindings: inspectBindings("raw", goTo(rawScreen))}
	screens[rawScreen] = screenSpec{tab: "raw", bindings: inspectBindings("fields", goTo(fieldsScreen))}
	screens[chatScreen] = screenSpec{tab: "chat", bindings: []binding{
		{keys: keys("["), label: "[ ]", hint: "message", help: "Previous or next message", do: act(func(m *model) { m.chat.jump(-1) })},
		{keys: keys("]"), do: act(func(m *model) { m.chat.jump(1) })},
		{keys: keys("J"), label: "J/K", hint: "record", help: "Next or previous record", do: act(func(m *model) { m.move(1) })},
		{keys: keys("K"), do: act(func(m *model) { m.move(-1) })},
		{keys: keys("space"), label: "space", hint: "fold", help: "Fold or unfold the current message", do: act(func(m *model) { m.chat.toggleFold() })},
		{keys: keys("j", "down"), label: "j/k", hint: "scroll", help: "Scroll the conversation", do: act(func(m *model) { m.chat.scroll(1) })},
		{keys: keys("k", "up"), do: act(func(m *model) { m.chat.scroll(-1) })},
		{keys: keys("f"), label: "f", hint: "fields", help: "Inspect every field, at the current message", do: act((*model).fieldsAtMessage)},
		{keys: keys("r"), label: "r", hint: "raw", help: "Show the record as JSON", do: goTo(rawScreen)},
		{keys: keys("esc"), label: "Esc", hint: "back", help: "Back to the overview", do: goTo(overviewScreen)},
		{keys: keys("pgdown"), label: "PgUp/PgDn", help: "Scroll a page", do: act(func(m *model) { m.chat.scroll(m.layout().chat.rows() - 1) })},
		{keys: keys("pgup"), do: act(func(m *model) { m.chat.scroll(1 - m.layout().chat.rows()) })},
		{keys: keys("home"), label: "Home/End", help: "First or last message", do: act(func(m *model) { m.chat.cursor = chatCursor{}; m.chat.clamp() })},
		{keys: keys("end"), do: act(func(m *model) { m.chat.cursor = chatCursor{msg: len(m.chat.blocks) - 1}; m.chat.clamp() })},
	}}
}

func inspectBindings(other string, toggle func(m *model) tea.Cmd) []binding {
	return []binding{
		{keys: keys("tab"), label: "Tab", hint: "focus", help: "Switch panels", do: act(func(m *model) {
			if m.focus == listFocus {
				m.focus = inspectorFocus
			} else {
				m.focus = listFocus
			}
		})},
		{keys: keys("j", "down"), label: "j/k", hint: "move", help: "Select record or scroll inspector", do: act(func(m *model) {
			if m.focus == listFocus {
				m.move(1)
			} else {
				m.inspectorScroll++
				m.horizontal = 0
			}
		})},
		{keys: keys("k", "up"), do: act(func(m *model) {
			if m.focus == listFocus {
				m.move(-1)
			} else {
				m.inspectorScroll = max(0, m.inspectorScroll-1)
				m.horizontal = 0
			}
		})},
		{keys: keys("r"), label: "r", hint: other, help: "Toggle Fields / Raw JSON", do: toggle},
		{keys: keys("["), label: "[ ]", hint: "message", help: "Previous/next trace message in Fields", do: act(func(m *model) { m.jumpMessage(-1) })},
		{keys: keys("]"), do: act(func(m *model) { m.jumpMessage(1) })},
		{keys: keys("/"), label: "/", hint: "search", help: "Search the focused panel", do: func(m *model) tea.Cmd {
			if m.focus == listFocus {
				return m.startSearch(listSearch)
			}
			return m.startSearch(inspectorSearch)
		}},
		{keys: keys("n"), label: "n/N", hint: "match", help: "Next/previous matching inspector row", do: act(func(m *model) { m.jumpMatch(true) })},
		{keys: keys("N"), do: act(func(m *model) { m.jumpMatch(false) })},
		{keys: keys("c"), label: "c", hint: "chat", help: "Read the record as a conversation", do: goTo(chatScreen)},
		{keys: keys("f"), label: "f", help: "Inspect every field", do: goTo(fieldsScreen)},
		{keys: keys("esc"), label: "Esc", hint: "back", help: "Clear the focused search; with none, back to the overview", do: act((*model).escInspect)},
		{keys: keys("h", "left"), label: "h/l", hint: "scroll", help: "Scroll horizontally in raw mode", do: act(func(m *model) {
			if m.focus == inspectorFocus {
				m.horizontal = max(0, m.horizontal-20)
			}
		})},
		{keys: keys("l", "right"), do: act(func(m *model) {
			if m.focus == inspectorFocus {
				m.horizontal += 20
			}
		})},
		{keys: keys("pgdown"), label: "PgUp/PgDn", help: "Page the focused panel", do: act(func(m *model) {
			if m.focus == listFocus {
				m.move(m.listRows())
			} else {
				m.inspectorScroll += m.inspectorRows()
			}
		})},
		{keys: keys("pgup"), do: act(func(m *model) {
			if m.focus == listFocus {
				m.move(-m.listRows())
			} else {
				m.inspectorScroll = max(0, m.inspectorScroll-m.inspectorRows())
			}
		})},
		{keys: keys("home"), label: "Home/End", help: "First or last record or row", do: act(func(m *model) {
			if m.focus == listFocus {
				m.selected = 0
				m.horizontal = 0
				m.loadSelected()
			} else {
				m.inspectorScroll = 0
				m.horizontal = 0
			}
		})},
		{keys: keys("end"), do: act(func(m *model) {
			if m.focus == listFocus {
				m.selected = max(0, len(m.visible)-1)
				m.horizontal = 0
				m.loadSelected()
			} else {
				m.inspectorScroll = m.lastInspectorRow()
			}
		})},
	}
}

func (m *model) bindings() []binding {
	own := screens[m.screen].bindings
	return append(own[:len(own):len(own)], global...)
}

// key handles one key press outside the search prompt and returns the
// command its binding asks for.
func (m *model) key(k string) tea.Cmd {
	if k == "ctrl+c" || k == "q" {
		m.done = true
		return nil
	}
	if m.help {
		switch k {
		case "esc", "?":
			m.help = false
		case "j", "down":
			m.helpScroll++
		case "k", "up":
			m.helpScroll = max(0, m.helpScroll-1)
		case "pgdown":
			m.helpScroll += 8
		case "pgup":
			m.helpScroll = max(0, m.helpScroll-8)
		}
		return nil
	}
	var cmd tea.Cmd
	for _, b := range m.bindings() {
		if b.do != nil && contains(b.keys, k) {
			cmd = b.do(m)
			break
		}
	}
	m.clampInspector()
	m.cacheVisiblePreviews()
	return cmd
}

func contains(list []string, s string) bool {
	for _, x := range list {
		if x == s {
			return true
		}
	}
	return false
}

func (m *model) setScreen(s screen) {
	if s == m.screen {
		return
	}
	m.screen = s
	m.loadSelected()
}

// open is Enter on the overview: a trace reads best as chat; anything else,
// a parse error included, is shown in fields.
func (m *model) open() tea.Cmd {
	if len(m.sel.messages) > 0 {
		m.setScreen(chatScreen)
	} else {
		m.setScreen(fieldsScreen)
	}
	return nil
}

// escInspect clears the focused search. With nothing to clear it returns to
// the overview, but only when the session started there.
func (m *model) escInspect() {
	query := m.leftQuery
	if m.focus == inspectorFocus {
		query = m.rightQuery
	}
	if query == "" && m.home == overviewScreen {
		m.setScreen(overviewScreen)
		return
	}
	m.clearQuery(m.focus)
}

func (m *model) clearQuery(f focus) {
	if f == listFocus {
		m.leftQuery = ""
		if err := m.filter(); err != nil {
			m.cachedError = err.Error()
		}
	} else {
		m.rightQuery = ""
		m.rebuildMatches()
	}
}

// footer lists the active hints, dropping them from the right until the
// line fits.
func (m *model) footer(width int) string {
	t := m.th()
	if m.help {
		return ansi.Truncate(" Help: j/k or PgUp/PgDn scroll · q quit · Esc close", width, "")
	}
	prefix := " "
	if m.screen == fieldsScreen || m.screen == rawScreen {
		prefix = t.dim.Render(fmt.Sprintf(" %d/%d rows · %d matches │ ", len(m.visible), len(m.entries), len(m.matches)))
	}
	used := lipgloss.Width(prefix)
	if used > width {
		return ansi.Truncate(prefix, width, "")
	}
	var parts []string
	for _, b := range m.bindings() {
		if b.hint == "" {
			continue
		}
		item := t.keyHint.Render(b.label) + " " + t.dim.Render(b.hint)
		w := lipgloss.Width(item)
		if len(parts) > 0 {
			w += 3
		}
		if used+w > width {
			break
		}
		parts = append(parts, item)
		used += w
	}
	return prefix + strings.Join(parts, "   ")
}

func (m *model) helpText() string {
	var b strings.Builder
	fmt.Fprintf(&b, "KEYS · %s\n", strings.ToUpper(screens[m.screen].tab))
	for _, bind := range m.bindings() {
		if bind.help != "" {
			fmt.Fprintf(&b, "  %-15s %s\n", bind.label, bind.help)
		}
	}
	b.WriteString("\nSEARCH MANUAL\n  Case-insensitive literal substring, not regex or JSON field query.\n  Records searches full raw JSONL records. Fields searches displayed keys and values.\n  Raw JSON searches the selected pretty-printed record.\n  Enter applies; Esc cancels or clears. No-results can be cleared with Esc.")
	return b.String()
}

func (m *model) header(width int) string {
	t := m.th()
	left := t.badge.Render("jcat") + " " + t.text.Bold(true).Render(m.path) + t.dim.Render(fmt.Sprintf(" · %d records", len(m.entries)))
	if m.size > 0 {
		left += t.dim.Render(" · " + humanBytes(m.size))
	}
	right := ""
	for _, s := range tabs {
		if s == m.screen {
			right += " " + t.tabOn.Render(screens[s].tab)
		} else {
			right += " " + t.tabOff.Render(screens[s].tab)
		}
	}
	gap := width - lipgloss.Width(left) - lipgloss.Width(right)
	if gap < 1 {
		return ansi.Truncate(left, width, "")
	}
	return left + strings.Repeat(" ", gap) + right
}

func humanBytes(n int64) string {
	units := []string{"B", "KB", "MB", "GB", "TB"}
	f := float64(n)
	i := 0
	for f >= 1024 && i < len(units)-1 {
		f /= 1024
		i++
	}
	if i == 0 {
		return fmt.Sprintf("%d B", n)
	}
	return fmt.Sprintf("%.1f %s", f, units[i])
}
