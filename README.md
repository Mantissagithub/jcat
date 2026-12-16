<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/jcat-logo-dark.png">
    <img alt="jcat" src="assets/jcat-logo.png" width="280">
  </picture>
</h1>

<p align="center">
  <a href="assets/jcat.mp4"><img alt="jcat rendering Markdown and XML inside a JSONL trace, then jumping between messages" src="assets/jcat-demo.gif" width="720"></a>
  <br>
  <a href="assets/jcat.mp4">Watch the full video (45 s)</a>
</p>

Read-only JSONL trace viewer. The Go implementation is the main package and uses Bubble Tea, Huh, and Lip Gloss. On a terminal, a named file opens in an interactive viewer. Pipes, stdin, and redirected output use the streaming formatter.

## Download v0.1.0

| Platform | Download |
| --- | --- |
| Linux x86-64 | [jcat-v0.1.0-linux-x86_64.tar.gz](https://github.com/Mantissagithub/jcat/releases/download/v0.1.0/jcat-v0.1.0-linux-x86_64.tar.gz) |
| Apple Silicon macOS | [jcat-v0.1.0-macos-arm64.tar.gz](https://github.com/Mantissagithub/jcat/releases/download/v0.1.0/jcat-v0.1.0-macos-arm64.tar.gz) |

Each archive includes the Rust binary (`jcat`), the Go binary (`jgcat`), and `sample.jsonl`. You can run either binary without installing Go or Rust.

Download [SHA256SUMS](https://github.com/Mantissagithub/jcat/releases/download/v0.1.0/SHA256SUMS) alongside your archive. From that directory, set `archive` to the filename you downloaded and verify it before extracting:

```sh
archive=jcat-v0.1.0-linux-x86_64.tar.gz
# On macOS, use archive=jcat-v0.1.0-macos-arm64.tar.gz instead.
grep -F "  $archive" SHA256SUMS | shasum -a 256 -c
tar -xzf "$archive"
./jcat sample.jsonl
```

Use `./jgcat sample.jsonl` to try the Go viewer. To run either from any directory, put the binaries in a directory on your `PATH`. See the [v0.1.0 release notes](https://github.com/Mantissagithub/jcat/releases/tag/v0.1.0) for the feature list.

## Build and usage

```sh
go test ./...
go vet ./...
go build -trimpath -ldflags '-s -w' -o jcat-go .
./jcat-go sample.jsonl
```

`--plain` forces formatter mode; `--interactive` requires a named file and terminal input/output. In the inspector, `/` searches the focused pane, `Enter` applies a record filter, `Tab` changes focus, and `r` toggles fields/raw JSON. `j`/`k` or arrows navigate, `n`/`N` visit matches, `?` opens help, and `q` exits. Search is case-insensitive literal text.

Both viewers open on an overview. A stats strip shows ok and error counts, latency p50/p95, and token totals, and fills in while a background scan reads the file. The record table detects status, title, latency, and token columns from common field names such as `status`, `level`, `task`, `event`, `latency_ms`, `duration_ms`, and `usage.input_tokens`. Error records are red and the slowest ones amber. The right pane summarizes the selected record. Press `Enter` to open a record: traces open as a chat, and other records open in the fields inspector. Press `c`, `f`, or `r` to switch between chat, fields, and raw JSON, and `Esc` to go back.

`jcat` (Rust):

<img alt="jcat (Rust) overview: stats strip, record table with status dots and latency bars, and a summary of the selected trace" src="assets/jcat-overview.png" width="720">

`jgcat` (Go):

<img alt="jgcat (Go) overview: stats strip, record table with status dots and latency bars, and a summary of the selected trace" src="assets/jgcat-overview.png" width="720">

In chat, each message is a block coloured by role. `[` and `]` move between messages, `space` folds the current one, and `J`/`K` move to the next or previous record. System prompts start folded. An outline pane lists the messages and the run's stats.

`jcat` (Rust):

<img alt="jcat (Rust) chat view: a trace shown as role-coloured messages with an outline and run stats" src="assets/jcat-chat.png" width="720">

`jgcat` (Go):

<img alt="jgcat (Go) chat view: a trace shown as role-coloured messages with an outline and run stats" src="assets/jgcat-chat.png" width="720">

Both implementations render Markdown and XML inside JSONL string fields in the inspector. Fields with recognizable Markdown syntax show formatted headings, emphasis, lists, and code. Fields containing XML show highlighted tags and indented elements, with mixed text and `xml:space` preserved. Press `r` to inspect the original strings in raw JSON.

For traces with messages at `traces[].nodes[].message`, press `]` or `[` in Fields view to jump to the next or previous message. The inspector header shows the current message number and role. `j` and `k` scroll within the inspector or select records, depending on which pane has focus.

The Rust Ratatui implementation is available in [`rust/`](rust/). Build and run it with:

```sh
cargo test --manifest-path rust/Cargo.toml
cargo build --release --manifest-path rust/Cargo.toml
./rust/target/release/jcat sample.jsonl
```

After local setup, `jcat` runs Rust and `jgcat` runs Go. Formatter mode preserves object order and number precision, skips blank lines while retaining physical line numbers, and reports malformed JSON with its source line.
