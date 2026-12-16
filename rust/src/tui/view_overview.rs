use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use serde_json::Value;

use super::State;
use super::columns::{Column, Status};
use super::fields::{safe_text, wrap_segments};
use super::layout::{Layout, inner_w, pad_left, pad_right, panel, row, rows, truncate, width};
use super::theme::Theme;
use super::trace::{TraceMessage, role_shares};

const BAR_WIDTH: usize = 10;

pub(super) fn fmt_latency(ms: f32) -> String {
    if ms < 1000.0 {
        format!("{ms:.0}ms")
    } else if ms < 600_000.0 {
        format!("{:.1}s", ms / 1000.0)
    } else {
        format!("{:.1}m", ms / 60_000.0)
    }
}

pub(super) fn fmt_count(n: f64) -> String {
    if n < 1000.0 {
        format!("{n:.0}")
    } else if n < 1_000_000.0 {
        format!("{:.1}k", n / 1000.0)
    } else if n < 1_000_000_000.0 {
        format!("{:.1}M", n / 1_000_000.0)
    } else {
        format!("{:.1}B", n / 1_000_000_000.0)
    }
}

pub(super) fn draw_overview(frame: &mut ratatui::Frame, l: &Layout, state: &State, t: Theme) {
    stats_strip(frame, l.stats, state, t);
    record_table(frame, l.table, state, t);
    record_summary(frame, l.summary, state, t);
}

fn stats_strip(frame: &mut ratatui::Frame, area: Rect, state: &State, t: Theme) {
    let a = &state.agg;
    let mut parts: Vec<Vec<Span<'static>>> = Vec::new();
    if state.schema.has(Column::Status) {
        let (ok, ok_style) = t.status(Status::Ok);
        let (err, err_style) = t.status(Status::Error);
        let mut part = vec![
            Span::styled(ok, ok_style),
            Span::styled(format!(" {} ok   ", a.ok), t.sub()),
            Span::styled(err, err_style),
            Span::styled(format!(" {} error", a.errors), t.sub()),
        ];
        if a.scanned > 0 {
            part.push(Span::styled(
                format!(" {}%", a.errors * 100 / a.scanned),
                t.error().add_modifier(Modifier::BOLD),
            ));
        }
        parts.push(part);
    }
    if state.schema.has(Column::Latency) && a.latency.n > 0 {
        parts.push(vec![
            Span::styled("latency p50 ", t.dim()),
            Span::styled(fmt_latency(a.latency.quantile(0.5)), t.key_hint()),
            Span::styled("  p95 ", t.dim()),
            Span::styled(fmt_latency(a.latency.quantile(0.95)), t.slow()),
        ]);
    }
    if state.schema.has(Column::TokensIn) {
        let mut part = vec![
            Span::styled("tokens ", t.dim()),
            Span::styled(fmt_count(a.tokens_in as f64), t.key_hint()),
            Span::styled(" in", t.dim()),
        ];
        if a.has_tokens_out {
            part.push(Span::raw("  "));
            part.push(Span::styled(fmt_count(a.tokens_out as f64), t.key_hint()));
            part.push(Span::styled(" out", t.dim()));
        }
        parts.push(part);
    }
    if let Some(model) = a.top_model() {
        parts.push(vec![
            Span::styled("model ", t.dim()),
            Span::styled(model.to_owned(), t.text()),
        ]);
    }
    if parts.is_empty() {
        parts.push(vec![Span::styled(
            "no status, latency or token fields found",
            t.dim(),
        )]);
    }
    let total = state.entries.len();
    let mut title = match &state.left_query {
        Some(q) => format!("{} of {total} records match /{q}", state.visible.len()),
        None => format!("{total} records"),
    };
    if !a.done && total > 0 {
        title += &format!(" · scanning {}%", a.scanned * 100 / total);
    }
    let span_w = |spans: &[Span]| spans.iter().map(|s| width(&s.content)).sum::<usize>();
    let mut line = parts.remove(0);
    for part in parts {
        if span_w(&line) + 7 + span_w(&part) > inner_w(area) {
            break;
        }
        line.push(Span::styled("   │   ", t.faint()));
        line.extend(part);
    }
    frame.render_widget(
        Paragraph::new(Line::from(line)).block(panel(t, false, &title, "", area.width)),
        area,
    );
}

