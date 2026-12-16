mod fields;
mod keys;
mod layout;
#[cfg(test)]
mod tests;
pub(crate) mod theme;
mod trace;
mod view_inspect;

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use keys::Screen;
use ratatui::layout::Rect;
use ratatui::widgets::{Clear, Paragraph};
use ratatui::{Terminal, backend::CrosstermBackend};
use unicode_width::UnicodeWidthStr;

pub(crate) use fields::safe_text;
use fields::{DisplayLine, ValueKind, display_fields, folded_index};

const PREVIEW_CHARS: usize = 72;

struct MessageAnchor {
    row: usize,
    role: String,
}

#[derive(Clone, Debug)]
struct Entry {
    offset: u64,
    len: u64,
    source_line: usize,
    preview: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Focus {
    List,
    Inspector,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum SearchTarget {
    List,
    Inspector,
}

struct State {
    file: File,
    width: u16,
    height: u16,
    entries: Vec<Entry>,
    visible: Vec<usize>,
    selected: usize,
    focus: Focus,
    left_query: Option<String>,
    right_query: Option<String>,
    prompt: Option<(SearchTarget, String)>,
    help: bool,
    help_scroll: usize,
    inspector_scroll: usize,
    inspector_horizontal: usize,
    screen: Screen,
    done: bool,
    size: u64,
    cached_raw: bool,
    cached_width: usize,
    cached_entry: Option<usize>,
    cached_lines: Vec<DisplayLine>,
    messages: Vec<MessageAnchor>,
    cached_error: Option<String>,
    search_lines: Vec<(usize, usize)>,
    search_cursor: usize,
    source: String,
    color: bool,
    preview_cache: HashMap<usize, String>,
}

fn index_file(path: &Path) -> io::Result<Vec<Entry>> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut entries = Vec::new();
    let mut offset = 0u64;
    let mut source_line = 0usize;
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        let len = reader.read_until(b'\n', &mut bytes)?;
        if len == 0 {
            break;
        }
        source_line += 1;
        let start = offset;
        offset += len as u64;
        let mut content_len = bytes.len();
        while content_len > 0 && matches!(bytes[content_len - 1], b'\n' | b'\r') {
            content_len -= 1;
        }
        let content = &bytes[..content_len];
        if content.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let preview_text = String::from_utf8_lossy(content);
        let mut preview = preview_text
            .chars()
            .take(PREVIEW_CHARS + 1)
            .collect::<String>();
        if preview.chars().count() > PREVIEW_CHARS {
            preview.pop();
            preview.push('…');
        }
        entries.push(Entry {
            offset: start,
            len: len as u64,
            source_line,
            preview,
        });
    }
    Ok(entries)
}

/// Reads one record without its line ending.
fn read_entry(mut file: &File, entry: &Entry) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(entry.offset))?;
    let mut raw = vec![0; entry.len as usize];
    file.read_exact(&mut raw)?;
    while matches!(raw.last(), Some(b'\n' | b'\r')) {
        raw.pop();
    }
    Ok(raw)
}

fn load_record(
    file: &File,
    entry: &Entry,
    raw_mode: bool,
    width: usize,
) -> io::Result<(Vec<DisplayLine>, Option<String>)> {
    let raw = read_entry(file, entry)?;
    match serde_json::from_slice::<serde_json::Value>(&raw) {
        Ok(value) if raw_mode => Ok((
            serde_json::to_string_pretty(&value)
                .unwrap_or_default()
                .lines()
                .enumerate()
                .map(|(index, line)| DisplayLine {
                    depth: 0,
                    label: String::new(),
                    label_width: 0,
                    value: line.to_owned(),
                    styled: Vec::new(),
                    kind: ValueKind::Raw,
                    search_text: Arc::from(line.to_owned()),
                    source_id: index + 1,
                    start: 0,
                    end: line.len(),
                    message_role: None,
                })
                .collect(),
            None,
        )),
        Ok(value) => Ok((display_fields(&value, width), None)),
        Err(error) => Ok((
            Vec::new(),
            Some(format!(
                "Invalid JSON at physical line {}: {error}",
                entry.source_line
            )),
        )),
    }
}

