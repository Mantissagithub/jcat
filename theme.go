package main

import (
	"fmt"
	"image/color"
	"strconv"
	"strings"
	"unicode/utf8"

	"charm.land/glamour/v2/ansi"
	"charm.land/glamour/v2/styles"
	"charm.land/huh/v2"
	"charm.land/lipgloss/v2"
)

// Every colour in the TUI comes from a palette slot. theme_test.go fails if
// any other TUI file names a colour or writes a colour escape.

type slot uint8

const (
	bgSlot slot = iota
	txtSlot
	subSlot
	dimSlot
	faintSlot
	accSlot
	keySlot
	asstSlot
	toolSlot
	okSlot
	errSlot
	selSlot
	codeSlot
	matchSlot
	numSlots
)

type palette [numSlots]string

var poimandres = palette{
	bgSlot: "#1b1e28", txtSlot: "#e4f0fb", subSlot: "#a6accd", dimSlot: "#767c9d",
	faintSlot: "#303340", accSlot: "#5de4c7", keySlot: "#add7ff", asstSlot: "#fcc5e9",
	toolSlot: "#fffac2", okSlot: "#5fb3a1", errSlot: "#d0679d", selSlot: "#303340",
	codeSlot: "#171922", matchSlot: "#fffac2",
}

type theme struct {
	pal *palette

	title, badge, label, selected, match lipgloss.Style
	text, dim, keyHint, tabOn, tabOff    lipgloss.Style
	sub, faint, heading, slow, code      lipgloss.Style
	value                                [rawLine + 1]lipgloss.Style
	jsonKey, jsonString, jsonNumber      lipgloss.Style
	jsonLiteral                          lipgloss.Style

	glamour   ansi.StyleConfig
	xmlMarkup string
	huh       huh.ThemeFunc
}

// renderField always renders with colorTheme: its styled output is only
// shown when colour is on, and the plain text beside it is what search uses.
var (
	colorTheme = newTheme(&poimandres)
	plainTheme = newTheme(nil)
)

func (m *model) th() *theme {
	if m.color {
		return colorTheme
	}
	return plainTheme
}

// fg and bg are the only places a style gains a colour, so a theme without a
// palette cannot emit a colour escape.
func (t *theme) fg(s lipgloss.Style, c slot) lipgloss.Style {
	if t.pal == nil {
		return s
	}
	return s.Foreground(lipgloss.Color(t.pal[c]))
}

func (t *theme) bg(s lipgloss.Style, c slot) lipgloss.Style {
	if t.pal == nil {
		return s
	}
	return s.Background(lipgloss.Color(t.pal[c]))
}

func (t *theme) color(c slot) color.Color {
	if t.pal == nil {
		return nil
	}
	return lipgloss.Color(t.pal[c])
}

func (t *theme) border(focused bool) color.Color {
	if focused {
		return t.color(accSlot)
	}
	return t.color(faintSlot)
}

// onSel puts a style on the selection highlight: a background in colour,
// reverse video without it.
func (t *theme) onSel(s lipgloss.Style) lipgloss.Style {
	if t.pal == nil {
		return s.Reverse(true)
	}
	return t.bg(s, selSlot)
}

var roleSlots = map[string]slot{"system": dimSlot, "user": keySlot, "assistant": asstSlot, "tool": toolSlot}

func (t *theme) role(role string) lipgloss.Style {
	c, ok := roleSlots[role]
	if !ok {
		c = subSlot
	}
	return t.fg(lipgloss.NewStyle(), c)
}

// roleGlyph fills role strips. Without colour each role gets its own shade.
func (t *theme) roleGlyph(role string) string {
	if t.pal != nil {
		return "█"
	}
	switch role {
	case "system":
		return "░"
	case "user":
		return "▒"
	case "assistant":
		return "▓"
	case "tool":
		return "█"
	}
	return "▪"
}

// status returns a record's status dot and its style. Without colour the
// glyph itself tells errors apart.
func (t *theme) status(k statusKind) (string, lipgloss.Style) {
	plain := lipgloss.NewStyle()
	switch {
	case k == unscanned:
		return " ", plain
	case t.pal == nil && k == statusError:
		return "✕", plain
	case t.pal == nil && k == statusNone:
		return "·", plain
	case k == statusOK:
		return "●", t.fg(plain, okSlot)
	case k == statusError:
		return "●", t.fg(plain, errSlot)
	}
	return "●", t.fg(plain, faintSlot)
}

func (t *theme) statusGlyph(k statusKind) string {
	glyph, style := t.status(k)
	return style.Render(glyph)
}

