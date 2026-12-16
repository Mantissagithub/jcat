use crossterm::event::{KeyCode, KeyEvent};
use ratatui::text::{Line, Span};

use super::layout::{truncate, width};
use super::theme::Theme;
use super::{Focus, SearchTarget, State};

/// What the body shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Screen {
    Overview,
    Chat,
    Fields,
    Raw,
}

/// One row of the key table. Dispatch, the footer, the help text and the
/// header tabs all read the table. Rows earlier in a screen's list keep
/// their footer hint longest when the terminal is narrow.
pub(super) struct Binding {
    keys: &'static [&'static str],
    label: &'static str,
    hint: &'static str,
    help: &'static str,
    act: fn(&mut State),
}

const fn bind(
    keys: &'static [&'static str],
    label: &'static str,
    hint: &'static str,
    help: &'static str,
    act: fn(&mut State),
) -> Binding {
    Binding {
        keys,
        label,
        hint,
        help,
        act,
    }
}

/// A second key row that shares the row above's label in the help text.
const fn also(keys: &'static [&'static str], act: fn(&mut State)) -> Binding {
    bind(keys, "", "", "", act)
}

pub(super) const TABS: [Screen; 4] = [Screen::Overview, Screen::Chat, Screen::Fields, Screen::Raw];

const OVERVIEW: &[Binding] = &[
    bind(
        &["enter"],
        "Enter",
        "open",
        "Open the record: chat for traces, fields otherwise",
        |s| {
            let trace = s.sel.as_ref().is_some_and(|sel| !sel.messages.is_empty());
            s.set_screen(if trace { Screen::Chat } else { Screen::Fields })
        },
    ),
    bind(
        &["j", "down"],
        "j/k",
        "move",
        "Select the next or previous record",
        |s| s.move_selection(1),
    ),
    also(&["k", "up"], |s| s.move_selection(-1)),
    bind(
        &["c"],
        "c",
        "chat",
        "Read the record as a conversation",
        |s| s.set_screen(Screen::Chat),
    ),
    bind(&["f"], "f", "fields", "Inspect every field", |s| {
        s.set_screen(Screen::Fields)
    }),
    bind(&["r"], "r", "raw", "Show the record as JSON", |s| {
        s.set_screen(Screen::Raw)
    }),
    bind(
        &["/"],
        "/",
        "filter",
        "Filter records by literal text",
        |s| s.start_search(SearchTarget::List),
    ),
    bind(&["esc"], "Esc", "", "Clear the record filter", |s| {
        if s.left_query.is_some() {
            s.clear_query(Focus::List)
        }
    }),
    bind(&["pgdown"], "PgUp/PgDn", "", "Move a page", |s| {
        s.move_selection(s.list_rows() as isize)
    }),
    also(&["pgup"], |s| s.move_selection(-(s.list_rows() as isize))),
    bind(&["home"], "Home/End", "", "First or last record", |s| {
        s.move_to(0)
    }),
    also(&["end"], |s| s.move_to(s.visible.len().saturating_sub(1))),
];

const GLOBAL: &[Binding] = &[
    bind(&["?"], "?", "help", "Show or hide this help", |s| {
        s.help = true
    }),
    bind(&["q"], "q", "quit", "Quit (also Ctrl-C)", |s| s.done = true),
];

const CHAT: &[Binding] = &[
    bind(&["["], "[ ]", "message", "Previous or next message", |s| {
        s.chat.jump(-1)
    }),
    also(&["]"], |s| s.chat.jump(1)),
    bind(&["J"], "J/K", "record", "Next or previous record", |s| {
        s.move_selection(1)
    }),
    also(&["K"], |s| s.move_selection(-1)),
    bind(
        &["space"],
        "space",
        "fold",
        "Fold or unfold the current message",
        |s| s.chat.toggle_fold(),
    ),
    bind(
        &["j", "down"],
        "j/k",
        "scroll",
        "Scroll the conversation",
        |s| s.chat.scroll(1),
    ),
    also(&["k", "up"], |s| s.chat.scroll(-1)),
    bind(
        &["f"],
        "f",
        "fields",
        "Inspect every field, at the current message",
        State::fields_at_message,
    ),
    bind(&["r"], "r", "raw", "Show the record as JSON", |s| {
        s.set_screen(Screen::Raw)
    }),
    bind(&["esc"], "Esc", "back", "Back to the overview", |s| {
        s.set_screen(Screen::Overview)
    }),
    bind(&["pgdown"], "PgUp/PgDn", "", "Scroll a page", |s| {
        s.chat.scroll(s.chat_rows() as isize - 1)
    }),
    also(&["pgup"], |s| s.chat.scroll(1 - s.chat_rows() as isize)),
    bind(&["home"], "Home/End", "", "First or last message", |s| {
        s.chat.home()
    }),
    also(&["end"], |s| s.chat.end()),
];