impl State {
    fn open(path: &Path, color: bool) -> io::Result<Self> {
        let entries = index_file(path)?;
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        let visible = (0..entries.len()).collect();
        Ok(Self {
            file,
            width: 80,
            height: 24,
            entries,
            visible,
            selected: 0,
            focus: Focus::List,
            left_query: None,
            right_query: None,
            prompt: None,
            help: false,
            help_scroll: 0,
            inspector_scroll: 0,
            inspector_horizontal: 0,
            screen: Screen::Fields,
            done: false,
            size,
            cached_raw: false,
            cached_width: 0,
            cached_entry: None,
            cached_lines: Vec::new(),
            messages: Vec::new(),
            cached_error: None,
            search_lines: Vec::new(),
            search_cursor: 0,
            source: path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            color,
            preview_cache: HashMap::new(),
        })
    }
    fn raw(&self) -> bool {
        self.screen == Screen::Raw
    }
    fn set_screen(&mut self, screen: Screen) {
        if screen != self.screen {
            self.screen = screen;
            self.inspector_scroll = 0;
            self.inspector_horizontal = 0;
        }
    }
    fn start_search(&mut self, target: SearchTarget) {
        self.prompt = Some((target, String::new()));
    }
    fn clear_query(&mut self, focus: Focus) {
        match focus {
            Focus::List => {
                self.left_query = None;
                self.apply_filter();
            }
            Focus::Inspector => {
                self.right_query = None;
                self.rebuild_search_lines();
            }
        }
    }
    /// A read error while filtering shows in the inspector rather than
    /// closing the viewer.
    fn apply_filter(&mut self) {
        if let Err(e) = self.filter() {
            self.cached_error = Some(format!("search read error: {e}"));
        }
    }
    fn layout(&self) -> layout::Layout {
        layout::compute_layout(self.width, self.height)
    }
    /// How many records the list shows; one row is its column header.
    fn list_rows(&self) -> usize {
        layout::rows(self.layout().list)
    }
    fn inspector_rows(&self) -> usize {
        layout::rows(self.layout().inspector)
    }
    /// Brings the caches in line with the selection, the screen and the
    /// terminal size. Each step is a no-op when its key matches.
    fn prepare(&mut self) {
        self.update_selected();
        self.cache_previews();
        self.clamp_inspector();
    }
    fn cache_previews(&mut self) {
        let rows = self.list_rows();
        let first = self.selected.saturating_sub(rows.saturating_sub(1));
        let end = (first + rows).min(self.visible.len());
        for entry_index in self.visible.get(first..end).unwrap_or(&[]).iter().copied() {
            if self.preview_cache.contains_key(&entry_index) {
                continue;
            }
            if self.preview_cache.len() >= 128 {
                self.preview_cache.clear();
            }
            let entry = &self.entries[entry_index];
            let summary = read_entry(&self.file, entry)
                .ok()
                .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
                .and_then(record_summary)
                .unwrap_or_else(|| entry.preview.clone());
            self.preview_cache.insert(entry_index, summary);
        }
    }
    fn selected_entry(&self) -> Option<usize> {
        self.visible.get(self.selected).copied()
    }
    fn clamp_inspector(&mut self) {
        self.inspector_scroll = self.inspector_scroll.min(self.last_inspector_row());
    }
    fn last_inspector_row(&self) -> usize {
        self.cached_lines
            .len()
            .saturating_sub(self.inspector_rows())
            .max(self.messages.last().map_or(0, |message| message.row))
    }
    fn current_message(&self) -> Option<usize> {
        self.messages
            .iter()
            .rposition(|message| message.row <= self.inspector_scroll)
    }
    fn jump_message(&mut self, forward: bool) {
        let index = match self.current_message() {
            Some(index) if forward => Some(index + 1),
            Some(index) => index.checked_sub(1),
            None if forward => Some(0),
            None => None,
        };
        if let Some(message) = index.and_then(|index| self.messages.get(index)) {
            self.inspector_scroll = message.row;
            self.inspector_horizontal = 0;
            self.focus = Focus::Inspector;
        }
    }
    fn filter(&mut self) -> io::Result<()> {
        let query = self.left_query.as_ref().map(|q| q.to_lowercase());
        self.visible.clear();
        for (i, entry) in self.entries.iter().enumerate() {
            let found = match &query {
                Some(q) => record_matches(&self.file, entry, q)?,
                None => true,
            };
            if found {
                self.visible.push(i);
            }
        }
        self.selected = 0;
        self.inspector_scroll = 0;
        self.inspector_horizontal = 0;
        self.cached_entry = None;
        self.search_lines.clear();
        self.clamp_inspector();
        Ok(())
    }
    fn update_selected(&mut self) {
        let width = layout::inner_w(self.layout().inspector);
        let Some(index) = self.selected_entry() else {
            self.cached_entry = None;
            self.cached_lines.clear();
            self.messages.clear();
            self.cached_error = None;
            return;
        };
        if self.cached_entry == Some(index)
            && self.cached_width == width
            && self.cached_raw == self.raw()
        {
            return;
        }
        let position = if self.cached_entry == Some(index) && self.cached_raw == self.raw() {
            self.current_message()
                .map(|message| (message, self.inspector_scroll - self.messages[message].row))
        } else {
            None
        };
        self.cached_lines.clear();
        match load_record(&self.file, &self.entries[index], self.raw(), width) {
            Ok((lines, error)) => {
                self.cached_lines = lines;
                self.cached_error = error;
            }
            Err(e) => {
                self.cached_lines.clear();
                self.cached_error = Some(format!("Read error: {e}"));
            }
        }
        self.cached_entry = Some(index);
        self.cached_width = width;
        self.cached_raw = self.raw();
        self.messages = self
            .cached_lines
            .iter()
            .enumerate()
            .filter_map(|(row, line)| {
                line.message_role.as_ref().map(|role| MessageAnchor {
                    row,
                    role: role.clone(),
                })
            })
            .collect();
        self.rebuild_search_lines();
        if let Some((index, offset)) = position
            && let Some(message) = self.messages.get(index)
        {
            let end = self
                .messages
                .get(index + 1)
                .map_or(self.cached_lines.len(), |next| next.row);
            self.inspector_scroll = (message.row + offset).min(end - 1);
            self.inspector_horizontal = 0;
        }
    }
    fn rebuild_search_lines(&mut self) {
        self.search_lines.clear();
        self.search_cursor = 0;
        if let Some(query) = self.right_query.as_ref().filter(|q| !q.is_empty()) {
            let q = query.to_lowercase();
            let mut seen = HashMap::new();
            for (i, line) in self.cached_lines.iter().enumerate() {
                if seen.contains_key(&line.source_id) {
                    continue;
                }
                seen.insert(line.source_id, ());
                if line.kind == ValueKind::Key {
                    if let Some(byte) = folded_index(&line.search_text, &q)
                        && line.start <= byte
                        && byte < line.end
                    {
                        let relative = byte - line.start;
                        let column =
                            line.depth * 2 + UnicodeWidthStr::width(&line.label[..relative]);
                        self.search_lines.push((i, column));
                    }
                    continue;
                }
                if !line.label.is_empty() && line.label.to_lowercase().contains(&q) {
                    self.search_lines.push((i, 0));
                    continue;
                }
                let Some(byte) = folded_index(&line.search_text, &q) else {
                    continue;
                };
                let row = self.cached_lines[i..]
                    .iter()
                    .enumerate()
                    .take_while(|(_, candidate)| candidate.source_id == line.source_id)
                    .find_map(|(offset, candidate)| {
                        (candidate.start <= byte && byte < candidate.end).then_some(i + offset)
                    })
                    .unwrap_or(i);
                let segment = &self.cached_lines[row];
                let start = segment.start;
                let column = segment.depth * 2
                    + segment.label_width
                    + 2
                    + UnicodeWidthStr::width(&line.search_text[start..byte]);
                self.search_lines.push((row, column));
            }
        }
        if let Some((line, column)) = self.search_lines.first() {
            self.inspector_scroll = *line;
            self.inspector_horizontal = *column;
        } else if self.right_query.is_some() {
            self.inspector_scroll = 0;
            self.inspector_horizontal = 0;
        }
    }
    fn move_selection(&mut self, delta: isize) {
        if !self.visible.is_empty() {
            self.selected =
                (self.selected as isize + delta).clamp(0, self.visible.len() as isize - 1) as usize;
            self.inspector_scroll = 0;
            self.inspector_horizontal = 0;
            self.cached_entry = None;
        }
    }
    fn move_to(&mut self, index: usize) {
        if !self.visible.is_empty() {
            self.selected = index.min(self.visible.len() - 1);
            self.inspector_scroll = 0;
            self.inspector_horizontal = 0;
            self.cached_entry = None;
        }
    }
    fn jump_match(&mut self, forward: bool) {
        if self.search_lines.is_empty() {
            return;
        }
        self.search_cursor = if forward {
            (self.search_cursor + 1) % self.search_lines.len()
        } else {
            (self.search_cursor + self.search_lines.len() - 1) % self.search_lines.len()
        };
        (self.inspector_scroll, self.inspector_horizontal) = self.search_lines[self.search_cursor];
    }
}

