use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::columns::{Column, Status};
use super::fields::{safe_text, wrap_segments, wrap_styled};
use super::keys::Screen;
use super::layout::{Layout, inner_w, pad_left, pad_right, panel, row, rows, truncate, width};
use super::theme::Theme;
use super::trace::TraceMessage;
use super::view_overview::{fmt_count, fmt_latency, message_preview, role_strip};
use super::{Focus, State};

/// A position in the conversation, not a screen row, so resizing and folding
/// keep the reader on the same message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ChatCursor {
    pub(super) msg: usize,
    pub(super) line: usize,
}

struct ChatBlock {
    role: String,
    label: String,
    preview: String,
    body: Vec<Line<'static>>,
}

/// The rendered conversation for one record at one width. Folds and the
/// cursor survive a resize and reset on another record.
#[derive(Default)]
pub(super) struct ChatState {
    built: Option<(usize, usize, bool)>,
    blocks: Vec<ChatBlock>,
    folds: Vec<bool>,
    pub(super) cursor: ChatCursor,
}

impl ChatState {
    fn rows_of(&self, i: usize) -> usize {
        if self.folds[i] {
            2
        } else {
            2 + self.blocks[i].body.len()
        }
    }

    /// Keeps the cursor inside the conversation; the last message may scroll
    /// up to the top of the pane but no further.
    fn clamp(&mut self) {
        let Some(last) = self.blocks.len().checked_sub(1) else {
            self.cursor = ChatCursor::default();
            return;
        };
        self.cursor.msg = self.cursor.msg.min(last);
        let mut limit = self.rows_of(self.cursor.msg) - 1;
        if self.cursor.msg == last {
            limit = limit.saturating_sub(1);
        }
        self.cursor.line = self.cursor.line.min(limit);
    }

    pub(super) fn scroll(&mut self, delta: isize) {
        for _ in 0..delta.max(0) {
            if self.blocks.is_empty() {
                break;
            }
            if self.cursor.line + 1 < self.rows_of(self.cursor.msg) {
                self.cursor.line += 1;
            } else if self.cursor.msg + 1 < self.blocks.len() {
                self.cursor = ChatCursor {
                    msg: self.cursor.msg + 1,
                    line: 0,
                };
            }
        }
        for _ in 0..(-delta).max(0) {
            if self.cursor.line > 0 {
                self.cursor.line -= 1;
            } else if self.cursor.msg > 0 {
                self.cursor.msg -= 1;
                self.cursor.line = self.rows_of(self.cursor.msg) - 1;
            }
        }
        self.clamp();
    }

    pub(super) fn jump(&mut self, delta: isize) {
        let next = self.cursor.msg as isize + delta;
        if (0..self.blocks.len() as isize).contains(&next) {
            self.cursor = ChatCursor {
                msg: next as usize,
                line: 0,
            };
        }
    }

    pub(super) fn toggle_fold(&mut self) {
        if let Some(fold) = self.folds.get_mut(self.cursor.msg) {
            *fold = !*fold;
            self.cursor.line = 0;
        }
    }

    pub(super) fn home(&mut self) {
        self.cursor = ChatCursor::default();
        self.clamp();
    }

    pub(super) fn end(&mut self) {
        self.cursor = ChatCursor {
            msg: self.blocks.len().saturating_sub(1),
            line: 0,
        };
        self.clamp();
    }
}

impl State {
    pub(super) fn chat_rows(&self) -> usize {
        rows(self.layout().chat)
    }

    pub(super) fn sync_chat(&mut self, idx: usize) {
        let width = inner_w(self.layout().chat).saturating_sub(2).max(8);
        let t = Theme::new(self.color);
        let msgs = self.sel.as_ref().map_or(&[][..], |s| &s.messages);
        let c = &mut self.chat;
        let key = (idx, width, t.colored());
        if c.built == Some(key) {
            return;
        }
        if c.built.is_none_or(|(entry, _, _)| entry != idx) {
            c.folds = msgs.iter().map(|m| m.role == "system").collect();
            c.cursor = ChatCursor::default();
        }
        c.blocks = build_chat(t, msgs, width);
        c.built = Some(key);
        c.clamp();
    }