fn latency_bar(t: Theme, style: Style, frac: f64, w: usize) -> [(Style, String); 2] {
    let mut eighths = (frac.clamp(0.0, 1.0) * (w * 8) as f64).round() as usize;
    let mut full = String::new();
    let mut cells = 0;
    while cells < w && eighths >= 8 {
        full.push('█');
        eighths -= 8;
        cells += 1;
    }
    if cells < w && eighths > 0 {
        full.push(['▏', '▎', '▍', '▌', '▋', '▊', '▉'][eighths - 1]);
        cells += 1;
    }
    [(style, full), (t.faint(), "─".repeat(w - cells))]
}

fn record_table(frame: &mut ratatui::Frame, area: Rect, state: &State, t: Theme) {
    let inner = inner_w(area);
    let num_w = state.entries.len().to_string().len();
    let latency = state.schema.has(Column::Latency);
    let tokens = state.schema.has(Column::TokensIn);
    let right = if latency { 1 + BAR_WIDTH + 8 } else { 0 } + if tokens { 8 } else { 0 };
    let title_w = inner.saturating_sub(1 + num_w + 3 + right).max(4);
    let mut header = format!(" {}   ", pad_left("#", num_w));
    if state.schema.has_table() {
        header += &pad_right(state.schema.label(Column::Title, "title"), title_w);
    } else {
        header += "record";
    }
    if latency {
        header += &format!(" {}", pad_right("latency", BAR_WIDTH + 8));
    }
    if tokens {
        header += &pad_left("tokens", 8);
    }
    let mut lines = vec![Line::styled(header, t.dim())];
    let list_rows = state.list_rows();
    let first = state.selected.saturating_sub(list_rows - 1);
    let end = (first + list_rows).min(state.visible.len());
    let scale = state.visible[first..end]
        .iter()
        .filter_map(|&i| state.metrics[i].latency_ms)
        .fold(state.agg.max_latency, f32::max)
        .max(1.0);
    let p95 = state.agg.latency.quantile(0.95);
    for pos in first..end {
        let idx = state.visible[pos];
        let m = state.metrics[idx];
        let on = pos == state.selected;
        let (marker, emphasis) = if on {
            ((t.accent(), "▏"), t.key_hint())
        } else {
            ((t.dim(), " "), t.dim())
        };
        let mut title_style = if on { t.key_hint() } else { t.sub() };
        if m.status == Status::Error {
            title_style = t.fg(title_style, super::theme::Slot::Err);
        }
        let (glyph, glyph_style) = t.status(m.status);
        let mut spans = vec![
            (marker.0, marker.1.to_owned()),
            (emphasis, pad_left(&(idx + 1).to_string(), num_w)),
            (t.dim(), " ".into()),
            (glyph_style, glyph.into()),
            (t.dim(), " ".into()),
            (title_style, pad_right(state.preview(idx), title_w)),
        ];
        let scanned = m.status != Status::Unscanned;
        if latency {
            spans.push((t.dim(), " ".into()));
            match m.latency_ms.filter(|_| scanned) {
                Some(ms) => {
                    // a p95 over a handful of records would flag noise as slow
                    let style = if state.agg.latency.n >= 10 && ms >= p95 {
                        t.slow()
                    } else if on {
                        t.accent()
                    } else {
                        t.dim()
                    };
                    spans.extend(latency_bar(t, style, f64::from(ms / scale), BAR_WIDTH));
                    spans.push((t.sub(), pad_left(&fmt_latency(ms), 8)));
                }
                None => spans.push((t.dim(), " ".repeat(BAR_WIDTH + 8))),
            }
        }
        if tokens {
            let value = m
                .tokens_in
                .filter(|_| scanned)
                .map_or_else(String::new, |n| fmt_count(f64::from(n)));
            spans.push((t.sub(), pad_left(&value, 8)));
        }
        lines.push(row(t, on, inner, spans));
    }
    if state.visible.is_empty() {
        lines.push(Line::styled(" No records match this filter", t.dim()));
    }
    let mut rtitle = format!("{}/{}", state.visible.len(), state.entries.len());
    if let Some(q) = &state.left_query {
        rtitle += &format!(" /{q}");
    }
    frame.render_widget(
        Paragraph::new(lines).block(panel(t, true, "records", &rtitle, area.width)),
        area,
    );
}