fn record_summary(value: serde_json::Value) -> Option<String> {
    let object = value.as_object()?;
    let value_for = |keys: &[&str]| {
        keys.iter().find_map(|key| {
            object.get(*key).and_then(|v| match v {
                serde_json::Value::String(s) => Some(s.clone()),
                serde_json::Value::Number(n) => Some(n.to_string()),
                serde_json::Value::Bool(b) => Some(b.to_string()),
                _ => None,
            })
        })
    };
    let primary = value_for(&["event", "type", "role", "name", "method"])?;
    let mut parts = vec![primary];
    if let Some(detail) = value_for(&[
        "message",
        "content",
        "path",
        "service",
        "status",
        "duration_ms",
    ]) {
        parts.push(detail);
    }
    if let Some(level) = value_for(&["level", "severity"]) {
        parts.push(level);
    }
    let joined = parts.join(" · ");
    let mut summary = joined.chars().take(PREVIEW_CHARS).collect::<String>();
    if joined.chars().count() > PREVIEW_CHARS {
        summary.pop();
        summary.push('…');
    }
    Some(summary)
}

fn record_matches(file: &File, entry: &Entry, query: &str) -> io::Result<bool> {
    let raw = read_entry(file, entry)?;
    Ok(String::from_utf8_lossy(&raw).to_lowercase().contains(query))
}

