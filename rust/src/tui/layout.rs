use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::keys::Screen;
use super::theme::Theme;

/// Every panel position the screen draws. Rects a screen does not use stay
/// empty.
pub(super) struct Layout {
    pub(super) too_small: bool,
    pub(super) header: Rect,
    pub(super) footer: Rect,
    pub(super) list: Rect,
    pub(super) inspector: Rect,
    pub(super) stats: Rect,
    pub(super) table: Rect,
    pub(super) summary: Rect,
    pub(super) rail: Rect,
    pub(super) chat: Rect,
    pub(super) outline: Rect,
}

/// Fits four-digit record numbers and a status dot.
const RAIL_WIDTH: u16 = 10;

/// The only place that turns a terminal size into panel sizes; wrapping,
/// paging and drawing all read the same rects.
pub(super) fn compute_layout(width: u16, height: u16, screen: Screen) -> Layout {
    let body = Rect::new(0, 1, width, height.saturating_sub(2));
    let mut l = Layout {
        too_small: width < 50 || height < 10,
        header: Rect::new(0, 0, width, 1),
        footer: Rect::new(0, height.saturating_sub(1), width, 1),
        list: Rect::default(),
        inspector: Rect::default(),
        stats: Rect::default(),
        table: Rect::default(),
        summary: Rect::default(),
        rail: Rect::default(),
        chat: Rect::default(),
        outline: Rect::default(),
    };
    match screen {
        Screen::Overview => {
            l.stats = Rect { height: 3, ..body };
            let rest = Rect {
                y: body.y + 3,
                height: body.height.saturating_sub(3),
                ..body
            };
            let table = width * 52 / 100;
            l.table = Rect {
                width: table,
                ..rest
            };
            l.summary = Rect {
                x: table,
                width: width - table,
                ..rest
            };
        }
        Screen::Chat => {
            let outline = if width >= 100 { (width / 4).max(22) } else { 0 };
            l.rail = Rect {
                width: RAIL_WIDTH.min(width),
                ..body
            };
            l.chat = Rect {
                x: l.rail.width,
                width: width.saturating_sub(l.rail.width + outline),
                ..body
            };
            l.outline = Rect {
                x: width - outline,
                width: outline,
                ..body
            };
        }
        Screen::Fields | Screen::Raw => {
            let list = width * 35 / 100;
            l.list = Rect {
                width: list,
                ..body
            };
            l.inspector = Rect {
                x: list,
                width: width - list,
                ..body
            };
        }
    }
    l
}

/// Width inside a panel's border and one column of padding on each side.
pub(super) fn inner_w(r: Rect) -> usize {
    (r.width as usize).saturating_sub(4).max(1)
}

pub(super) fn rows(r: Rect) -> usize {
    (r.height as usize).saturating_sub(2).max(1)
}

pub(super) fn width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// Cuts s to at most w cells, ending in tail when it had to cut.
pub(super) fn truncate(s: &str, w: usize, tail: &str) -> String {
    if width(s) <= w {
        return s.to_owned();
    }
    let room = w.saturating_sub(width(tail));
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let cw = UnicodeWidthChar::width(c).unwrap_or(0);
        if used + cw > room {
            break;
        }
        out.push(c);
        used += cw;
    }
    if width(tail) <= w {
        out.push_str(tail);
    }
    out
}

/// A rounded box with one column of padding. A title is set into the top
/// border, a right title at its far end.
pub(super) fn panel(t: Theme, focused: bool, title: &str, rtitle: &str, w: u16) -> Block<'static> {
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(t.border(focused))
        .padding(Padding::horizontal(1));
    if title.is_empty() && rtitle.is_empty() {
        return block;
    }
    let w = w as usize;
    let (edge, head) = if focused {
        (t.border(true), t.label())
    } else {
        (t.border(false), t.sub())
    };
    let title = truncate(title, w.saturating_sub(6), "…");
    let rtitle = truncate(rtitle, w.saturating_sub(10 + width(&title)), "…");
    let mut block = block.title_top(Line::from(vec![
        Span::styled("─ ", edge),
        Span::styled(title, head),
        Span::styled(" ", edge),
    ]));
    if !rtitle.is_empty() {
        block = block.title_top(
            Line::from(vec![
                Span::raw(" "),
                Span::styled(rtitle, t.dim()),
                Span::styled(" ─", edge),
            ])
            .right_aligned(),
        );
    }
    block
}

pub(super) fn pad_left(s: &str, w: usize) -> String {
    format!("{}{s}", " ".repeat(w.saturating_sub(width(s))))
}

/// Fits s to exactly w cells, cutting with an ellipsis.
pub(super) fn pad_right(s: &str, w: usize) -> String {
    let s = truncate(s, w, "…");
    let pad = w.saturating_sub(width(&s));
    s + &" ".repeat(pad)
}

/// Builds a row from styled runs cut to width. A selected row carries its
/// highlight under every run and out to the edge.
pub(super) fn row(
    t: Theme,
    selected: bool,
    w: usize,
    spans: Vec<(Style, String)>,
) -> Line<'static> {
    let mut out = Vec::new();
    let mut used = 0;
    for (style, text) in spans {
        let style = if selected { t.on_sel(style) } else { style };
        let text = truncate(&text, w.saturating_sub(used), "");
        used += width(&text);
        out.push(Span::styled(text, style));
    }
    if selected && used < w {
        out.push(Span::styled(" ".repeat(w - used), t.on_sel(Style::new())));
    }
    Line::from(out)
}
