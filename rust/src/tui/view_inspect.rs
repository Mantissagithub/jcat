use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Clear, List, ListItem, ListState, Paragraph, Wrap};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::fields::{DisplayLine, ValueKind};
use super::layout::{inner_w, panel, rows, truncate};
use super::theme::Theme;
use super::{Focus, SearchTarget, State};

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    Rect {
        x: area.x + area.width.saturating_sub(width) / 2,
        y: area.y + area.height.saturating_sub(height) / 2,
        width: width.min(area.width),
        height: height.min(area.height),
    }
}

fn slice_cells(text: &str, skip: usize, take: usize) -> String {
    let mut result = String::new();
    let mut cells = 0usize;
    for character in text.chars() {
        let width = UnicodeWidthChar::width(character).unwrap_or(0);
        if cells >= skip && cells < skip.saturating_add(take) {
            result.push(character);
        }
        cells += width;
        if cells >= skip.saturating_add(take) {
            break;
        }
    }
    result
}

fn json_line(line: &str, query: Option<&str>, t: Theme) -> Line<'static> {
    let style = Style::default();
    let mut spans = Vec::new();
    let mut chars = line.char_indices().peekable();
    let q = query.map(|q| q.to_lowercase());
    while let Some((start, ch)) = chars.next() {
        let mut end = start + ch.len_utf8();
        if ch == '"' {
            while let Some((i, c)) = chars.next() {
                end = i + c.len_utf8();
                if c == '\\' {
                    if let Some((j, n)) = chars.next() {
                        end = j + n.len_utf8();
                    }
                } else if c == '"' {
                    break;
                }
            }
            let mut look = end;
            while line[look..].starts_with(char::is_whitespace) {
                let c = line[look..].chars().next().unwrap();
                look += c.len_utf8();
            }
            spans.push(Span::styled(
                line[start..end].to_owned(),
                if line[look..].starts_with(':') {
                    t.json_key()
                } else {
                    t.json_string()
                },
            ));
        } else if ch.is_ascii_digit() || ch == '-' {
            while let Some((i, c)) = chars.peek().copied() {
                if c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-') {
                    chars.next();
                    end = i + c.len_utf8();
                } else {
                    break;
                }
            }
            spans.push(Span::styled(line[start..end].to_owned(), t.json_number()));
        } else if ch.is_ascii_alphabetic() {
            while let Some((i, c)) = chars.peek().copied() {
                if c.is_ascii_alphabetic() {
                    chars.next();
                    end = i + c.len_utf8();
                } else {
                    break;
                }
            }
            let word = &line[start..end];
            spans.push(Span::styled(
                word.to_owned(),
                if matches!(word, "true" | "false" | "null") {
                    t.json_literal()
                } else {
                    style
                },
            ));
        } else {
            spans.push(Span::styled(ch.to_string(), style));
        }
    }
    let line_matches = q
        .as_ref()
        .is_some_and(|q| !q.is_empty() && line.to_lowercase().contains(q));
    if line_matches {
        for span in &mut spans {
            span.style = t.matched();
        }
    }
    Line::from(spans)
}

pub(super) fn draw(frame: &mut ratatui::Frame, state: &State) {
    let t = Theme::new(state.color);
    let l = state.layout();
    if l.too_small {
        frame.render_widget(
            Paragraph::new("Resize terminal to at least 50 columns × 10 rows (q quits)."),
            frame.area(),
        );
        return;
    }
    let mode = if state.raw_mode {
        " RAW JSON "
    } else {
        " FIELDS "
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(format!(" jcat  {}  ", state.source), t.label()),
            Span::styled(mode, t.badge()),
        ])),
        l.header,
    );
    list_panel(frame, l.list, state, t);
    inspector_panel(frame, l.inspector, state, t);
    let footer = if let Some((target, prompt)) = &state.prompt {
        let scope = match target {
            SearchTarget::List => "Records",
            SearchTarget::Inspector if state.raw_mode => "Raw JSON",
            SearchTarget::Inspector => "Fields",
        };
        format!(" /{}: {}", scope, prompt)
    } else if state.help {
        " Esc close help".to_string()
    } else {
        let message_keys = if state.messages.is_empty() {
            ""
        } else {
            "[ / ] messages · "
        };
        format!(
            " {}/{} rows · {} matches · r fields/raw │ {message_keys}Tab focus · j/k move · / search · ? help · q quit",
            state.visible.len(),
            state.entries.len(),
            state
                .right_query
                .as_ref()
                .map_or(0, |_| state.search_lines.len())
        )
    };
    frame.render_widget(Paragraph::new(footer).style(t.dim()), l.footer);
    if state.help {
        let area = frame.area();
        let rect = centered(
            area,
            area.width.saturating_sub(8).min(74),
            area.height.saturating_sub(4).min(18),
        );
        frame.render_widget(Clear, rect);
        let manual = "Keys\n  Tab             Switch panels\n  j/k, ↑/↓        Select record or scroll inspector\n  PageUp/PageDown, Home/End\n  /               Search focused panel\n  Enter           Apply search; Esc cancels prompt\n  Esc             Clear active search\n  n/N             Next/previous matching row\n  [ / ]           Previous/next trace message in Fields\n  r               Toggle Fields / Raw JSON\n  h/l or ←/→    Scroll horizontally in either view\n  ?               Toggle this manual    q / Ctrl-C quit\n  Help: j/k or PgUp/PgDn scroll\n\nSearch manual\n  Records searches raw JSONL records. Fields searches displayed keys and values.\n  Raw JSON searches the selected pretty-printed record.\n  Search is case-insensitive literal text, not a regex or JSON field query.\n  Enter applies; Esc cancels or clears. No-results can be cleared with Esc.";
        frame.render_widget(
            Paragraph::new(manual)
                .scroll((state.help_scroll, 0))
                .block(panel(t, true, "Help / Search manual", "", rect.width))
                .wrap(Wrap { trim: false }),
            rect,
        );
    }
}