fn draw(frame: &mut ratatui::Frame, state: &State) {
    let t = theme::Theme::new(state.color);
    let l = state.layout();
    if l.too_small {
        frame.render_widget(
            Paragraph::new("Resize terminal to at least 50 columns × 10 rows (q quits)."),
            frame.area(),
        );
        return;
    }
    let w = state.width as usize;
    frame.render_widget(Paragraph::new(state.header(t, w)), l.header);
    view_inspect::draw_inspect(frame, &l, state, t);
    frame.render_widget(Paragraph::new(state.footer(t, w)), l.footer);
    if state.help {
        frame.render_widget(Clear, Rect::new(0, 1, state.width, state.height - 2));
        let body = Rect::new(0, 1, state.width.saturating_sub(8), state.height - 2);
        let text = state.help_text();
        let lines = text
            .lines()
            .skip(state.help_scroll)
            .take(layout::rows(body));
        frame.render_widget(
            Paragraph::new(lines.map(str::to_owned).collect::<Vec<_>>().join("\n"))
                .style(t.text())
                .block(layout::panel(t, true, "", "", body.width)),
            body,
        );
    }
    if let Some((target, query)) = &state.prompt {
        let scope = match target {
            SearchTarget::List => "records",
            SearchTarget::Inspector if state.raw() => "raw JSON",
            SearchTarget::Inspector => "fields",
        };
        let w = state.width.saturating_sub(4).clamp(24, 76);
        let area = Rect::new(
            state.width.saturating_sub(w) / 2,
            state.height.saturating_sub(6) / 2,
            w.min(state.width),
            6,
        );
        let lines = vec![
            ratatui::text::Line::styled(format!("Search {scope}"), t.label()),
            ratatui::text::Line::styled("Literal text · Enter apply · Esc cancel", t.dim()),
            ratatui::text::Line::raw(""),
            ratatui::text::Line::from(vec![
                ratatui::text::Span::styled(
                    "> ",
                    t.fg(ratatui::style::Style::new(), theme::Slot::Key),
                ),
                ratatui::text::Span::styled(format!("{query}▏"), t.text()),
            ]),
        ];
        frame.render_widget(Clear, area);
        frame.render_widget(
            Paragraph::new(lines).block(layout::panel(t, true, "", "", area.width)),
            area,
        );
    }
}

