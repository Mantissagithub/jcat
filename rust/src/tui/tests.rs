use super::fields::*;
use super::layout::{compute_layout, inner_w};
use super::theme::{Slot, Theme};
use super::*;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

/// Draws the state at a terminal size and returns the screen's text, one
/// line per row.
fn render(state: &mut State, width: u16, height: u16) -> String {
    (state.width, state.height) = (width, height);
    state.prepare();
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| draw(frame, state)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
use ratatui::style::Color;

#[test]
fn jumps_between_trace_messages_without_scrolling_their_content() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trace.jsonl");
    let record = serde_json::json!({
        "metadata": {"message": {"role": "ignored"}},
        "traces": [{"nodes": [
            {"message": {"role": "user", "content": "wrapped content ".repeat(100)}},
            {"message": {"role": "tool", "content": "done"}},
        ]}],
    });
    std::fs::write(&path, format!("{record}\n{{}}\n")).unwrap();
    let mut state = State::open(&path, false).unwrap();
    (state.width, state.height) = (117, 24);
    state.prepare();
    assert_eq!(state.messages.len(), 2);
    let press = |state: &mut State, key| {
        handle(state, KeyEvent::new(key, KeyModifiers::NONE));
    };

    press(&mut state, KeyCode::Char(']'));
    assert_eq!(state.focus, Focus::Inspector);
    assert_eq!(state.inspector_scroll, state.messages[0].row);
    press(&mut state, KeyCode::PageDown);
    assert!(state.inspector_scroll > state.messages[0].row);
    assert_eq!(state.current_message(), Some(0));
    state.width = 75;
    state.prepare();
    assert_eq!(state.current_message(), Some(0));
    press(&mut state, KeyCode::Char(']'));
    assert_eq!(state.inspector_scroll, state.messages[1].row);
    assert_eq!(state.messages[1].role, "tool");
    press(&mut state, KeyCode::Char(']'));
    assert_eq!(state.inspector_scroll, state.messages[1].row);
    press(&mut state, KeyCode::Char('['));
    assert_eq!(state.inspector_scroll, state.messages[0].row);
    press(&mut state, KeyCode::Char('r'));
    press(&mut state, KeyCode::Char(']'));
    assert!(state.raw() && state.messages.is_empty());
    press(&mut state, KeyCode::Char('r'));
    press(&mut state, KeyCode::Tab);
    press(&mut state, KeyCode::Char('j'));
    assert_eq!(state.selected_entry(), Some(1));
    assert!(state.messages.is_empty());
}

#[test]
fn renders_embedded_documents_and_preserves_raw_json() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trace.jsonl");
    let raw = r##"{"message":"# Report\n\n**Searchable** text\n\n- First","payload":"<root><node a=\"a>b\"/><p>See <b><c/></b> now &amp; forever.</p><keep xml:space=\"preserve\"><x/><y/></keep></root>","broken":"<a><b></a>","plain":"keep this text"}"##;
    std::fs::write(&path, raw).unwrap();
    let mut state = State::open(&path, true).unwrap();
    state.width = 154;
    state.prepare();
    let rendered = state
        .cached_lines
        .iter()
        .map(|line| line.value.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    for want in [
        "Report",
        "Searchable text",
        "• First",
        "\n  <node",
        "<p>See <b><c/></b> now &amp; forever.</p>",
        "><x/><y/></keep>",
        "<a><b></a>",
        "keep this text",
    ] {
        assert!(
            rendered.contains(want),
            "missing {want:?} from {rendered:?}"
        );
    }
    assert!(!rendered.contains("# Report") && !rendered.contains("**Searchable**"));
    assert!(state.cached_lines.iter().any(|line| {
        line.styled
            .iter()
            .any(|span| span.style.fg == Some(Theme::new(true).color(Slot::Acc)))
    }));
    state.right_query = Some("searchable text".into());
    state.rebuild_search_lines();
    assert_eq!(state.search_lines.len(), 1);
    state.set_screen(Screen::Raw);
    state.prepare();
    assert!(
        state
            .cached_lines
            .iter()
            .any(|line| line.value.contains(r"# Report\n\n**Searchable**"))
    );
}