fn list_panel(frame: &mut ratatui::Frame, area: Rect, state: &State, t: Theme) {
    let mut title = format!("Records {}/{}", state.visible.len(), state.entries.len());
    if let Some(q) = &state.left_query {
        title += &format!(" · /{q}");
    }
    let rows = state.list_rows();
    let first = state.selected.saturating_sub(rows.saturating_sub(1));
    let end = (first + rows).min(state.visible.len());
    let preview_width = inner_w(area).saturating_sub(2);
    let items = state.visible[first..end]
        .iter()
        .map(|i| {
            let preview = state
                .preview_cache
                .get(i)
                .unwrap_or(&state.entries[*i].preview);
            ListItem::new(Line::from(vec![
                Span::styled(format!("#{} ", i + 1), t.dim()),
                Span::styled(truncate(preview, preview_width, ""), t.text()),
            ]))
        })
        .collect::<Vec<_>>();
    let list = List::new(items)
        .block(panel(t, state.focus == Focus::List, &title, "", area.width))
        .highlight_style(t.selected())
        .highlight_symbol("› ");
    let mut list_state = ListState::default();
    if !state.visible.is_empty() {
        list_state.select(Some(state.selected - first));
    }
    frame.render_stateful_widget(list, area, &mut list_state);
}

fn inspector_panel(frame: &mut ratatui::Frame, area: Rect, state: &State, t: Theme) {
    let mode = if state.raw_mode { "Raw JSON" } else { "Fields" };
    let title = state.selected_entry().map_or_else(
        || format!("{mode} · no records"),
        |index| {
            let message = state.current_message().map_or_else(String::new, |m| {
                format!(
                    "Message {}/{} · {} · ",
                    m + 1,
                    state.messages.len(),
                    state.messages[m].role
                )
            });
            let suffix = match &state.right_query {
                Some(_) if state.search_lines.is_empty() => " · no matches",
                Some(_) => " · matches",
                None => "",
            };
            format!(
                "{message}{mode} · record {} · source line {}{suffix}",
                index + 1,
                state.entries[index].source_line,
            )
        },
    );
    let inner = inner_w(area);
    let content = if let Some(error) = &state.cached_error {
        Text::from(error.clone())
    } else if state.cached_lines.is_empty() {
        Text::from(if state.entries.is_empty() {
            "Empty file"
        } else if state.visible.is_empty() {
            "No records match this filter"
        } else {
            ""
        })
    } else {
        Text::from(
            state
                .cached_lines
                .iter()
                .enumerate()
                .skip(state.inspector_scroll)
                .take(rows(area))
                .map(|(i, item)| inspector_line(state, t, i, item, inner))
                .collect::<Vec<_>>(),
        )
    };
    frame.render_widget(
        Paragraph::new(content).block(panel(
            t,
            state.focus == Focus::Inspector,
            &title,
            "",
            area.width,
        )),
        area,
    );
}

fn inspector_line(
    state: &State,
    t: Theme,
    i: usize,
    item: &DisplayLine,
    inner: usize,
) -> Line<'static> {
    let mut spans = Vec::new();
    if item.kind == ValueKind::Raw {
        spans.push(Span::styled(format!("{:>4} │ ", i + 1), t.dim()));
        let visible = slice_cells(
            &item.value,
            state.inspector_horizontal,
            inner.saturating_sub(7),
        );
        spans.extend(json_line(&visible, state.right_query.as_deref(), t).spans);
    } else {
        let padding = item
            .label_width
            .saturating_sub(UnicodeWidthStr::width(item.label.as_str()));
        if state.inspector_horizontal > 0 {
            let plain = format!(
                "{}{}{}  {}",
                " ".repeat(item.depth * 2),
                item.label,
                " ".repeat(padding),
                item.value
            );
            spans.push(Span::raw(slice_cells(
                &plain,
                state.inspector_horizontal,
                inner,
            )));
        } else {
            spans.push(Span::raw(" ".repeat(item.depth * 2)));
            if !item.label.is_empty() {
                spans.push(Span::styled(item.label.clone(), t.label()));
            }
            if item.kind != ValueKind::Key {
                spans.push(Span::raw(" ".repeat(padding + 2)));
                if t.colored() && !item.styled.is_empty() {
                    spans.extend(item.styled.iter().cloned());
                } else {
                    spans.push(Span::styled(item.value.clone(), t.value(item.kind)));
                }
            }
        }
    }
    if state.search_lines.iter().any(|(line, _)| *line == i) {
        for span in &mut spans {
            span.style = t.matched();
        }
    }
    Line::from(spans)
}
