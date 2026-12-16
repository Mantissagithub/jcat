use std::sync::Arc;

use ratatui::text::{Line, Span, Text};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ValueKind {
    Section,
    Key,
    String,
    Number,
    Boolean,
    Null,
    Raw,
}

#[derive(Clone, Debug)]
pub(super) struct DisplayLine {
    pub(super) depth: usize,
    pub(super) label: String,
    pub(super) label_width: usize,
    pub(super) value: String,
    pub(super) styled: Vec<Span<'static>>,
    pub(super) kind: ValueKind,
    pub(super) search_text: Arc<str>,
    pub(super) source_id: usize,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) message_role: Option<String>,
}

pub(super) fn display_fields(value: &serde_json::Value, width: usize) -> Vec<DisplayLine> {
    let mut walk = FieldWalk {
        anchors: super::trace::message_nodes(value),
        lines: Vec::new(),
        width: width.max(18),
        sequence: 0,
    };
    match value {
        serde_json::Value::Object(object) if object.is_empty() => walk.lines.push(DisplayLine {
            depth: 0,
            label: String::new(),
            label_width: 0,
            value: "Empty object".into(),
            styled: Vec::new(),
            kind: ValueKind::Section,
            search_text: Arc::from("Empty object"),
            source_id: 0,
            start: 0,
            end: 0,
            message_role: None,
        }),
        serde_json::Value::Object(object) => walk.object(object, 0),
        _ => walk.value(("Value", 8), value, 0),
    }
    walk.lines
}

pub(super) struct FieldWalk<'a> {
    pub(super) anchors: Vec<(&'a serde_json::Value, String)>,
    pub(super) lines: Vec<DisplayLine>,
    pub(super) width: usize,
    pub(super) sequence: usize,
}

impl FieldWalk<'_> {
    fn object(&mut self, object: &serde_json::Map<String, serde_json::Value>, depth: usize) {
        let label_width = object
            .keys()
            .map(|key| UnicodeWidthStr::width(safe_text(key).as_str()))
            .max()
            .unwrap_or(0)
            .min((self.width / 2).max(12));
        for (key, value) in object {
            let label = safe_text(key);
            if UnicodeWidthStr::width(label.as_str()) > label_width {
                let shared: Arc<str> = Arc::from(label.as_str());
                for (segment, start, end) in wrap_segments(&label, label_width) {
                    self.sequence += 1;
                    self.lines.push(DisplayLine {
                        depth,
                        label_width: UnicodeWidthStr::width(segment.as_str()),
                        label: segment,
                        value: String::new(),
                        styled: Vec::new(),
                        kind: ValueKind::Key,
                        search_text: Arc::clone(&shared),
                        source_id: self.sequence,
                        start,
                        end,
                        message_role: None,
                    });
                }
                self.value(("", 0), value, depth);
            } else {
                self.value((&label, label_width), value, depth);
            }
        }
    }

    fn value(
        &mut self,
        (label, label_width): (&str, usize),
        value: &serde_json::Value,
        depth: usize,
    ) {
        self.sequence += 1;
        let source_id = self.sequence;
        let value_width = self
            .width
            .saturating_sub(depth * 2 + label_width + 4)
            .max(12);
        let lines = &mut self.lines;
        let mut push =
            |value: String, kind: ValueKind, search_text: String, start: usize, end: usize| {
                lines.push(DisplayLine {
                    depth,
                    label: label.to_owned(),
                    label_width,
                    value,
                    styled: Vec::new(),
                    kind,
                    search_text: Arc::from(search_text),
                    source_id,
                    start,
                    end,
                    message_role: None,
                });
            };
        match value {
            serde_json::Value::Object(object) => {
                if object.is_empty() {
                    push(
                        "Empty object".into(),
                        ValueKind::Section,
                        format!("{label} Empty object"),
                        0,
                        0,
                    );
                } else {
                    let summary = format!("Object · {} fields", object.len());
                    push(
                        summary.clone(),
                        ValueKind::Section,
                        format!("{label} {summary}"),
                        0,
                        0,
                    );
                    if let Some((_, role)) = self
                        .anchors
                        .iter()
                        .find(|(node, _)| std::ptr::eq(*node, value))
                    {
                        self.lines.last_mut().unwrap().message_role = Some(role.clone());
                    }
                    self.object(object, depth + 1);
                }
            }
            serde_json::Value::Array(items) => {
                if items.is_empty() {
                    push(
                        "Empty array".into(),
                        ValueKind::Section,
                        format!("{label} Empty array"),
                        0,
                        0,
                    );
                } else {
                    let summary = format!("Array · {} items", items.len());
                    push(
                        summary.clone(),
                        ValueKind::Section,
                        format!("{label} {summary}"),
                        0,
                        0,
                    );
                    let item_width = items.len().to_string().len().max(2);
                    for (index, item) in items.iter().enumerate() {
                        self.value(
                            (&format!("{:0item_width$}", index + 1), item_width),
                            item,
                            depth + 1,
                        );
                    }
                }
            }
            serde_json::Value::String(text) => {
                if text.is_empty() {
                    push(
                        "Empty string".into(),
                        ValueKind::String,
                        format!("{label} Empty string"),
                        0,
                        0,
                    );
                } else if let Some(rendered) = crate::documents::render_field(text) {
                    append_rendered_field(
                        &mut self.lines,
                        (label, label_width),
                        depth,
                        (value_width, source_id),
                        rendered,
                    );
                } else {
                    self.wrapped(
                        (label, label_width),
                        depth,
                        source_id,
                        &safe_text(text),
                        ValueKind::String,
                    );
                }
            }
            serde_json::Value::Number(number) => self.wrapped(
                (label, label_width),
                depth,
                source_id,
                &number.to_string(),
                ValueKind::Number,
            ),
            serde_json::Value::Bool(boolean) => push(
                boolean.to_string(),
                ValueKind::Boolean,
                format!("{label} {boolean}"),
                0,
                0,
            ),
            serde_json::Value::Null => push(
                "Null".into(),
                ValueKind::Null,
                format!("{label} Null"),
                0,
                0,
            ),
        }
    }

    fn wrapped(
        &mut self,
        (label, label_width): (&str, usize),
        depth: usize,
        source_id: usize,
        text: &str,
        kind: ValueKind,
    ) {
        let value_width = self
            .width
            .saturating_sub(depth * 2 + label_width + 4)
            .max(12);
        let shared: Arc<str> = Arc::from(text);
        for (i, (segment, start, end)) in wrap_segments(text, value_width).into_iter().enumerate() {
            self.lines.push(DisplayLine {
                depth,
                label: if i == 0 {
                    label.to_owned()
                } else {
                    String::new()
                },
                label_width,
                value: segment,
                styled: Vec::new(),
                kind,
                search_text: Arc::clone(&shared),
                source_id,
                start,
                end,
                message_role: None,
            });
        }
    }
}