#[test]
fn index_filter_selection_and_inspector_search() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("records.jsonl");
    std::fs::write(&path, b"{\"kind\":\"boot\",\"value\":1}\n\n{broken}\n{\"kind\":\"request\",\"message\":\"Slow path\"}\n").unwrap();
    let entries = index_file(&path).unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[1].source_line, 3);
    assert_eq!(entries[2].source_line, 4);
    let mut state = State::open(&path, false).unwrap();
    state.left_query = Some("REQUEST".into());
    state.filter().unwrap();
    assert_eq!(state.visible, vec![2]);
    state.prepare();
    assert_eq!(state.cached_entry, Some(2));
    state.right_query = Some("slow path".into());
    state.rebuild_search_lines();
    assert_eq!(state.search_lines.len(), 1);
    assert_eq!(state.search_lines[0].0, 1);
    assert!(
        state.cached_lines[state.search_lines[0].0]
            .value
            .contains("Slow path")
    );
    state.left_query = None;
    state.filter().unwrap();
    state.move_to(1);
    state.prepare();
    assert!(
        state
            .cached_error
            .as_deref()
            .unwrap()
            .contains("physical line 3")
    );
}

#[test]
fn focused_search_prompt_filters_and_finds_inspector_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("search.jsonl");
    std::fs::write(
        &path,
        b"{\"event\":\"boot\"}\n{\"event\":\"request\",\"note\":\"slow lane\"}\n",
    )
    .unwrap();
    let mut state = State::open(&path, false).unwrap();
    assert!(!handle(
        &mut state,
        KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE)
    ));
    for c in "REQUEST".chars() {
        handle(
            &mut state,
            KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
        );
    }
    handle(
        &mut state,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    );
    assert_eq!(state.visible, vec![1]);
    handle(&mut state, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    handle(
        &mut state,
        KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE),
    );
    for c in "SLOW LANE".chars() {
        handle(
            &mut state,
            KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
        );
    }
    handle(
        &mut state,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    );
    assert_eq!(state.search_lines.len(), 1);
    assert_eq!(state.search_lines[0].0, 1);
    assert!(
        state.cached_lines[state.search_lines[0].0]
            .value
            .contains("slow lane")
    );
    handle(
        &mut state,
        KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE),
    );
    let row = state.search_lines[0].0;
    assert!(
        (state.inspector_scroll..state.inspector_scroll + state.inspector_rows()).contains(&row)
    );
}

#[test]
fn long_inspector_line_is_horizontally_searchable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.jsonl");
    let raw = format!("{{\"payload\":\"{}ENDMARK\"}}\n", "x".repeat(50_000));
    std::fs::write(&path, raw).unwrap();
    let mut state = State::open(&path, false).unwrap();
    state.prepare();
    state.right_query = Some("ENDMARK".into());
    state.rebuild_search_lines();
    assert_eq!(state.search_lines.len(), 1);
    assert!(state.search_lines[0].0 > 100);
    assert!(state.search_lines[0].1 > 0);
    state.jump_match(true);
    let rendered = render(&mut state, 100, 24);
    assert!(rendered.contains("ENDMARK"));
}

#[test]
fn unicode_case_expansion_maps_search_to_valid_source_offset() {
    let source = "😀 İ prefix NEEDLE";
    assert_eq!(
        folded_index(source, "needle"),
        Some(source.find("NEEDLE").unwrap())
    );
    assert_eq!(folded_index(source, "i\u{307}"), Some("😀 ".len()));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unicode.jsonl");
    std::fs::write(&path, "{\"message\":\"😀 İ prefix NEEDLE\"}\n").unwrap();
    let mut state = State::open(&path, false).unwrap();
    state.prepare();
    state.right_query = Some("needle".into());
    state.rebuild_search_lines();
    assert_eq!(state.search_lines.len(), 1);
    assert!(state.search_lines[0].1 > 0);
}