    /// Opens fields on the message being read; anchors and chat blocks come
    /// from the same trace walk, so their indexes agree.
    pub(super) fn fields_at_message(&mut self) {
        let msg = self.chat.cursor.msg;
        self.set_screen(Screen::Fields);
        self.update_selected();
        if let Some(anchor) = self.messages.get(msg) {
            self.inspector_scroll = anchor.row;
            self.inspector_horizontal = 0;
            self.focus = Focus::Inspector;
        }
    }
}

fn build_chat(t: Theme, msgs: &[TraceMessage], w: usize) -> Vec<ChatBlock> {
    msgs.iter()
        .map(|msg| {
            let mut label = msg.role.to_uppercase();
            if !msg.name.is_empty() {
                label += &format!("  {}", msg.name);
            }
            let preview = truncate(
                &message_preview(&msg.text),
                w.saturating_sub(width(&label) + 16).max(1),
                "…",
            );
            ChatBlock {
                role: msg.role.clone(),
                label,
                preview,
                body: message_body(t, msg, w),
            }
        })
        .collect()
}

/// Renders Markdown and XML the way the fields inspector does; tool output
/// reads as a code block and system prompts recede.
fn message_body(t: Theme, msg: &TraceMessage, w: usize) -> Vec<Line<'static>> {
    if msg.text.is_empty() {
        return msg
            .fields
            .iter()
            .map(|(key, preview)| {
                Line::from(vec![
                    Span::styled(key.clone(), t.label()),
                    Span::styled(format!(" {preview}"), t.sub()),
                ])
            })
            .collect();
    }
    if msg.role != "tool"
        && msg.role != "system"
        && let Some(rendered) = crate::documents::render_field(&msg.text)
    {
        let mut out = Vec::new();
        for line in rendered.lines {
            let plain = line.to_string();
            for (text, _, _, styled) in wrap_styled(&plain, line, w) {
                out.push(if t.colored() {
                    Line::from(styled)
                } else {
                    Line::raw(text)
                });
            }
        }
        return out;
    }
    let style = match msg.role.as_str() {
        "tool" => t.code(),
        "system" => t.dim().add_modifier(Modifier::ITALIC),
        _ => t.text(),
    };
    let text = safe_text(&msg.text.replace('\t', "    "));
    wrap_segments(&text, w)
        .into_iter()
        .map(|(seg, _, _)| {
            let seg = if msg.role == "tool" {
                pad_right(&seg, w.max(width(&seg)))
            } else {
                seg
            };
            Line::styled(seg, style)
        })
        .collect()
}

pub(super) fn draw_chat(frame: &mut ratatui::Frame, l: &Layout, state: &State, t: Theme) {
    record_rail(frame, l.rail, state, t);
    chat_pane(frame, l.chat, state, t);
    if l.outline.width > 0 {
        outline_pane(frame, l.outline, state, t);
    }
}

fn record_rail(frame: &mut ratatui::Frame, area: Rect, state: &State, t: Theme) {
    let inner = inner_w(area);
    let n = rows(area);
    let first = state.selected.saturating_sub(n - 1);
    let end = (first + n).min(state.visible.len());
    let lines = (first..end)
        .map(|pos| {
            let idx = state.visible[pos];
            let mut num = (idx + 1).to_string();
            if num.len() > inner.saturating_sub(2) {
                num = format!("…{}", &num[num.len() - inner.saturating_sub(3)..]);
            }
            let (glyph, style) = t.status(state.metrics[idx].status);
            let on = pos == state.selected;
            let num_style = if on { t.key_hint() } else { t.dim() };
            row(
                t,
                on,
                inner,
                vec![
                    (num_style, pad_left(&num, inner.saturating_sub(2))),
                    (t.dim(), " ".into()),
                    (style, glyph.into()),
                ],
            )
        })
        .collect::<Vec<_>>();
    frame.render_widget(
        Paragraph::new(lines).block(panel(t, false, "", "", area.width)),
        area,
    );
}