fn status_word(cell: &super::columns::Cell, none: &str) -> String {
    if !cell.text.is_empty() {
        return cell.text.clone();
    }
    match cell.status {
        Status::Ok => "ok".into(),
        Status::Error => "error".into(),
        Status::None | Status::Unscanned => none.into(),
    }
}

fn record_summary(frame: &mut ratatui::Frame, area: Rect, state: &State, t: Theme) {
    let inner = inner_w(area);
    let (Some(idx), Some(sel)) = (state.selected_entry(), &state.sel) else {
        frame.render_widget(panel(t, false, "no record", "", area.width), area);
        return;
    };
    let cells = &sel.cells;
    let title = cells
        .get(Column::Id)
        .map_or_else(|| format!("record {}", idx + 1), |c| c.text.clone());
    let heading = cells
        .get(Column::Title)
        .map_or_else(|| state.preview(idx).to_owned(), |c| c.text.clone());
    let mut lines = vec![Line::raw(""), Line::styled(heading, t.key_hint())];
    let mut facts: Vec<Span> = Vec::new();
    let mut fact = |span: Span<'static>| {
        if !facts.is_empty() {
            facts.push(Span::styled("  ·  ", t.dim()));
        }
        facts.push(span);
    };
    if let Some(c) = cells.get(Column::Status) {
        let (glyph, style) = t.status(c.status);
        fact(Span::styled(
            format!("{glyph} {}", status_word(c, "")),
            style,
        ));
    }
    if let Some(c) = cells.get(Column::Latency) {
        fact(Span::styled(fmt_latency(c.num as f32), t.dim()));
    }
    if let Some(c) = cells.get(Column::TokensIn) {
        let mut tok = format!("{} in", fmt_count(c.num));
        if let Some(out) = cells.get(Column::TokensOut) {
            tok += &format!(" / {} out", fmt_count(out.num));
        }
        fact(Span::styled(tok, t.dim()));
    }
    if let Some(c) = cells.get(Column::Model) {
        fact(Span::styled(c.text.clone(), t.dim()));
    }
    if !facts.is_empty() {
        lines.push(Line::from(facts));
    }
    if let Some(c) = cells.get(Column::Time) {
        lines.push(Line::styled(c.text.clone(), t.dim()));
    }
    lines.push(Line::raw(""));
    let hints = vec![
        Span::styled("f", t.key_hint()),
        Span::styled(" all fields   ", t.dim()),
        Span::styled("r", t.key_hint()),
        Span::styled(" raw", t.dim()),
    ];
    let room = rows(area).saturating_sub(lines.len() + 2);
    if let Some(err) = &sel.err {
        for (seg, _, _) in wrap_segments(err, inner) {
            lines.push(Line::styled(seg, t.error()));
        }
    } else if !sel.messages.is_empty() {
        lines.extend(conversation_preview(t, &sel.messages, inner, room));
    } else if let Some(root) = &sel.root {
        lines.extend(first_fields(t, root, inner, room));
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(hints));
    let rtitle = format!("line {}", state.entries[idx].source_line);
    frame.render_widget(
        Paragraph::new(lines).block(panel(t, false, &title, &rtitle, area.width)),
        area,
    );
}

