use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::theme::{Slot, Theme};

/// Every panel position the screen draws. Rects a screen does not use stay
/// empty.
pub(super) struct Layout {
    pub(super) too_small: bool,
    pub(super) header: Rect,
    pub(super) footer: Rect,
    pub(super) list: Rect,
    pub(super) inspector: Rect,
}

/// The only place that turns a terminal size into panel sizes; wrapping,
/// paging and drawing all read the same rects.
pub(super) fn compute_layout(width: u16, height: u16) -> Layout {
    let body = Rect::new(0, 1, width, height.saturating_sub(2));
    let list = width * 35 / 100;
    Layout {
        too_small: width < 50 || height < 10,
        header: Rect::new(0, 0, width, 1),
        footer: Rect::new(0, height.saturating_sub(1), width, 1),
        list: Rect {
            width: list,
            ..body
        },
        inspector: Rect {
            x: list,
            width: width - list,
            ..body
        },
    }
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
        (
            t.border(false),
            t.fg(ratatui::style::Style::new(), Slot::Sub),
        )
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