#[test]
fn long_keys_and_numbers_wrap_within_inspector_width() {
    let key = "long_key_".repeat(12);
    let number = "1234567890".repeat(4);
    let raw = format!("{{\"{key}\":\"valuable NEEDLE\",\"n\":{number}}}");
    let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let lines = display_fields(&value, 24);
    assert!(lines.iter().any(|line| line.kind == ValueKind::Key));
    assert!(
        lines
            .iter()
            .filter(|line| line.kind == ValueKind::Key)
            .all(|line| UnicodeWidthStr::width(line.label.as_str()) <= 12)
    );
    assert!(lines.iter().any(|line| line.value == "valuable NEEDLE"));
    assert!(
        lines
            .iter()
            .filter(|line| line.kind == ValueKind::Number)
            .count()
            >= 2
    );

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide-key.jsonl");
    std::fs::write(&path, format!("{raw}\n")).unwrap();
    let mut state = State::open(&path, false).unwrap();
    state.width = 43;
    state.prepare();
    state.right_query = Some("key_".into());
    state.rebuild_search_lines();
    assert!(
        state
            .search_lines
            .iter()
            .any(|(row, _)| { state.cached_lines[*row].kind == ValueKind::Key })
    );
    state.right_query = Some("needle".into());
    state.rebuild_search_lines();
    assert!(
        state
            .search_lines
            .iter()
            .any(|(row, _)| { state.cached_lines[*row].value.contains("NEEDLE") })
    );
}

#[test]
fn test_backend_renders_master_and_detail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trace.jsonl");
    std::fs::write(&path, b"{\"event\":\"connected\",\"ok\":true}\n").unwrap();
    let mut state = State::open(&path, true).unwrap();
    state.prepare();
    let rendered = render(&mut state, 100, 24);
    assert!(rendered.contains("Records 1/1"));
    assert!(rendered.contains("connected"));
    assert!(rendered.contains("Tab focus"));
}

#[test]
fn colours_come_only_from_the_theme() {
    let literal = regex::Regex::new(r"Color::|#[0-9a-fA-F]{6}\b|\\x1b\[[349]").unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![root.join("documents.rs")];
    for entry in std::fs::read_dir(root.join("tui")).unwrap() {
        files.push(entry.unwrap().path());
    }
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy();
        if name == "theme.rs" || name == "tests.rs" {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        for (i, line) in source.lines().enumerate() {
            assert!(
                !literal.is_match(line),
                "{name}:{} names a colour outside theme.rs: {}",
                i + 1,
                line.trim()
            );
        }
    }
}

#[test]
fn no_colour_draws_no_colour_and_colour_uses_the_palette() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trace.jsonl");
    std::fs::write(
        &path,
        "{\"event\":\"boot\",\"note\":\"# Title\\n\\n**bold**\",\"n\":1}\n",
    )
    .unwrap();
    for color in [false, true] {
        let mut state = State::open(&path, color).unwrap();
        state.prepare();
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &state)).unwrap();
        let buffer = terminal.backend().buffer();
        let coloured = buffer
            .content
            .iter()
            .any(|cell| cell.fg != Color::Reset || cell.bg != Color::Reset);
        assert_eq!(coloured, color, "colour {color}");
        if color {
            let accent = Theme::new(true).color(Slot::Acc);
            assert!(buffer.content.iter().any(|cell| cell.fg == accent));
        }
    }
}

#[test]
fn field_anchors_follow_the_trace_path_only() {
    let raw = r#"{"metadata":{"message":{"role":"ignored"}},"traces":[{"nodes":[{"message":{"role":" tool\n  call ","name":"bash","content":"ok"}},{"message":{"role":"  "}},{"message":"text"},{"message":{"role":1}}]},{"nodes":[{"message":{"role":"assistant","content":"done"}}]}]}"#;
    let value: serde_json::Value = serde_json::from_str(raw).unwrap();
    let roles = display_fields(&value, 80)
        .into_iter()
        .filter_map(|line| line.message_role)
        .collect::<Vec<_>>();
    assert_eq!(roles, ["tool call", "assistant"]);
}