fn conversation_preview(
    t: Theme,
    msgs: &[TraceMessage],
    w: usize,
    room: usize,
) -> Vec<Line<'static>> {
    let count = format!("{} messages", msgs.len());
    let mut lines = vec![
        Line::from(vec![
            Span::styled("conversation", t.heading()),
            Span::styled(pad_left(&count, w.saturating_sub(12)), t.dim()),
        ]),
        role_strip(t, msgs, w),
    ];
    let mut legend = Vec::new();
    let mut seen = Vec::new();
    for msg in msgs {
        if !seen.contains(&msg.role.as_str()) {
            seen.push(&msg.role);
            if !legend.is_empty() {
                legend.push(Span::raw("   "));
            }
            let glyph = if t.colored() {
                "■"
            } else {
                t.role_glyph(&msg.role)
            };
            legend.push(Span::styled(glyph, t.role(&msg.role)));
            legend.push(Span::styled(format!(" {}", msg.role), t.dim()));
        }
    }
    lines.push(Line::from(legend));
    lines.push(Line::raw(""));
    let mut room = room.saturating_sub(lines.len());
    for (i, msg) in msgs.iter().enumerate() {
        if room < 2 || room < 3 && i < msgs.len() - 1 {
            lines.push(Line::styled(
                format!("  … {} more", msgs.len() - i),
                t.dim(),
            ));
            break;
        }
        let gutter = || Span::styled("┃ ", t.role(&msg.role));
        let mut label = msg.role.clone();
        if !msg.name.is_empty() {
            label += &format!(" · {}", msg.name);
        }
        lines.push(Line::from(vec![
            gutter(),
            Span::styled(format!("{} ", i + 1), t.dim()),
            Span::styled(label, t.role(&msg.role).add_modifier(Modifier::BOLD)),
        ]));
        lines.push(Line::from(vec![
            gutter(),
            Span::styled(
                truncate(&message_preview(&msg.text), w.saturating_sub(2), "…"),
                t.sub(),
            ),
        ]));
        room -= 2;
    }
    lines
}

/// One line of a message: Markdown marks dropped, lines joined with " · ".
pub(super) fn message_preview(text: &str) -> String {
    let stripped = text.replace("**", "").replace("__", "").replace('`', "");
    stripped
        .lines()
        .map(|line| {
            line.trim()
                .trim_start_matches(['#', '>', '-', '*'])
                .trim()
                .to_owned()
        })
        .filter(|line| !line.is_empty())
        .map(|line| {
            safe_text(&line)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(super) fn role_strip(t: Theme, msgs: &[TraceMessage], w: usize) -> Line<'static> {
    let shares = role_shares(msgs);
    let mut spans = Vec::new();
    let mut used = 0;
    for (i, s) in shares.iter().enumerate() {
        let mut n = ((s.share * w as f64).round() as usize).max(1);
        if i == shares.len() - 1 {
            n = w - used;
        }
        n = n.min(w - used);
        spans.push(Span::styled(t.role_glyph(s.role).repeat(n), t.role(s.role)));
        used += n;
    }
    Line::from(spans)
}

/// Previews a record that is not a trace: its top-level fields, one row each.
fn first_fields(t: Theme, root: &Value, w: usize, room: usize) -> Vec<Line<'static>> {
    let mut lines = vec![Line::styled("fields", t.heading())];
    let Value::Object(fields) = root else {
        lines.push(Line::styled(truncate(&node_preview(root), w, "…"), t.sub()));
        return lines;
    };
    let label_w = fields
        .keys()
        .map(|k| width(&safe_text(k)))
        .max()
        .unwrap_or(0)
        .min(w / 3);
    for (i, (key, value)) in fields.iter().enumerate() {
        if lines.len() >= room {
            lines.push(Line::styled(
                format!("… {} more", fields.len() - i),
                t.dim(),
            ));
            break;
        }
        lines.push(Line::from(vec![
            Span::styled(pad_right(&safe_text(key), label_w), t.label()),
            Span::raw("  "),
            Span::styled(
                truncate(
                    &node_preview(value),
                    w.saturating_sub(label_w + 2).max(1),
                    "…",
                ),
                t.sub(),
            ),
        ]));
    }
    lines
}

pub(super) fn node_preview(v: &Value) -> String {
    match v {
        Value::Object(o) => format!("Object · {} fields", o.len()),
        Value::Array(a) => format!("Array · {} items", a.len()),
        Value::String(s) => safe_text(s)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        other => other.to_string(),
    }
}
