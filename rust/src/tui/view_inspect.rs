use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::fields::ValueKind;
use super::{Focus, SearchTarget, State};

const PALETTE_CYAN: Color = Color::Rgb(85, 221, 240);
const PALETTE_TEXT: Color = Color::Rgb(168, 201, 204);
const PALETTE_AMBER: Color = Color::Rgb(244, 184, 96);
const PALETTE_LAVENDER: Color = Color::Rgb(199, 146, 234);
const PALETTE_SLATE: Color = Color::Rgb(112, 135, 145);
const PALETTE_BORDER: Color = Color::Rgb(66, 91, 98);
const PALETTE_SELECTION: Color = Color::Rgb(37, 66, 72);
const PALETTE_SEARCH: Color = Color::Rgb(83, 67, 42);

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

fn json_line(line: &str, query: Option<&str>, color: bool) -> Line<'static> {
    let style = Style::default().fg(Color::Gray);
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
                Style::default().fg(if line[look..].starts_with(':') {
                    Color::Cyan
                } else {
                    Color::Green
                }),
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
            spans.push(Span::styled(
                line[start..end].to_owned(),
                Style::default().fg(Color::Yellow),
            ));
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
                Style::default().fg(if matches!(word, "true" | "false" | "null") {
                    Color::Magenta
                } else {
                    Color::Gray
                }),
            ));
        } else {
            spans.push(Span::styled(ch.to_string(), style));
        }
    }
    let line_matches = q
        .as_ref()
        .is_some_and(|q| !q.is_empty() && line.to_lowercase().contains(q));
    for span in &mut spans {
        if line_matches {
            span.style = if color {
                span.style.bg(Color::DarkGray).add_modifier(Modifier::BOLD)
            } else {
                Style::default().add_modifier(Modifier::REVERSED)
            };
        } else if !color {
            span.style = Style::default();
        }
    }
    Line::from(spans)
}