pub(super) fn append_rendered_field(
    lines: &mut Vec<DisplayLine>,
    (mut label, label_width): (&str, usize),
    depth: usize,
    (width, source_id): (usize, usize),
    rendered: Text<'static>,
) {
    let plain: Vec<String> = rendered.lines.iter().map(ToString::to_string).collect();
    let search_text: Arc<str> = Arc::from(plain.join("\n"));
    let mut offset = 0;
    for (row, line) in plain.iter().zip(rendered.lines) {
        for (value, start, end, styled) in wrap_styled(row, line, width) {
            lines.push(DisplayLine {
                depth,
                label: label.to_owned(),
                label_width,
                value,
                styled,
                kind: ValueKind::String,
                search_text: Arc::clone(&search_text),
                source_id,
                start: offset + start,
                end: offset + end,
                message_role: None,
            });
            label = "";
        }
        offset += row.len() + 1;
    }
}

/// Wraps one rendered row, whose plain text is row, keeping each segment's
/// styled spans.
pub(super) fn wrap_styled(
    row: &str,
    line: Line<'static>,
    width: usize,
) -> Vec<(String, usize, usize, Vec<Span<'static>>)> {
    let mut spans = line.spans.into_iter().peekable();
    let mut span_start = 0;
    let mut out = Vec::new();
    for (value, start, end) in wrap_segments(row, width) {
        let mut styled = Vec::new();
        while let Some(span) = spans.peek() {
            let span_end = span_start + span.content.len();
            let from = start.max(span_start);
            let to = end.min(span_end);
            if from < to {
                styled.push(Span::styled(
                    span.content[from - span_start..to - span_start].to_owned(),
                    span.style,
                ));
            }
            if span_end > end {
                break;
            }
            spans.next();
            span_start = span_end;
        }
        out.push((value, start, end, styled));
    }
    out
}

pub(crate) fn safe_text(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\n' => result.push('\n'),
            '\t' => result.push_str("\\t"),
            '\r' => result.push_str("\\r"),
            c if c.is_control() => result.push_str(&format!("\\u{:04x}", c as u32)),
            c => result.push(c),
        }
    }
    result
}

pub(super) fn wrap_segments(text: &str, width: usize) -> Vec<(String, usize, usize)> {
    let mut result = Vec::new();
    let mut paragraph_start = 0;
    loop {
        let paragraph_end = text[paragraph_start..]
            .find('\n')
            .map_or(text.len(), |offset| paragraph_start + offset);
        if paragraph_start == paragraph_end {
            result.push((String::new(), paragraph_start, paragraph_end));
        } else {
            let mut start = paragraph_start;
            while start < paragraph_end {
                let mut cursor = start;
                let mut cells = 0usize;
                let mut last_break = None;
                while cursor < paragraph_end {
                    let character = text[cursor..paragraph_end].chars().next().unwrap();
                    let size = character.len_utf8();
                    let char_width = UnicodeWidthChar::width(character).unwrap_or(0);
                    if cells + char_width > width && cursor > start {
                        break;
                    }
                    cursor += size;
                    cells += char_width;
                    if character.is_whitespace() {
                        last_break = Some(cursor);
                    }
                }
                let end = if cursor < paragraph_end {
                    last_break.filter(|index| *index > start).unwrap_or(cursor)
                } else {
                    cursor
                };
                let end = end.max(start + text[start..].chars().next().unwrap().len_utf8());
                result.push((text[start..end].to_owned(), start, end));
                start = end;
            }
        }
        if paragraph_end == text.len() {
            break;
        }
        paragraph_start = paragraph_end + 1;
    }
    result
}

// Return a byte offset in the source string, even when Unicode lowercase
// expands a character (for example, U+0130 LATIN CAPITAL I WITH DOT ABOVE).
pub(super) fn folded_index(text: &str, query: &str) -> Option<usize> {
    let mut folded = String::with_capacity(text.len());
    let mut source_offsets = Vec::with_capacity(text.len());
    for (offset, character) in text.char_indices() {
        let lower = character.to_lowercase().collect::<String>();
        folded.push_str(&lower);
        source_offsets.extend(std::iter::repeat_n(offset, lower.len()));
    }
    folded
        .find(query)
        .and_then(|index| source_offsets.get(index).copied())
}

/// Cuts s to n characters, the last of them an ellipsis when it had to cut.
pub(super) fn truncate_chars(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_owned();
    }
    s.chars().take(n.saturating_sub(1)).chain(['…']).collect()
}

pub(super) fn node_preview(v: &serde_json::Value) -> String {
    use serde_json::Value;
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