#[test]
fn inspector_wraps_at_the_width_it_is_drawn_at() {
    assert_eq!(inner_w(compute_layout(120, 32).inspector), 74);
}

#[test]
fn paging_moves_by_the_rows_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.jsonl");
    std::fs::write(&path, format!("{{\"a\":\"{}\"}}\n", "line\\n".repeat(200))).unwrap();
    let mut state = State::open(&path, false).unwrap();
    let before = render(&mut state, 120, 32);
    handle(&mut state, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    handle(
        &mut state,
        KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE),
    );
    let drawn = before
        .lines()
        .filter(|l| l.contains("line") && !l.contains("source line"))
        .count();
    assert_eq!(state.inspector_scroll, drawn);
}

const TRACE: &str = concat!(
    r#"{"run_id":"run-0001","status":"ok","latency_ms":48211,"usage":{"input_tokens":18342,"output_tokens":3057},"model":"agent-large","task":"fix flaky retry test","traces":[{"nodes":["#,
    r#"{"message":{"role":"system","content":"You are a coding agent."}},"#,
    r###"{"message":{"role":"user","content":"## Task\nThe `retry` test **fails**.\n\n- reproduce it"}},"###,
    r#"{"message":{"role":"assistant","content":"<plan><step id=\"1\">Run it</step></plan>"}},"#,
    r#"{"message":{"role":"tool","name":"bash","content":"--- FAIL: TestRetry (0.10s)\nFAIL"}},"#,
    r#"{"message":{"role":"assistant","content":"Fixed with one timestamp."}}]}]}"#
);

/// Opens records as a file and sizes the viewer; the temp dir lives as long
/// as the state.
fn open(color: bool, width: u16, height: u16, records: &[&str]) -> (tempfile::TempDir, State) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("traces.jsonl");
    std::fs::write(&path, records.join("\n") + "\n").unwrap();
    let mut state = State::open(&path, color).unwrap();
    (state.width, state.height) = (width, height);
    state.prepare();
    (dir, state)
}

fn press(state: &mut State, keys: &[&str]) {
    for key in keys {
        state.key(key);
    }
}

fn view(state: &mut State) -> String {
    render(state, state.width, state.height)
}

#[test]
fn footer_drops_hints_to_fit_the_width() {
    let (_dir, state) = open(false, 200, 32, &[TRACE]);
    let wide = state.footer(Theme::new(false), 200).to_string();
    assert!(
        wide.contains("q quit") && wide.contains("Tab focus"),
        "{wide}"
    );
    for w in [50, 64, 80] {
        for screen in [Screen::Fields, Screen::Raw] {
            let mut state = open(false, 200, 32, &[TRACE]).1;
            state.set_screen(screen);
            let footer = state.footer(Theme::new(false), w).to_string();
            assert!(footer.chars().count() <= w, "{screen:?} at {w}: {footer:?}");
            assert!(!footer.ends_with("   "), "{footer:?}");
        }
    }
}

#[test]
fn help_lists_the_screens_bindings() {
    let (_dir, mut state) = open(false, 120, 32, &[TRACE]);
    press(&mut state, &["?"]);
    let text = view(&mut state);
    assert!(text.contains("KEYS · FIELDS") && text.contains("Toggle Fields / Raw JSON"));
    assert!(text.contains("SEARCH MANUAL"), "{text}");
    press(&mut state, &["?", "r", "?"]);
    assert!(view(&mut state).contains("KEYS · RAW"));
}

#[test]
fn header_lights_the_current_screen_tab() {
    let (_dir, mut state) = open(false, 120, 32, &[TRACE]);
    for key in ["", "r", "r"] {
        press(&mut state, &[key]);
        let header = state.header(Theme::new(false), 120);
        for tab in keys::TABS {
            let lit = header.spans.iter().any(|span| {
                span.content.trim() == tab.tab()
                    && span
                        .style
                        .add_modifier
                        .contains(ratatui::style::Modifier::REVERSED)
            });
            assert_eq!(lit, tab == state.screen, "{:?} on {:?}", tab, state.screen);
        }
    }
}