fn chat_titles(state: &State, idx: usize) -> (String, String) {
    let cells = state.sel.as_ref().map(|s| &s.cells);
    let title = cells
        .and_then(|c| c.get(Column::Title))
        .map_or_else(|| state.preview(idx).to_owned(), |c| c.text.clone());
    let rtitle = cells.and_then(|c| c.get(Column::Id)).map_or_else(
        || format!("line {}", state.entries[idx].source_line),
        |c| c.text.clone(),
    );
    (title, rtitle)
}

fn chat_pane(frame: &mut ratatui::Frame, area: Rect, state: &State, t: Theme) {
    let (Some(idx), Some(sel)) = (state.selected_entry(), &state.sel) else {
        frame.render_widget(
            Paragraph::new(Line::styled("No records match this filter", t.dim()))
                .block(panel(t, true, "chat", "", area.width)),
            area,
        );
        return;
    };
    let (title, rtitle) = chat_titles(state, idx);
    let block = panel(t, true, &title, &rtitle, area.width);
    let c = &state.chat;
    let lines = if let Some(err) = &sel.err {
        vec![Line::styled(err.clone(), t.error())]
    } else if c.blocks.is_empty() {
        vec![
            Line::raw(""),
            Line::from(vec![
                Span::styled("no trace messages · ", t.dim()),
                Span::styled("f", t.key_hint()),
                Span::styled(" fields · ", t.dim()),
                Span::styled("r", t.key_hint()),
                Span::styled(" raw", t.dim()),
            ]),
        ]
    } else {
        let inner = inner_w(area);
        let room = rows(area) - 1;
        let mut lines = Vec::new();
        for i in c.cursor.msg..c.blocks.len() {
            if lines.len() >= room {
                break;
            }
            let mut block = block_rows(state, t, i, inner);
            if i == c.cursor.msg {
                block.drain(..c.cursor.line);
            }
            lines.extend(block);
        }
        // near the end of a conversation, fill the pane with what came before
        // rather than leave it empty below the last message
        let mut before = Vec::new();
        for i in (0..=c.cursor.msg).rev() {
            if lines.len() + before.len() >= room {
                break;
            }
            let mut block = block_rows(state, t, i, inner);
            if i == c.cursor.msg {
                block.truncate(c.cursor.line);
            }
            let take = (room - lines.len() - before.len()).min(block.len());
            let mut kept = block.split_off(block.len() - take);
            kept.append(&mut before);
            before = kept;
        }
        before.append(&mut lines);
        before.insert(0, Line::raw(""));
        before
    };
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn block_rows(state: &State, t: Theme, i: usize, w: usize) -> Vec<Line<'static>> {
    let c = &state.chat;
    let b = &c.blocks[i];
    let gutter = || Span::styled("┃ ", t.role(&b.role));
    let on = i == c.cursor.msg;
    let count = format!("{}/{}", i + 1, c.blocks.len());
    let count_style = if on { t.key_hint() } else { t.dim() };
    let role = t.role(&b.role).add_modifier(Modifier::BOLD);
    let mut head = if c.folds[i] {
        vec![
            (t.dim(), "▸ ".to_owned()),
            (role, b.role.to_uppercase()),
            (
                t.dim().add_modifier(Modifier::ITALIC),
                format!("  {}", b.preview),
            ),
        ]
    } else {
        vec![(role, b.label.clone())]
    };
    let used: usize = head.iter().map(|(_, s)| width(s)).sum();
    let fill = w.saturating_sub(2 + used + count.len()).max(1);
    head.push((t.dim(), " ".repeat(fill)));
    head.push((count_style, count));
    let mut head_line = row(t, on, w.saturating_sub(2), head);
    head_line.spans.insert(0, gutter());
    let mut out = vec![head_line];
    if !c.folds[i] {
        for line in &b.body {
            let mut line = line.clone();
            line.spans.insert(0, gutter());
            out.push(line);
        }
    }
    out.push(Line::raw(""));
    out
}