const fn inspect(other: &'static str, toggle: fn(&mut State)) -> [Binding; 18] {
    [
        bind(&["tab"], "Tab", "focus", "Switch panels", |s| {
            s.focus = match s.focus {
                Focus::List => Focus::Inspector,
                Focus::Inspector => Focus::List,
            }
        }),
        bind(
            &["j", "down"],
            "j/k",
            "move",
            "Select record or scroll inspector",
            |s| match s.focus {
                Focus::List => s.move_selection(1),
                Focus::Inspector => {
                    s.inspector_scroll += 1;
                    s.inspector_horizontal = 0;
                }
            },
        ),
        also(&["k", "up"], |s| match s.focus {
            Focus::List => s.move_selection(-1),
            Focus::Inspector => {
                s.inspector_scroll = s.inspector_scroll.saturating_sub(1);
                s.inspector_horizontal = 0;
            }
        }),
        bind(&["r"], "r", other, "Toggle Fields / Raw JSON", toggle),
        bind(
            &["["],
            "[ ]",
            "message",
            "Previous/next trace message in Fields",
            |s| s.jump_message(false),
        ),
        also(&["]"], |s| s.jump_message(true)),
        bind(&["/"], "/", "search", "Search the focused panel", |s| {
            s.start_search(match s.focus {
                Focus::List => SearchTarget::List,
                Focus::Inspector => SearchTarget::Inspector,
            })
        }),
        bind(
            &["n"],
            "n/N",
            "match",
            "Next/previous matching inspector row",
            |s| s.jump_match(true),
        ),
        also(&["N"], |s| s.jump_match(false)),
        bind(
            &["c"],
            "c",
            "chat",
            "Read the record as a conversation",
            |s| s.set_screen(Screen::Chat),
        ),
        bind(&["f"], "f", "", "Inspect every field", |s| {
            s.set_screen(Screen::Fields)
        }),
        bind(
            &["esc"],
            "Esc",
            "back",
            "Clear the focused search; with none, back to the overview",
            State::esc_inspect,
        ),
        bind(
            &["h", "left"],
            "h/l",
            "scroll",
            "Scroll horizontally in either view",
            |s| {
                if s.focus == Focus::Inspector {
                    s.inspector_horizontal = s.inspector_horizontal.saturating_sub(20);
                }
            },
        ),
        also(&["l", "right"], |s| {
            if s.focus == Focus::Inspector {
                s.inspector_horizontal += 20;
            }
        }),
        bind(
            &["pgdown"],
            "PgUp/PgDn",
            "",
            "Page the focused panel",
            |s| match s.focus {
                Focus::List => s.move_selection(s.list_rows() as isize),
                Focus::Inspector => s.inspector_scroll += s.inspector_rows(),
            },
        ),
        also(&["pgup"], |s| match s.focus {
            Focus::List => s.move_selection(-(s.list_rows() as isize)),
            Focus::Inspector => {
                s.inspector_scroll = s.inspector_scroll.saturating_sub(s.inspector_rows())
            }
        }),
        bind(
            &["home"],
            "Home/End",
            "",
            "First or last record or row",
            |s| match s.focus {
                Focus::List => s.move_to(0),
                Focus::Inspector => {
                    s.inspector_scroll = 0;
                    s.inspector_horizontal = 0;
                }
            },
        ),
        also(&["end"], |s| match s.focus {
            Focus::List => s.move_to(s.visible.len().saturating_sub(1)),
            Focus::Inspector => s.inspector_scroll = s.last_inspector_row(),
        }),
    ]
}

const FIELDS: [Binding; 18] = inspect("raw", |s| s.set_screen(Screen::Raw));
const RAW: [Binding; 18] = inspect("fields", |s| s.set_screen(Screen::Fields));

impl Screen {
    pub(super) fn tab(self) -> &'static str {
        match self {
            Screen::Overview => "overview",
            Screen::Chat => "chat",
            Screen::Fields => "fields",
            Screen::Raw => "raw",
        }
    }

    fn bindings(self) -> impl Iterator<Item = &'static Binding> {
        let own: &'static [Binding] = match self {
            Screen::Overview => OVERVIEW,
            Screen::Chat => CHAT,
            Screen::Fields => &FIELDS,
            Screen::Raw => &RAW,
        };
        own.iter().chain(GLOBAL)
    }
}