pub(super) fn draw(frame: &mut ratatui::Frame, state: &mut State) {
    let area = frame.area();
    if area.width < 50 || area.height < 10 {
        frame.render_widget(
            Paragraph::new("Resize terminal to at least 50 columns × 10 rows (q quits)."),
            area,
        );
        return;
    }
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .split(area);
    let mode = if state.raw_mode {
        " RAW JSON "
    } else {
        " FIELDS "
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                format!(" jcat  {}  ", state.source),
                if state.color {
                    Style::default()
                        .fg(PALETTE_CYAN)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().add_modifier(Modifier::BOLD)
                },
            ),
            Span::styled(
                mode,
                if state.color {
                    Style::default()
                        .fg(Color::Rgb(18, 30, 34))
                        .bg(PALETTE_CYAN)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
                },
            ),
        ])),
        chunks[0],
    );
    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(35), Constraint::Percentage(65)])
        .split(chunks[1]);
    state.inspector_width = panes[1].width.saturating_sub(8) as usize;
    let list_title = if let Some(q) = &state.left_query {
        format!(
            "Records {}/{} · /{}",
            state.visible.len(),
            state.entries.len(),
            q
        )
    } else {
        format!("Records {}/{}", state.visible.len(), state.entries.len())
    };
    let list_style = if state.color {
        if state.focus == Focus::List {
            Style::default().fg(PALETTE_CYAN)
        } else {
            Style::default().fg(PALETTE_BORDER)
        }
    } else {
        Style::default()
    };
    let list_rows = panes[0].height.saturating_sub(2) as usize;
    state.list_rows = list_rows.max(1);
    state.inspector_rows = panes[1].height.saturating_sub(2) as usize;
    state.clamp_inspector();
    let list_first = state.selected.saturating_sub(list_rows.saturating_sub(1));
    let list_end = (list_first + list_rows).min(state.visible.len());
    let preview_width = panes[0].width.saturating_sub(6) as usize;
    let visible_indices = state
        .visible
        .get(list_first..list_end)
        .unwrap_or(&[])
        .to_vec();
    let items = visible_indices
        .iter()
        .map(|i| {
            let e = &state.entries[*i];
            let preview = state
                .preview_cache
                .get(i)
                .unwrap_or(&e.preview)
                .chars()
                .take(preview_width)
                .collect::<String>();
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("#{} ", i + 1),
                    if state.color {
                        Style::default().fg(PALETTE_SLATE)
                    } else {
                        Style::default()
                    },
                ),
                Span::raw(preview),
            ]))
        })
        .collect::<Vec<_>>();
    let list = List::new(items)
        .block(
            Block::default()
                .title(list_title)
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(list_style),
        )
        .highlight_style(if state.color {
            Style::default()
                .bg(PALETTE_SELECTION)
                .fg(PALETTE_TEXT)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        })
        .highlight_symbol("› ");
    let mut list_state = ListState::default();
    if !state.visible.is_empty() {
        list_state.select(Some(state.selected - list_first));
    }
    frame.render_stateful_widget(list, panes[0], &mut list_state);
    let selected = state.selected_entry().map(|i| &state.entries[i]);
    let mode = if state.raw_mode { "Raw JSON" } else { "Fields" };
    let right_title = selected
        .map(|e| {
            let message = state.current_message().map_or_else(String::new, |index| {
                format!(
                    "Message {}/{} · {} · ",
                    index + 1,
                    state.messages.len(),
                    state.messages[index].role
                )
            });
            let suffix = if state.right_query.is_some() && state.search_lines.is_empty() {
                " · no matches"
            } else if state.right_query.is_some() {
                " · matches"
            } else {
                ""
            };
            format!(
                "{}{} · record {} · source line {}{}",
                message,
                mode,
                state.selected_entry().unwrap() + 1,
                e.source_line,
                suffix
            )
        })
        .unwrap_or_else(|| format!("{mode} · no records"));
    let border = if state.color {
        if state.focus == Focus::Inspector {
            Style::default().fg(PALETTE_CYAN)
        } else {
            Style::default().fg(PALETTE_BORDER)
        }
    } else {
        Style::default()
    };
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
                .take(panes[1].height.saturating_sub(2) as usize)
                .map(|(i, item)| {
                    let mut spans = Vec::new();
                    if item.kind == ValueKind::Raw {
                        spans.push(Span::styled(
                            format!("{:>4} │ ", i + 1),
                            if state.color {
                                Style::default().fg(PALETTE_SLATE)
                            } else {
                                Style::default()
                            },
                        ));
                        let visible = slice_cells(
                            &item.value,
                            state.inspector_horizontal,
                            panes[1].width.saturating_sub(8) as usize,
                        );
                        spans.extend(
                            json_line(&visible, state.right_query.as_deref(), state.color).spans,
                        );
                    } else {
                        let padding = item
                            .label_width
                            .saturating_sub(UnicodeWidthStr::width(item.label.as_str()));
                        let plain = format!(
                            "{}{}{}  {}",
                            " ".repeat(item.depth * 2),
                            item.label,
                            " ".repeat(padding),
                            item.value
                        );
                        if state.inspector_horizontal > 0 {
                            spans.push(Span::raw(slice_cells(
                                &plain,
                                state.inspector_horizontal,
                                panes[1].width.saturating_sub(8) as usize,
                            )));
                        } else {
                            spans.push(Span::raw(" ".repeat(item.depth * 2)));
                            if !item.label.is_empty() {
                                spans.push(Span::styled(
                                    item.label.clone(),
                                    if state.color {
                                        Style::default()
                                            .fg(PALETTE_CYAN)
                                            .add_modifier(Modifier::BOLD)
                                    } else {
                                        Style::default().add_modifier(Modifier::BOLD)
                                    },
                                ));
                            }
                            if item.kind != ValueKind::Key {
                                spans.push(Span::raw(" ".repeat(padding + 2)));
                                let value_style = if state.color {
                                    match item.kind {
                                        ValueKind::Key => Style::default(),
                                        ValueKind::Section => Style::default()
                                            .fg(PALETTE_AMBER)
                                            .add_modifier(Modifier::BOLD),
                                        ValueKind::String => Style::default().fg(PALETTE_TEXT),
                                        ValueKind::Number => Style::default().fg(PALETTE_AMBER),
                                        ValueKind::Boolean => Style::default()
                                            .fg(PALETTE_LAVENDER)
                                            .add_modifier(Modifier::BOLD),
                                        ValueKind::Null => Style::default()
                                            .fg(PALETTE_SLATE)
                                            .add_modifier(Modifier::ITALIC),
                                        ValueKind::Raw => Style::default(),
                                    }
                                } else if item.kind == ValueKind::Section {
                                    Style::default().add_modifier(Modifier::BOLD)
                                } else {
                                    Style::default()
                                };
                                if state.color && !item.styled.is_empty() {
                                    spans.extend(item.styled.iter().cloned());
                                } else {
                                    spans.push(Span::styled(item.value.clone(), value_style));
                                }
                            }
                        }
                    }
                    if state
                        .search_lines
                        .iter()
                        .any(|(line_index, _)| *line_index == i)
                    {
                        for span in &mut spans {
                            span.style = if state.color {
                                span.style.bg(PALETTE_SEARCH).add_modifier(Modifier::BOLD)
                            } else {
                                Style::default().add_modifier(Modifier::REVERSED)
                            };
                        }
                    }
                    Line::from(spans)
                })
                .collect::<Vec<_>>(),
        )
    };
    frame.render_widget(
        Paragraph::new(content).block(
            Block::default()
                .title(right_title)
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border),
        ),
        panes[1],
    );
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
    frame.render_widget(
        Paragraph::new(footer).style(if state.color {
            Style::default().fg(PALETTE_CYAN)
        } else {
            Style::default()
        }),
        chunks[2],
    );
    if state.help {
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
                .block(
                    Block::default()
                        .title("Help / Search manual")
                        .borders(Borders::ALL)
                        .border_type(BorderType::Rounded)
                        .border_style(if state.color {
                            Style::default().fg(PALETTE_CYAN)
                        } else {
                            Style::default()
                        }),
                )
                .wrap(Wrap { trim: false }),
            rect,
        );
    }
}
