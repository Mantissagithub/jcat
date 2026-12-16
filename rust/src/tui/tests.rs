use super::columns::{Column, Metrics, Schema};
use super::fields::*;
use super::keys::Screen;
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
    state.screen = Screen::Fields;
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
    state.screen = Screen::Fields;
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
    state.screen = Screen::Fields;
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
    state.screen = Screen::Fields;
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
    state.screen = Screen::Fields;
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
    state.screen = Screen::Fields;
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
    state.screen = Screen::Fields;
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
    state.screen = Screen::Fields;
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
        state.screen = Screen::Fields;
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
    assert_eq!(
        inner_w(compute_layout(120, 32, Screen::Fields).inspector),
        74
    );
}

#[test]
fn paging_moves_by_the_rows_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.jsonl");
    std::fs::write(&path, format!("{{\"a\":\"{}\"}}\n", "line\\n".repeat(200))).unwrap();
    let mut state = State::open(&path, false).unwrap();
    state.screen = Screen::Fields;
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
        wide.contains("q quit") && wide.contains("Enter open"),
        "{wide}"
    );
    for w in [50, 64, 80] {
        for screen in [Screen::Overview, Screen::Fields, Screen::Raw] {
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
    assert!(view(&mut state).contains("Filter records by literal text"));
    press(&mut state, &["?", "f", "?"]);
    let text = view(&mut state);
    assert!(text.contains("KEYS · FIELDS") && text.contains("Toggle Fields / Raw JSON"));
    assert!(text.contains("SEARCH MANUAL"), "{text}");
    press(&mut state, &["?", "r", "?"]);
    assert!(view(&mut state).contains("KEYS · RAW"));
}

#[test]
fn header_lights_the_current_screen_tab() {
    let (_dir, mut state) = open(false, 120, 32, &[TRACE]);
    for key in ["", "f", "r", "r", "esc"] {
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

const PLAIN: &str = r#"{"status":"error","latency_ms":91550,"usage":{"input_tokens":26990,"output_tokens":4100},"task":"triage OOM in worker pool","error":"killed"}"#;

fn scan_all(state: &mut State) {
    while !state.agg.done {
        let chunk = columns::scan_chunk(&state.file, &state.entries, state.schema, state.scan_next)
            .unwrap();
        state.on_scan_chunk(chunk);
    }
}

/// The cells of the first screen row whose text contains needle.
fn row_with(state: &mut State, needle: &str) -> Vec<ratatui::buffer::Cell> {
    let (w, h) = (state.width, state.height);
    state.prepare();
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|frame| draw(frame, state)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buffer[(x, y)].clone()).collect::<Vec<_>>())
        .find(|cells| {
            cells
                .iter()
                .map(|c| c.symbol())
                .collect::<String>()
                .contains(needle)
        })
        .unwrap_or_default()
}

#[test]
fn overview_paints_before_the_scan_finishes() {
    let (_dir, mut state) = open(false, 120, 32, &[TRACE, PLAIN]);
    let text = view(&mut state);
    for want in [
        "scanning 0%",
        "fix flaky retry test",
        "48.2s",
        "18.3k",
        "✕ triage OOM in worker pool",
    ] {
        assert!(
            text.contains(want),
            "first paint is missing {want:?}:\n{text}"
        );
    }
    scan_all(&mut state);
    let text = view(&mut state);
    for want in [
        "1 ok",
        "1 error 50%",
        "latency p50",
        "p95",
        "tokens 45.3k in  7.2k out",
        "model agent-large",
    ] {
        assert!(
            text.contains(want),
            "stats strip is missing {want:?}:\n{text}"
        );
    }
    assert!(!text.contains("scanning"));
}

#[test]
fn overview_summary_previews_the_selected_record() {
    let (_dir, mut state) = open(false, 120, 32, &[TRACE, PLAIN]);
    let text = view(&mut state);
    for want in [
        "run-0001",
        "conversation",
        "5 messages",
        "1 system",
        "4 tool · bash",
        "Task · The retry test fails.",
    ] {
        assert!(
            text.contains(want),
            "trace summary is missing {want:?}:\n{text}"
        );
    }
    press(&mut state, &["j"]);
    let text = view(&mut state);
    for want in ["record 2", "fields", "error", "killed"] {
        assert!(
            text.contains(want),
            "plain summary is missing {want:?}:\n{text}"
        );
    }
    assert!(!text.contains("conversation") && !text.contains("open chat"));
}

#[test]
fn overview_marks_the_slowest_rows() {
    let records = (1..=12)
        .map(|i| {
            format!(
                r#"{{"status":"ok","latency_ms":{},"task":"task {i:02}"}}"#,
                i * 1000
            )
        })
        .collect::<Vec<_>>();
    let records = records.iter().map(String::as_str).collect::<Vec<_>>();
    let (_dir, mut state) = open(true, 120, 32, &records);
    scan_all(&mut state);
    let slow = Theme::new(true).color(Slot::Tool);
    assert!(row_with(&mut state, "task 12").iter().any(|c| c.fg == slow));
    assert!(!row_with(&mut state, "task 05").iter().any(|c| c.fg == slow));
}

#[test]
fn overview_filter_narrows_the_table() {
    let (_dir, mut state) = open(false, 120, 32, &[TRACE, PLAIN]);
    state.left_query = Some("OOM".into());
    state.apply_filter();
    let text = view(&mut state);
    assert!(
        !text.contains("fix flaky retry test") && text.contains("1/2 /OOM"),
        "{text}"
    );
    assert!(text.contains("1 of 2 records match /OOM"), "{text}");
    press(&mut state, &["esc"]);
    assert_eq!(state.visible.len(), 2);
    assert_eq!(state.screen, Screen::Overview);
}

#[test]
fn overview_names_the_title_column_after_its_field() {
    let (_dir, mut state) = open(
        false,
        120,
        32,
        &[
            r#"{"level":"info","event":"service_started"}"#,
            r#"{"level":"error","event":"upstream_timeout"}"#,
        ],
    );
    let text = view(&mut state);
    assert!(
        text.contains(" #   event") && text.contains("service_started"),
        "{text}"
    );
}

#[test]
fn screen_keys_from_the_overview() {
    let (_dir, mut state) = open(false, 120, 32, &[TRACE, PLAIN]);
    for (key, want) in [
        ("r", Screen::Raw),
        ("r", Screen::Fields),
        ("esc", Screen::Overview),
        ("f", Screen::Fields),
        ("esc", Screen::Overview),
        ("c", Screen::Chat),
        ("r", Screen::Raw),
        ("c", Screen::Chat),
        ("esc", Screen::Overview),
        ("enter", Screen::Chat),
        ("esc", Screen::Overview),
        ("j", Screen::Overview),
        ("enter", Screen::Fields),
        ("esc", Screen::Overview),
    ] {
        press(&mut state, &[key]);
        assert_eq!(state.screen, want, "after {key:?}");
    }
    assert_eq!(state.selected, 1);
}

#[test]
fn esc_clears_the_focused_search_before_leaving() {
    let (_dir, mut state) = open(false, 120, 32, &[TRACE]);
    press(&mut state, &["f", "tab"]);
    state.right_query = Some("retry".into());
    state.rebuild_search_lines();
    press(&mut state, &["esc"]);
    assert!(state.right_query.is_none() && state.screen == Screen::Fields);
    press(&mut state, &["esc"]);
    assert_eq!(state.screen, Screen::Overview);
}

#[test]
fn no_colour_shows_status_as_glyphs() {
    let none = r#"{"status":"pending","task":"waiting"}"#;
    let (_dir, mut state) = open(false, 120, 32, &[TRACE, PLAIN, none]);
    let text = view(&mut state);
    assert!(text.contains("● fix flaky retry test"), "{text}");
    assert!(text.contains("✕ triage OOM"), "{text}");
    assert!(text.contains("· waiting"), "{text}");
}

fn detected(records: &[&str]) -> Schema {
    let (_dir, state) = open(false, 120, 32, records);
    state.schema
}

#[test]
fn detect_schema_picks_the_first_candidate_that_decodes() {
    use Column::*;
    type Case<'a> = (&'a str, &'a [&'a str], &'a [(Column, &'a str)]);
    let cases: &[Case] = &[
        (
            "agent trace",
            &[TRACE],
            &[
                (Status, "status"),
                (Title, "task"),
                (Latency, "latency_ms"),
                (TokensIn, "usage.input_tokens"),
                (TokensOut, "usage.output_tokens"),
                (Model, "model"),
                (Id, "run_id"),
            ],
        ),
        (
            "object message is not a title",
            &[r#"{"message":{"role":"user"},"summary":"short"}"#],
            &[(Title, "summary")],
        ),
        (
            "field on a later record",
            &[
                r#"{"event":"a"}"#,
                r#"{"event":"b","level":"warn","duration":"1.5s"}"#,
            ],
            &[(Title, "event"), (Status, "level"), (Latency, "duration")],
        ),
        (
            "higher priority wins across records",
            &[r#"{"name":"n"}"#, r#"{"task":"t"}"#],
            &[(Title, "task")],
        ),
        (
            "bool status",
            &[r#"{"ok":false,"tokens":12}"#],
            &[(Status, "ok"), (TokensIn, "tokens")],
        ),
        (
            "error presence",
            &[r#"{"error":null}"#, r#"{"error":"boom"}"#],
            &[(Status, "error")],
        ),
        (
            "nothing recognised",
            &[r#"{"foo":1}"#, "[1,2]", "not json"],
            &[],
        ),
    ];
    for (name, records, want) in cases {
        let schema = detected(records);
        for c in [Status, Title, Latency, TokensIn, TokensOut, Model, Time, Id] {
            let expected = want
                .iter()
                .find(|(col, _)| *col == c)
                .map(|(_, p)| p.to_string());
            assert_eq!(schema.chosen(c), expected, "{name}: {c:?}");
        }
        assert_eq!(schema.has_table(), !want.is_empty(), "{name}");
    }
}

#[test]
fn extract_decodes_units_and_status() {
    let schema = detected(&[r#"{"status":"ok","duration":"1s","task":"t"}"#]);
    for (raw, status, latency, title) in [
        (
            r#"{"status":"FAILED","duration":250,"task":"a  b"}"#,
            columns::Status::Error,
            Some(250.0),
            Some("a b"),
        ),
        (
            r#"{"status":"ok","duration":"1.5s"}"#,
            columns::Status::Ok,
            Some(1500.0),
            None,
        ),
        (
            r#"{"status":"warn","duration":null}"#,
            columns::Status::None,
            None,
            None,
        ),
        ("{}", columns::Status::None, None, None),
        ("{bad", columns::Status::None, None, None),
    ] {
        let cells = columns::extract(raw.as_bytes(), schema);
        let m = Metrics::of(&cells);
        assert_eq!(m.status, status, "{raw}");
        assert_eq!(m.latency_ms, latency, "{raw}");
        assert_eq!(
            cells.get(Column::Title).map(|c| c.text.as_str()),
            title,
            "{raw}"
        );
    }
}

#[test]
fn latency_histogram_quantiles_stay_within_bucket_width() {
    let mut h = columns::LatencyHistogram::default();
    for i in 1..=1000 {
        h.add((i * 10) as f32);
    }
    for (q, want) in [(0.5, 5010.0), (0.95, 9510.0)] {
        let got = f64::from(h.quantile(q));
        assert!(
            (want * 0.97..=want * 1.03).contains(&got),
            "p{} = {got}",
            q * 100.0
        );
    }
}

#[test]
fn scan_chunks_merge_once_and_in_order() {
    let n = columns::SCAN_CHUNK_RECORDS + 500;
    let records = (0..n)
        .map(|i| {
            let status = if i % 10 == 0 { "error" } else { "ok" };
            format!(r#"{{"status":"{status}","latency_ms":{},"usage":{{"input_tokens":2,"output_tokens":1}},"task":"t{i}"}}"#, i + 1)
        })
        .collect::<Vec<_>>();
    let records = records.iter().map(String::as_str).collect::<Vec<_>>();
    let (_dir, mut state) = open(false, 120, 32, &records);
    assert_eq!(
        state.metrics[0].status,
        columns::Status::Error,
        "visible rows have metrics before the scan"
    );
    assert_eq!(state.metrics[1].status, columns::Status::Ok);
    let first = columns::scan_chunk(&state.file, &state.entries, state.schema, 0).unwrap();
    let second =
        columns::scan_chunk(&state.file, &state.entries, state.schema, first.rows.len()).unwrap();
    let first_again = columns::scan_chunk(&state.file, &state.entries, state.schema, 0).unwrap();
    state.on_scan_chunk(second);
    assert_eq!(
        state.agg.scanned, 0,
        "a chunk arriving before its predecessor is ignored"
    );
    let first_len = first.rows.len();
    state.on_scan_chunk(first);
    state.on_scan_chunk(first_again);
    assert_eq!(state.agg.scanned, first_len);
    assert!(!state.agg.done);
    scan_all(&mut state);
    assert_eq!(state.agg.scanned, n);
    assert_eq!(state.agg.errors, n.div_ceil(10));
    assert_eq!(state.agg.tokens_in, 2 * n as u64);
    let p95 = state.agg.latency.quantile(0.95);
    assert!((2350.0..=2500.0).contains(&p95), "p95 = {p95}");
}

#[test]
fn chat_shows_the_conversation_with_system_folded() {
    let (_dir, mut state) = open(false, 120, 32, &[TRACE, PLAIN]);
    press(&mut state, &["enter"]);
    let text = view(&mut state);
    for want in [
        "fix flaky retry test",
        "run-0001",
        "▸ SYSTEM  You are a coding agent.",
        "USER",
        "2/5",
        "• reproduce it",
        "TOOL  bash",
        "--- FAIL: TestRetry (0.10s)",
        "<plan>",
        "outline",
        "share by length",
        "agent-large",
    ] {
        assert!(text.contains(want), "chat is missing {want:?}:\n{text}");
    }
    assert!(
        !text.contains("## Task"),
        "Markdown should be rendered:\n{text}"
    );
    press(&mut state, &["space"]);
    let text = view(&mut state);
    assert!(
        !text.contains("▸ SYSTEM") && text.contains("┃ You are a coding agent."),
        "{text}"
    );
}

#[test]
fn chat_brackets_move_between_messages() {
    let (_dir, mut state) = open(false, 120, 32, &[TRACE]);
    press(&mut state, &["c", "]", "]", "]"]);
    assert!(
        view(&mut state).contains("▏┃ 4  tool·bash"),
        "{}",
        view(&mut state)
    );
    press(&mut state, &["["]);
    assert!(view(&mut state).contains("▏┃ 3  assistant"));
    press(&mut state, &["j", "j"]);
    let text = render(&mut state, 140, 40);
    assert_eq!(
        state.chat.cursor.msg, 2,
        "resizing lost the current message"
    );
    assert!(text.contains("▏┃ 3  assistant"));
    press(&mut state, &["f"]);
    assert_eq!(state.screen, Screen::Fields);
    assert!(
        view(&mut state).contains("Message 3/5 · assistant"),
        "{}",
        view(&mut state)
    );
}

#[test]
fn chat_record_keys_and_placeholder() {
    let (_dir, mut state) = open(false, 120, 32, &[TRACE, PLAIN, TRACE]);
    press(&mut state, &["enter", "]", "J"]);
    let text = view(&mut state);
    assert_eq!(state.selected, 1);
    assert!(
        text.contains("no trace messages · f fields · r raw"),
        "{text}"
    );
    assert!(text.contains("triage OOM in worker pool"), "{text}");
    press(&mut state, &["J"]);
    assert_eq!(state.selected, 2);
    assert_eq!(
        state.chat.cursor.msg, 0,
        "a new record opens at its first message"
    );
    assert!(
        view(&mut state).contains("▸ SYSTEM"),
        "folds reset on a new record"
    );
    press(&mut state, &["K", "K"]);
    assert_eq!((state.selected, state.screen), (0, Screen::Chat));
    press(&mut state, &["esc"]);
    assert_eq!((state.selected, state.screen), (0, Screen::Overview));
}

#[test]
fn chat_hides_the_outline_on_narrow_terminals() {
    let (_dir, mut state) = open(false, 99, 30, &[TRACE]);
    press(&mut state, &["c"]);
    let text = view(&mut state);
    assert!(!text.contains("outline") && text.contains("USER"), "{text}");
}

#[test]
fn chat_scroll_stays_inside_the_conversation() {
    let (_dir, mut state) = open(false, 120, 32, &[TRACE]);
    press(&mut state, &["c", "k", "pgup"]);
    assert_eq!(state.chat.cursor, view_chat::ChatCursor::default());
    press(&mut state, &["end", "pgdown", "pgdown", "j"]);
    assert_eq!(state.chat.cursor.msg, 4);
    assert!(view(&mut state).contains("5/5"));
    press(&mut state, &["home"]);
    assert_eq!(state.chat.cursor, view_chat::ChatCursor::default());
}

#[test]
fn every_screen_fits_the_terminal() {
    let long = format!(
        r#"{{"key_{}":"{}","n":{}}}"#,
        "k".repeat(90),
        "value ".repeat(60),
        "9".repeat(150)
    );
    for (w, h) in [(120, 32), (80, 24), (60, 12)] {
        let (_dir, mut state) = open(true, w, h, &[&long, TRACE]);
        for keys in [
            &[][..],
            &["c"],
            &["c", "J"],
            &["r"],
            &["r", "tab", "l"],
            &["?"],
        ] {
            press(&mut state, keys);
            let text = view(&mut state);
            assert_eq!(text.lines().count(), h as usize, "{w}x{h} after {keys:?}");
        }
    }
}