/// The name a binding row uses for a key press.
pub(super) fn key_name(key: KeyEvent) -> Option<String> {
    Some(match key.code {
        KeyCode::Char(' ') => "space".into(),
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Enter => "enter".into(),
        KeyCode::Esc => "esc".into(),
        KeyCode::Tab => "tab".into(),
        KeyCode::Up => "up".into(),
        KeyCode::Down => "down".into(),
        KeyCode::Left => "left".into(),
        KeyCode::Right => "right".into(),
        KeyCode::PageUp => "pgup".into(),
        KeyCode::PageDown => "pgdown".into(),
        KeyCode::Home => "home".into(),
        KeyCode::End => "end".into(),
        _ => return None,
    })
}

impl State {
    /// Handles one key press outside the search prompt.
    pub(super) fn key(&mut self, name: &str) {
        if name == "q" {
            self.done = true;
            return;
        }
        if self.help {
            match name {
                "esc" | "?" => self.help = false,
                "j" | "down" => self.help_scroll += 1,
                "k" | "up" => self.help_scroll = self.help_scroll.saturating_sub(1),
                "pgdown" => self.help_scroll += 8,
                "pgup" => self.help_scroll = self.help_scroll.saturating_sub(8),
                _ => {}
            }
            return;
        }
        if let Some(binding) = self.screen.bindings().find(|b| b.keys.contains(&name)) {
            (binding.act)(self);
        }
        self.prepare();
    }

    /// Lists the active hints, dropping them from the right until the line
    /// fits.
    pub(super) fn footer(&self, t: Theme, w: usize) -> Line<'static> {
        if self.help {
            return Line::styled(
                truncate(" Help: j/k or PgUp/PgDn scroll · q quit · Esc close", w, ""),
                t.dim(),
            );
        }
        let prefix = match self.screen {
            Screen::Fields | Screen::Raw => format!(
                " {}/{} rows · {} matches │ ",
                self.visible.len(),
                self.entries.len(),
                self.search_lines.len()
            ),
            Screen::Overview | Screen::Chat => " ".into(),
        };
        if width(&prefix) > w {
            return Line::styled(truncate(&prefix, w, ""), t.dim());
        }
        let mut used = width(&prefix);
        let mut spans = vec![Span::styled(prefix, t.dim())];
        for b in self.screen.bindings().filter(|b| !b.hint.is_empty()) {
            let gap = if spans.len() > 1 { 3 } else { 0 };
            let item = gap + width(b.label) + 1 + width(b.hint);
            if used + item > w {
                break;
            }
            if gap > 0 {
                spans.push(Span::raw("   "));
            }
            spans.push(Span::styled(b.label, t.key_hint()));
            spans.push(Span::styled(format!(" {}", b.hint), t.dim()));
            used += item;
        }
        Line::from(spans)
    }

    pub(super) fn help_text(&self) -> String {
        let mut out = format!("KEYS · {}\n", self.screen.tab().to_uppercase());
        for b in self.screen.bindings().filter(|b| !b.help.is_empty()) {
            out += &format!("  {:<15} {}\n", b.label, b.help);
        }
        out + "\nSEARCH MANUAL\n  Case-insensitive literal substring, not regex or JSON field query.\n  Records searches full raw JSONL records. Fields searches displayed keys and values.\n  Raw JSON searches the selected pretty-printed record.\n  Enter applies; Esc cancels or clears. No-results can be cleared with Esc."
    }

    pub(super) fn header(&self, t: Theme, w: usize) -> Line<'static> {
        let mut left = vec![
            Span::styled(" jcat ", t.badge()),
            Span::raw(" "),
            Span::styled(
                self.source.clone(),
                t.text().add_modifier(ratatui::style::Modifier::BOLD),
            ),
            Span::styled(format!(" · {} records", self.entries.len()), t.dim()),
        ];
        if self.size > 0 {
            left.push(Span::styled(
                format!(" · {}", human_bytes(self.size)),
                t.dim(),
            ));
        }
        let mut right = Vec::new();
        for s in TABS {
            right.push(Span::raw(" "));
            let style = if s == self.screen { t.badge() } else { t.dim() };
            right.push(Span::styled(format!(" {} ", s.tab()), style));
        }
        let used = left
            .iter()
            .chain(&right)
            .map(|s| width(&s.content))
            .sum::<usize>();
        if used >= w {
            return Line::from(left);
        }
        left.push(Span::raw(" ".repeat(w - used)));
        left.extend(right);
        Line::from(left)
    }
}

fn human_bytes(n: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut f = n as f64;
    let mut i = 0;
    while f >= 1024.0 && i < units.len() - 1 {
        f /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{f:.1} {}", units[i])
    }
}