fn outline_pane(frame: &mut ratatui::Frame, area: Rect, state: &State, t: Theme) {
    let inner = inner_w(area);
    let c = &state.chat;
    let msgs = state.sel.as_ref().map_or(&[][..], |s| &s.messages);
    let stats = run_stats(state, t, inner);
    let room = rows(area).saturating_sub(stats.len() + 3);
    let mut lines = vec![Line::raw("")];
    for (i, (b, msg)) in c.blocks.iter().zip(msgs).enumerate() {
        if lines.len() >= room {
            lines.push(Line::styled(
                format!("  … {} more", c.blocks.len() - i),
                t.dim(),
            ));
            break;
        }
        let mut label = msg.role.clone();
        if !msg.name.is_empty() {
            label += &format!("·{}", msg.name);
        }
        let on = i == c.cursor.msg;
        let marker = if on {
            (t.accent(), "▏")
        } else {
            (t.dim(), " ")
        };
        let size = format!("{}L", b.body.len());
        let label_w = inner.saturating_sub(6 + size.len()).max(1);
        let label_style = if on {
            t.role(&msg.role).add_modifier(Modifier::BOLD)
        } else {
            t.role(&msg.role)
        };
        lines.push(row(
            t,
            on,
            inner,
            vec![
                (marker.0, marker.1.into()),
                (t.role(&msg.role), "┃ ".into()),
                (t.dim(), format!("{:<2} ", i + 1)),
                (label_style, pad_right(&label, label_w)),
                (t.dim(), size),
            ],
        ));
    }
    if !c.blocks.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::styled("─".repeat(inner), t.faint()));
    }
    lines.extend(stats);
    frame.render_widget(
        Paragraph::new(lines).block(panel(t, false, "outline", "", area.width)),
        area,
    );
}

fn run_stats(state: &State, t: Theme, w: usize) -> Vec<Line<'static>> {
    let (Some(idx), Some(sel)) = (state.selected_entry(), &state.sel) else {
        return Vec::new();
    };
    let cells = &sel.cells;
    let mut lines = vec![Line::raw("")];
    let mut add = |label: &str, value: String, style: Style| {
        lines.push(Line::from(vec![
            Span::styled(label.to_owned(), t.dim()),
            Span::styled(pad_left(&value, w.saturating_sub(width(label))), style),
        ]));
    };
    if let Some(c) = cells.get(Column::Status) {
        let (glyph, style) = t.status(c.status);
        let word = match (c.text.as_str(), c.status) {
            ("", Status::Ok) => "ok",
            ("", Status::Error) => "error",
            ("", _) => "none",
            (text, _) => text,
        };
        add("status", format!("{glyph} {word}"), style);
    }
    if let Some(c) = cells.get(Column::Latency) {
        add("latency", fmt_latency(c.num as f32), t.text());
    }
    if let Some(c) = cells.get(Column::TokensIn) {
        add("tokens in", fmt_count(c.num), t.text());
    }
    if let Some(c) = cells.get(Column::TokensOut) {
        add("tokens out", fmt_count(c.num), t.text());
    }
    if let Some(c) = cells.get(Column::Model) {
        add(
            "model",
            truncate(&c.text, w.saturating_sub(8), "…"),
            t.text(),
        );
    }
    add("line", state.entries[idx].source_line.to_string(), t.text());
    if !sel.messages.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::styled("share by length", t.dim()));
        lines.push(role_strip(t, &sel.messages, w));
    }
    lines
}