/// Routes a key press to the search prompt or the binding table and
/// reports whether the viewer should quit.
fn handle(state: &mut State, key: KeyEvent) -> bool {
    if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
        return true;
    }
    if let Some((target, mut prompt)) = state.prompt.take() {
        match key.code {
            KeyCode::Esc => {}
            KeyCode::Enter => match target {
                SearchTarget::List => {
                    state.left_query = (!prompt.is_empty()).then_some(prompt);
                    state.apply_filter();
                }
                SearchTarget::Inspector => {
                    state.right_query = (!prompt.is_empty()).then_some(prompt);
                    state.rebuild_search_lines();
                }
            },
            KeyCode::Backspace => {
                prompt.pop();
                state.prompt = Some((target, prompt));
            }
            KeyCode::Char(c) => {
                prompt.push(c);
                state.prompt = Some((target, prompt));
            }
            _ => state.prompt = Some((target, prompt)),
        }
        state.prepare();
        return false;
    }
    if let Some(name) = keys::key_name(key) {
        state.key(&name);
    }
    state.done
}

pub fn run(path: &Path, color: bool) -> Result<(), String> {
    let mut state = State::open(path, color).map_err(|e| format!("{}: {e}", path.display()))?;
    crossterm::terminal::enable_raw_mode().map_err(|e| e.to_string())?;
    let mut stdout = io::stdout();
    if let Err(error) = crossterm::execute!(stdout, crossterm::terminal::EnterAlternateScreen) {
        let _ = crossterm::terminal::disable_raw_mode();
        return Err(error.to_string());
    }
    if color {
        let _ = crossterm::execute!(stdout, crossterm::style::Print(theme::terminal_colors()));
    }
    let backend = CrosstermBackend::new(stdout);
    let terminal_result = Terminal::new(backend);
    let result = match terminal_result {
        Ok(mut terminal) => {
            let result = (|| -> io::Result<()> {
                loop {
                    let size = terminal.size()?;
                    (state.width, state.height) = (size.width, size.height);
                    state.prepare();
                    terminal.draw(|frame| draw(frame, &state))?;
                    if event::poll(Duration::from_millis(150))?
                        && let Event::Key(key) = event::read()?
                        && handle(&mut state, key)
                    {
                        break;
                    }
                }
                Ok(())
            })();
            drop(terminal);
            result.map_err(|e| e.to_string())
        }
        Err(error) => Err(error.to_string()),
    };
    if color {
        let _ = crossterm::execute!(
            io::stdout(),
            crossterm::style::Print(theme::RESET_TERMINAL_COLORS)
        );
    }
    let screen_restore = crossterm::execute!(
        io::stdout(),
        crossterm::terminal::LeaveAlternateScreen,
        crossterm::cursor::Show
    )
    .map_err(|e| e.to_string());
    let raw_restore = crossterm::terminal::disable_raw_mode().map_err(|e| e.to_string());
    result.and(screen_restore).and(raw_restore)
}
