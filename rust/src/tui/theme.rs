// every colour in the TUI comes from a palette slot. the guard test in
// tests.rs fails if any other TUI file names a colour or writes a colour escape.

use ratatui::style::{Color, Modifier, Style};

use super::columns::Status;

use super::fields::ValueKind;

#[derive(Clone, Copy)]
pub(super) enum Slot {
    Bg,
    Txt,
    Sub,
    Dim,
    Faint,
    Acc,
    Key,
    Asst,
    Tool,
    Ok,
    Err,
    Sel,
    Code,
    Match,
}

/// the Poimandres palette.
fn rgb(slot: Slot) -> (u8, u8, u8) {
    match slot {
        Slot::Bg => (0x1b, 0x1e, 0x28),
        Slot::Txt => (0xe4, 0xf0, 0xfb),
        Slot::Sub => (0xa6, 0xac, 0xcd),
        Slot::Dim => (0x76, 0x7c, 0x9d),
        Slot::Faint | Slot::Sel => (0x30, 0x33, 0x40),
        Slot::Acc => (0x5d, 0xe4, 0xc7),
        Slot::Key => (0xad, 0xd7, 0xff),
        Slot::Asst => (0xfc, 0xc5, 0xe9),
        Slot::Tool | Slot::Match => (0xff, 0xfa, 0xc2),
        Slot::Ok => (0x5f, 0xb3, 0xa1),
        Slot::Err => (0xd0, 0x67, 0x9d),
        Slot::Code => (0x17, 0x19, 0x22),
    }
}

/// with colour off every slot reads as the terminal default, so `--color never`
/// cannot leak a colour.
#[derive(Clone, Copy)]
pub(super) struct Theme {
    colored: bool,
}

impl Theme {
    pub(super) fn new(colored: bool) -> Self {
        Self { colored }
    }

    pub(super) fn colored(self) -> bool {
        self.colored
    }

    pub(super) fn color(self, slot: Slot) -> Color {
        if !self.colored {
            return Color::Reset;
        }
        let (r, g, b) = rgb(slot);
        Color::Rgb(r, g, b)
    }

    /// fg and bg are the only places a style gains a colour.
    pub(super) fn fg(self, style: Style, slot: Slot) -> Style {
        if self.colored {
            style.fg(self.color(slot))
        } else {
            style
        }
    }

    pub(super) fn bg(self, style: Style, slot: Slot) -> Style {
        if self.colored {
            style.bg(self.color(slot))
        } else {
            style
        }
    }

    fn bold() -> Style {
        Style::new().add_modifier(Modifier::BOLD)
    }

    pub(super) fn text(self) -> Style {
        self.fg(Style::new(), Slot::Txt)
    }

    pub(super) fn dim(self) -> Style {
        self.fg(Style::new(), Slot::Dim)
    }

    pub(super) fn sub(self) -> Style {
        self.fg(Style::new(), Slot::Sub)
    }

    pub(super) fn faint(self) -> Style {
        self.fg(Style::new(), Slot::Faint)
    }

    pub(super) fn heading(self) -> Style {
        self.fg(Self::bold(), Slot::Key)
    }

    pub(super) fn slow(self) -> Style {
        self.fg(Self::bold(), Slot::Tool)
    }

    pub(super) fn accent(self) -> Style {
        self.fg(Style::new(), Slot::Acc)
    }

    pub(super) fn error(self) -> Style {
        self.fg(Style::new(), Slot::Err)
    }

    /// puts a style on the selection highlight: a background in colour,
    /// reverse video without it.
    pub(super) fn on_sel(self, style: Style) -> Style {
        if self.colored {
            self.bg(style, Slot::Sel)
        } else {
            style.add_modifier(Modifier::REVERSED)
        }
    }

    pub(super) fn role(self, role: &str) -> Style {
        let slot = match role {
            "system" => Slot::Dim,
            "user" => Slot::Key,
            "assistant" => Slot::Asst,
            "tool" => Slot::Tool,
            _ => Slot::Sub,
        };
        self.fg(Style::new(), slot)
    }