func newTheme(p *palette) *theme {
	t := &theme{pal: p}
	plain := lipgloss.NewStyle()
	bold := plain.Bold(true)
	t.title = t.fg(bold, accSlot)
	t.label = t.fg(bold, accSlot)
	t.text = t.fg(plain, txtSlot)
	t.dim = t.fg(plain, dimSlot)
	t.keyHint = t.fg(bold, txtSlot)
	t.tabOff = t.fg(plain.Padding(0, 1), dimSlot)
	t.sub = t.fg(plain, subSlot)
	t.faint = t.fg(plain, faintSlot)
	t.heading = t.fg(bold, keySlot)
	t.slow = t.fg(bold, toolSlot)
	t.code = t.bg(t.fg(plain, txtSlot), codeSlot)
	t.value[sectionLine] = t.fg(plain, keySlot)
	t.value[stringLine] = t.fg(plain, txtSlot)
	t.value[numberLine] = t.fg(plain, toolSlot)
	t.value[boolLine] = t.fg(plain, asstSlot)
	t.value[nullLine] = t.fg(plain, dimSlot)
	t.jsonKey = t.fg(plain, accSlot)
	t.jsonString = t.fg(plain, txtSlot)
	t.jsonNumber = t.fg(plain, toolSlot)
	t.jsonLiteral = t.fg(plain, asstSlot)
	if p == nil {
		t.badge = bold.Padding(0, 1).Reverse(true)
		t.tabOn = t.badge
		t.selected = bold.Reverse(true)
		t.match = plain.Reverse(true)
		t.huh = huh.ThemeBase
		return t
	}
	t.value[sectionLine] = t.value[sectionLine].Bold(true)
	t.value[boolLine] = t.value[boolLine].Bold(true)
	t.value[nullLine] = t.value[nullLine].Italic(true)
	t.badge = t.bg(t.fg(bold.Padding(0, 1), bgSlot), accSlot)
	t.tabOn = t.badge
	t.selected = t.bg(t.fg(bold, txtSlot), selSlot)
	t.match = t.bg(t.fg(bold, bgSlot), matchSlot)
	t.glamour = glamourStyle(p)
	t.xmlMarkup = sgrForeground(p[accSlot])
	t.huh = func(isDark bool) *huh.Styles {
		s := huh.ThemeBase(isDark)
		s.Focused.Base = s.Focused.Base.BorderForeground(t.color(faintSlot))
		s.Focused.Title = t.fg(s.Focused.Title, accSlot).Bold(true)
		s.Focused.Description = t.fg(s.Focused.Description, dimSlot)
		s.Focused.TextInput.Cursor = t.fg(s.Focused.TextInput.Cursor, accSlot)
		s.Focused.TextInput.Prompt = t.fg(s.Focused.TextInput.Prompt, keySlot)
		s.Focused.TextInput.Text = t.fg(s.Focused.TextInput.Text, txtSlot)
		s.Focused.TextInput.Placeholder = t.fg(s.Focused.TextInput.Placeholder, dimSlot)
		s.Blurred = s.Focused
		s.Group.Title = s.Focused.Title
		s.Group.Description = s.Focused.Description
		return s
	}
	return t
}

func glamourStyle(p *palette) ansi.StyleConfig {
	c := func(s slot) *string { v := p[s]; return &v }
	g := styles.DarkStyleConfig
	g.Document.Margin = nil
	g.Document.Color = nil
	g.Heading.Color = c(keySlot)
	g.H1.Color = c(accSlot)
	g.H1.BackgroundColor = nil
	g.H6.Color = c(dimSlot)
	for _, h := range []*ansi.StyleBlock{&g.H2, &g.H3, &g.H4, &g.H5, &g.H6} {
		h.Prefix = ""
	}
	g.HorizontalRule.Color = c(faintSlot)
	g.Link.Color = c(keySlot)
	g.LinkText.Color = c(accSlot)
	g.Image.Color = c(asstSlot)
	g.ImageText.Color = c(dimSlot)
	g.Code.Color = c(errSlot)
	g.Code.BackgroundColor = c(codeSlot)
	g.CodeBlock.Color = c(subSlot)
	g.CodeBlock.Chroma = nil
	return g
}

func sgrForeground(hex string) string {
	v, _ := strconv.ParseUint(strings.TrimPrefix(hex, "#"), 16, 32)
	return fmt.Sprintf("\x1b[38;2;%d;%d;%dm", v>>16, v>>8&0xff, v&0xff)
}

func syntax(s string, t *theme) string {
	if t.pal == nil {
		return s
	}
	var out strings.Builder
	for i := 0; i < len(s); {
		if s[i] == '"' {
			start := i
			i++
			for i < len(s) {
				if s[i] == '\\' {
					i += 2
					continue
				}
				i++
				if s[i-1] == '"' {
					break
				}
			}
			j := i
			for j < len(s) && (s[j] == ' ' || s[j] == '\t') {
				j++
			}
			style := t.jsonString
			if j < len(s) && s[j] == ':' {
				style = t.jsonKey
			}
			out.WriteString(style.Render(s[start:min(i, len(s))]))
			continue
		}
		if strings.ContainsRune("-0123456789", rune(s[i])) {
			start := i
			i++
			for i < len(s) && strings.ContainsRune("0123456789.eE+-", rune(s[i])) {
				i++
			}
			out.WriteString(t.jsonNumber.Render(s[start:i]))
			continue
		}
		if s[i] == 't' || s[i] == 'f' || s[i] == 'n' {
			n := 4
			if strings.HasPrefix(s[i:], "false") {
				n = 5
			}
			out.WriteString(t.jsonLiteral.Render(s[i:min(i+n, len(s))]))
			i += n
			continue
		}
		_, size := utf8.DecodeRuneInString(s[i:])
		if size < 1 {
			size = 1
		}
		out.WriteString(s[i : i+size])
		i += size
	}
	return out.String()
}
