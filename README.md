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

Read-only JSONL trace viewer. The Go implementation is the main package and uses Bubble Tea, Huh, and Lip Gloss. On a terminal, a named file opens in a two-pane record and field inspector. Pipes, stdin, and redirected output use the streaming formatter.

## Download

Get the archive for Linux x86-64 or Apple Silicon macOS from [GitHub Releases](https://github.com/Mantissagithub/jcat/releases/latest). Each archive includes the Rust binary (`jcat`), the Go binary (`jgcat`), and `sample.jsonl`. Extract the archive and try either viewer from a terminal:

```sh
./jcat sample.jsonl
./jgcat sample.jsonl
```

To run them from any directory, put the binaries in a directory on your `PATH`. Release checksums are listed in `SHA256SUMS`.

## Build and usage

```sh
go test ./...
go vet ./...
go build -trimpath -ldflags '-s -w' -o jcat-go .
./jcat-go sample.jsonl
```

`--plain` forces formatter mode; `--interactive` requires a named file and terminal input/output. In the inspector, `/` searches the focused pane, `Enter` applies a record filter, `Tab` changes focus, and `r` toggles fields/raw JSON. `j`/`k` or arrows navigate, `n`/`N` visit matches, `?` opens help, and `q` exits. Search is case-insensitive literal text.

Both implementations render Markdown and XML inside JSONL string fields in the inspector. Fields with recognizable Markdown syntax show formatted headings, emphasis, lists, and code. Fields containing XML show highlighted tags and indented elements, with mixed text and `xml:space` preserved. Press `r` to inspect the original strings in raw JSON.

For traces with messages at `traces[].nodes[].message`, press `]` or `[` in Fields view to jump to the next or previous message. The inspector header shows the current message number and role. `j` and `k` scroll within the inspector or select records, depending on which pane has focus.

The Rust Ratatui implementation is available in [`rust/`](rust/). Build and run it with:

```sh
cargo test --manifest-path rust/Cargo.toml
cargo build --release --manifest-path rust/Cargo.toml
./rust/target/release/jcat sample.jsonl
```

After local setup, `jcat` runs Rust and `jgcat` runs Go. Formatter mode preserves object order and number precision, skips blank lines while retaining physical line numbers, and reports malformed JSON with its source line.