    /// fills role strips. Without colour each role gets its own shade.
    pub(super) fn role_glyph(self, role: &str) -> &'static str {
        if self.colored {
            return "█";
        }
        match role {
            "system" => "░",
            "user" => "▒",
            "assistant" => "▓",
            "tool" => "█",
            _ => "▪",
        }
    }

    /// a record's status dot and its style. Without colour the glyph itself
    /// tells errors apart.
    pub(super) fn status(self, status: Status) -> (&'static str, Style) {
        let plain = Style::new();
        match (status, self.colored) {
            (Status::Unscanned, _) => (" ", plain),
            (Status::Error, false) => ("✕", plain),
            (Status::None, false) => ("·", plain),
            (Status::Ok, _) => ("●", self.fg(plain, Slot::Ok)),
            (Status::Error, true) => ("●", self.fg(plain, Slot::Err)),
            (Status::None, true) => ("●", self.fg(plain, Slot::Faint)),
        }
    }

    pub(super) fn code(self) -> Style {
        self.bg(self.text(), Slot::Code)
    }

    pub(super) fn key_hint(self) -> Style {
        self.fg(Self::bold(), Slot::Txt)
    }

    pub(super) fn label(self) -> Style {
        self.fg(Self::bold(), Slot::Acc)
    }

    pub(super) fn border(self, focused: bool) -> Style {
        self.fg(Style::new(), if focused { Slot::Acc } else { Slot::Faint })
    }

    pub(super) fn badge(self) -> Style {
        if self.colored {
            self.bg(self.fg(Self::bold(), Slot::Bg), Slot::Acc)
        } else {
            Self::bold().add_modifier(Modifier::REVERSED)
        }
    }

    pub(super) fn selected(self) -> Style {
        if self.colored {
            self.bg(self.fg(Self::bold(), Slot::Txt), Slot::Sel)
        } else {
            Self::bold().add_modifier(Modifier::REVERSED)
        }
    }

    pub(super) fn matched(self) -> Style {
        if self.colored {
            self.bg(self.fg(Self::bold(), Slot::Bg), Slot::Match)
        } else {
            Style::new().add_modifier(Modifier::REVERSED)
        }
    }

    pub(super) fn value(self, kind: ValueKind) -> Style {
        let plain = Style::new();
        if !self.colored {
            return plain;
        }
        match kind {
            ValueKind::Section => self.fg(Self::bold(), Slot::Key),
            ValueKind::Number => self.fg(plain, Slot::Tool),
            ValueKind::Boolean => self.fg(Self::bold(), Slot::Asst),
            ValueKind::Null => self.fg(plain.add_modifier(Modifier::ITALIC), Slot::Dim),
            ValueKind::String | ValueKind::Key | ValueKind::Raw => self.fg(plain, Slot::Txt),
        }
    }

    pub(super) fn json_key(self) -> Style {
        self.fg(Style::new(), Slot::Acc)
    }

    pub(super) fn json_string(self) -> Style {
        self.fg(Style::new(), Slot::Txt)
    }

    pub(super) fn json_number(self) -> Style {
        self.fg(Style::new(), Slot::Tool)
    }

    pub(super) fn json_literal(self) -> Style {
        self.fg(Style::new(), Slot::Asst)
    }
}

/// embedded documents always render with the palette; the inspector shows the
/// plain text beside them when colour is off.
pub(crate) fn markdown_skin() -> termimad::MadSkin {
    use termimad::crossterm::style::Color as Term;
    let c = |slot| {
        let (r, g, b) = rgb(slot);
        Term::Rgb { r, g, b }
    };
    let mut skin = termimad::MadSkin::default();
    skin.set_headers_fg(c(Slot::Key));
    skin.headers[0].set_fg(c(Slot::Acc));
    skin.inline_code.set_fgbg(c(Slot::Err), c(Slot::Code));
    skin.code_block.set_fgbg(c(Slot::Sub), c(Slot::Code));
    skin.bullet.set_fg(c(Slot::Dim));
    skin.quote_mark.set_fg(c(Slot::Dim));
    skin.horizontal_rule.set_fg(c(Slot::Faint));
    skin
}

pub(crate) fn xml_markup_sgr() -> String {
    let (r, g, b) = rgb(Slot::Acc);
    format!("\x1b[38;2;{r};{g};{b}m")
}

/// OSC 11 and 10 set the terminal's own background and foreground, so cells
/// without a colour still sit on the palette. OSC 111 and 110 restore them.
pub(super) fn terminal_colors() -> String {
    let (br, bg, bb) = rgb(Slot::Bg);
    let (fr, fg, fb) = rgb(Slot::Txt);
    format!("\x1b]11;#{br:02x}{bg:02x}{bb:02x}\x1b\\\x1b]10;#{fr:02x}{fg:02x}{fb:02x}\x1b\\")
}

pub(super) const RESET_TERMINAL_COLORS: &str = "\x1b]111\x1b\\\x1b]110\x1b\\";
