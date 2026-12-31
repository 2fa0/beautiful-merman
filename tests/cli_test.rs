//! The CLI's JSON/NDJSON modes and its file mode.

#![cfg(feature = "cli")]

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A per-test directory that cleans itself up.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("nsh-mermaid-cli-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temporary directory");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, contents).expect("write input");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_nsh-mermaid-cli"))
}

fn run(args: &[&str]) -> Output {
    cli()
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run nsh-mermaid-cli")
}

fn run_with_input(args: &[&str], input: &str) -> Output {
    let mut child = cli()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn nsh-mermaid-cli");
    // The write's `stdin` handle is dropped at once, closing the pipe to end one-shot mode.
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("write input");
    child.wait_with_output().expect("cli output")
}

/// Waits for `child` to exit, killing it if `limit` passes first: a mode that reads stdin
/// although it rejected the arguments would hang here instead of failing the assertion.
fn wait_with_deadline(child: &mut Child, limit: Duration) -> ExitStatus {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait().expect("try_wait") {
            return status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the process was still running after {limit:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn take_stdout(child: &mut Child) -> String {
    let mut text = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        stdout.read_to_string(&mut text).expect("read stdout");
    }
    text
}

fn take_stderr(child: &mut Child) -> String {
    let mut text = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        stderr.read_to_string(&mut text).expect("read stderr");
    }
    text
}

/// The field names of a response, sorted, for shape assertions.
fn field_names(response: &serde_json::Value) -> Vec<String> {
    let mut names: Vec<String> = response
        .as_object()
        .expect("JSON object")
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn worker_replies_to_invalid_utf8_without_dropping_later_requests() {
    let mut worker = cli()
        .arg("--worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn worker");
    let mut stdin = worker.stdin.take().expect("stdin");
    stdin
        .write_all(
            b"{\"id\":1,\"code\":\"graph LR; A-->B\"}\n\xff\n{\"id\":2,\"code\":\"graph LR; A-->B\"}\n",
        )
        .expect("write requests");
    drop(stdin);

    let output = worker.wait_with_output().expect("worker output");
    assert!(output.status.success());
    let replies = String::from_utf8(output.stdout).expect("utf-8 replies");
    let replies: Vec<serde_json::Value> = replies
        .lines()
        .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
        .collect();
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["id"], 1);
    assert_eq!(replies[0]["ok"], true);
    assert_eq!(replies[1]["ok"], false);
    assert!(
        replies[1]["error"]
            .as_str()
            .expect("error string")
            .contains("Invalid JSON request")
    );
    assert_eq!(replies[2]["id"], 2);
    assert_eq!(replies[2]["ok"], true);
}

/// The raw reply lines, for assertions that must not round-trip through a float.
fn worker_raw_lines(requests: &[&str]) -> Vec<String> {
    let mut worker = cli()
        .arg("--worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn worker");
    let mut stdin = worker.stdin.take().expect("stdin");
    for request in requests {
        stdin.write_all(request.as_bytes()).expect("write request");
        stdin.write_all(b"\n").expect("newline");
    }
    drop(stdin);
    let output = worker.wait_with_output().expect("worker output");
    assert!(output.status.success(), "{}", stderr(&output));
    String::from_utf8(output.stdout)
        .expect("utf-8 replies")
        .lines()
        .map(str::to_owned)
        .collect()
}

fn worker_requests(requests: &[&str]) -> Vec<serde_json::Value> {
    let mut worker = cli()
        .arg("--worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn worker");
    let mut stdin = worker.stdin.take().expect("stdin");
    for request in requests {
        stdin.write_all(request.as_bytes()).expect("write request");
        stdin.write_all(b"\n").expect("newline");
    }
    drop(stdin);
    let output = worker.wait_with_output().expect("worker output");
    assert!(output.status.success(), "{}", stderr(&output));
    String::from_utf8(output.stdout)
        .expect("utf-8 replies")
        .lines()
        .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
        .collect()
}

#[test]
fn strict_mode_reports_an_unknown_theme_and_keeps_serving() {
    let replies = worker_requests(&[
        r#"{"id":1,"code":"flowchart LR\nA-->B","theme":"typo"}"#,
        r#"{"id":2,"code":"flowchart LR\nA-->B","theme":"typo","strict":true}"#,
        r#"{"id":3,"code":"flowchart LR\nA-->B","theme":"tokyo-night"}"#,
    ]);

    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["ok"], true, "default mode still falls back");
    assert_eq!(
        replies[0].get("errorCode"),
        None,
        "0.3.0 shape is unchanged"
    );

    assert_eq!(replies[1]["id"], 2);
    assert_eq!(replies[1]["ok"], false);
    assert_eq!(replies[1]["errorCode"], "unknown_theme");
    assert!(
        replies[1]["error"]
            .as_str()
            .expect("error string")
            .contains("typo")
    );

    assert_eq!(replies[2]["id"], 3, "the next request is served");
    assert_eq!(replies[2]["ok"], true);
}

#[test]
fn strict_mode_adds_a_parse_code_and_position() {
    let replies = worker_requests(&[
        r#"{"id":1,"code":"flowchart LR\n  A[broken\n","strict":true}"#,
        r#"{"id":2,"code":"\n\nflowchart LR\n  A[broken\n","strict":true}"#,
        r#"{"id":3,"code":"flowchart LR\r\n  A[broken\r\n","strict":true}"#,
        r#"{"id":4,"code":"flowchart LR\n  A[中文标签\n","strict":true}"#,
        r#"{"id":5,"code":"flowchart LR\n  A[&amp; broken\n","strict":true}"#,
        r#"{"id":6,"code":"flowchart LR\n  A[broken\n"}"#,
    ]);

    // A plain broken label: line 2, column 4 of what the caller wrote.
    assert_eq!(replies[0]["ok"], false);
    assert!(
        replies[0]["errorCode"]
            .as_str()
            .expect("error code")
            .contains("parse"),
        "{}",
        replies[0]
    );
    assert_eq!(replies[0]["line"], 2);
    assert_eq!(replies[0]["column"], 4);

    // Leading blank lines move the line but not the column: the user's editor starts at 1.
    assert_eq!(replies[1]["line"], 4, "{}", replies[1]);
    assert_eq!(replies[1]["column"], 4, "{}", replies[1]);

    // CRLF sources keep the same position as their LF twins.
    assert_eq!(replies[2]["line"], 2, "{}", replies[2]);
    assert_eq!(replies[2]["column"], 4, "{}", replies[2]);

    // A multiline source with Chinese text keeps character-accurate columns.
    assert_eq!(replies[3]["line"], 2);
    assert_eq!(replies[3]["column"], 4);

    // An entity in the label makes the decoded retry differ, but the failing parse is the one
    // on the caller's own text, so the position still maps.
    assert_eq!(replies[4]["ok"], false);
    assert!(replies[4]["errorCode"].is_string());
    assert_eq!(replies[4]["line"], 2, "{}", replies[4]);
    assert_eq!(replies[4]["column"], 4, "{}", replies[4]);

    // Without `strict`, the failure keeps the 0.3.0 shape.
    assert_eq!(replies[5]["ok"], false);
    assert_eq!(replies[5].get("errorCode"), None);
    assert_eq!(replies[5].get("line"), None);
}

#[test]
fn a_worker_flag_with_a_value_fails_before_reading_stdin() {
    for arg in ["--worker=true", "--worker=1"] {
        let mut child = cli()
            .arg(arg)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn cli");
        // Held open for the whole run: a rejected argument must not wait for request input.
        let stdin = child.stdin.take().expect("stdin");
        let status = wait_with_deadline(&mut child, Duration::from_secs(10));
        drop(stdin);

        assert!(!status.success(), "`{arg}` must exit non-zero");
        let stdout = take_stdout(&mut child);
        assert!(stdout.is_empty(), "`{arg}` writes no response: {stdout}");
        let stderr = take_stderr(&mut child);
        assert!(
            stderr.contains("--worker"),
            "`{arg}` explains itself: {stderr}"
        );
    }
}

#[test]
fn a_worker_replies_line_by_line_while_stdin_stays_open() {
    let mut child = cli()
        .arg("--worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn worker");
    let mut stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");

    // Reads on a second thread so an idle worker fails an assertion instead of hanging.
    let (lines, received) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) if lines.send(line).is_err() => break,
                Ok(_) => {}
            }
        }
    });

    for request in [
        r#"{"id":1,"code":"flowchart LR\nA-->B"}"#,
        r#"{"id":2,"code":"flowchart LR\nB-->C"}"#,
    ] {
        writeln!(stdin, "{request}").expect("write request");
        stdin.flush().expect("flush request");
    }

    for expected in [1, 2] {
        let line = received
            .recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|_| {
                panic!("worker must answer request {expected} before stdin closes")
            });
        let reply: serde_json::Value = serde_json::from_str(&line).expect("one JSON object");
        assert_eq!(reply["id"], expected, "{reply}");
        assert_eq!(reply["ok"], true, "{reply}");
    }

    drop(stdin);
    let status = wait_with_deadline(&mut child, Duration::from_secs(10));
    assert!(status.success());
}

#[test]
fn worker_preserves_64_bit_ids_and_keeps_serving() {
    let replies = worker_raw_lines(&[
        r#"{"id":18446744073709551617,"code":""}"#,
        r#"{"id":18446744073709551618,"code":""}"#,
        r#"{"id":18446744073709551617,"code":"flowchart LR\n  A[broken"}"#,
        r#"{"id":"18446744073709551617","code":"flowchart LR\nA-->B"}"#,
        r#"{"id":3,"code":"flowchart LR\nA-->B"}"#,
    ]);

    // Adjacent 64-bit ids stay distinct: a float round-trip used to merge them into one value.
    assert!(
        replies[0].contains("\"id\":18446744073709551617"),
        "{}",
        replies[0]
    );
    assert!(
        replies[1].contains("\"id\":18446744073709551618"),
        "{}",
        replies[1]
    );
    assert_ne!(replies[0], replies[1]);
    // A failing request keeps its id too, and the worker serves the next line.
    assert!(
        replies[2].contains("\"id\":18446744073709551617"),
        "{}",
        replies[2]
    );
    assert!(replies[2].contains("\"ok\":false"), "{}", replies[2]);
    // A string id stays a string.
    assert!(
        replies[3].contains("\"id\":\"18446744073709551617\""),
        "{}",
        replies[3]
    );
    assert!(replies[4].contains("\"id\":3"), "{}", replies[4]);
    assert!(replies[4].contains("\"ok\":true"), "{}", replies[4]);
}

#[test]
fn invalid_utf8_is_one_json_error_in_both_modes() {
    // One-shot mode reads bytes now: the same input the worker already survived.
    let mut child = cli()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn one-shot");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"\xff")
        .expect("write bytes");
    let output = child.wait_with_output().expect("one-shot output");
    assert!(output.status.success(), "{}", stderr(&output));
    let reply: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("one JSON object, not an empty reply");
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["errorCode"], "invalid_json");

    // Worker mode: same bytes, then a request it can serve.
    let mut worker = cli()
        .arg("--worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn worker");
    let mut stdin = worker.stdin.take().expect("stdin");
    stdin.write_all(b"\xff\n").expect("invalid bytes");
    stdin
        .write_all(b"{\"id\":9,\"code\":\"flowchart LR\\nA-->B\"}\n")
        .expect("valid request");
    drop(stdin);
    let output = worker.wait_with_output().expect("worker output");
    let lines: Vec<&str> = std::str::from_utf8(&output.stdout)
        .expect("utf-8 replies")
        .lines()
        .collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("\"invalid_json\""), "{}", lines[0]);
    assert!(lines[1].contains("\"id\":9"), "{}", lines[1]);
    assert!(lines[1].contains("\"ok\":true"), "{}", lines[1]);
}

#[test]
fn the_response_shape_matches_the_documented_compatibility_promise() {
    let valid = r#"{"code":"flowchart LR\nA-->B"}"#;
    let missing_code = r#"{"id":7}"#;
    let broken = "{";

    // A request 0.3.0 could decode keeps its exact 0.3.0 shape: no `errorCode`, no position.
    let reply: serde_json::Value =
        serde_json::from_slice(&run_with_input(&[], valid).stdout).expect("one-shot reply");
    assert_eq!(field_names(&reply), ["dataUri", "height", "ok", "width"]);

    // A request that cannot be decoded gets the new, documented field on top of `ok`/`error`.
    for input in [missing_code, broken] {
        let reply: serde_json::Value =
            serde_json::from_slice(&run_with_input(&[], input).stdout).expect("one-shot reply");
        assert_eq!(field_names(&reply), ["error", "errorCode", "ok"], "{input}");
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["errorCode"], "invalid_json");
    }

    // Worker mode reports the same shapes, one line per request.
    let replies = worker_requests(&[valid, missing_code, broken]);
    assert_eq!(replies.len(), 3);
    assert_eq!(
        field_names(&replies[0]),
        ["dataUri", "height", "ok", "width"]
    );
    for reply in &replies[1..] {
        assert_eq!(field_names(reply), ["error", "errorCode", "ok"], "{reply}");
        assert_eq!(reply["errorCode"], "invalid_json");
    }
}

#[test]
fn render_writes_an_svg_file() {
    let dir = TempDir::new("svg");
    let input = dir.write("diagram.mmd", "flowchart LR\n  A[Start] --> B[Done]\n");
    let output_path = dir.path().join("diagram.svg");

    let output = run(&[
        "render",
        input.to_str().unwrap(),
        "-o",
        output_path.to_str().unwrap(),
    ]);

    assert!(output.status.success(), "{}", stderr(&output));
    let svg = std::fs::read_to_string(&output_path).expect("svg file");
    assert!(svg.starts_with("<svg"), "writes SVG markup: {svg:.40}");
    assert!(output.stdout.is_empty(), "file mode prints no JSON");
}

#[test]
fn render_rejects_any_scale_for_svg_output() {
    for scale in ["1", "1.0", "2"] {
        let dir = TempDir::new(&format!("svg-scale-{scale}"));
        let input = dir.write("diagram.mmd", "flowchart LR\n  A --> B\n");
        let output_path = dir.path().join("diagram.svg");

        let output = run(&[
            "render",
            input.to_str().unwrap(),
            "-o",
            output_path.to_str().unwrap(),
            "--scale",
            scale,
        ]);

        assert!(!output.status.success(), "`--scale {scale}` must fail");
        assert!(
            stderr(&output).contains("only applies to PNG"),
            "{}",
            stderr(&output)
        );
        assert!(!output_path.exists(), "`--scale {scale}` writes nothing");
    }
}

#[cfg(feature = "png")]
#[test]
fn a_png_without_scale_matches_an_explicit_scale_of_one() {
    let dir = TempDir::new("png-default-scale");
    let input = dir.write("diagram.mmd", "flowchart LR\n  A --> B\n");
    let implicit = dir.path().join("implicit.png");
    let explicit = dir.path().join("explicit.png");

    let output = run(&[
        "render",
        input.to_str().unwrap(),
        "-o",
        implicit.to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{}", stderr(&output));

    let output = run(&[
        "render",
        input.to_str().unwrap(),
        "-o",
        explicit.to_str().unwrap(),
        "--scale",
        "1",
    ]);
    assert!(output.status.success(), "{}", stderr(&output));

    assert_eq!(png_size(&implicit), png_size(&explicit));
}

#[test]
fn render_refuses_to_overwrite_an_existing_file() {
    let dir = TempDir::new("overwrite");
    let input = dir.write("diagram.mmd", "flowchart LR\n  A --> B\n");
    let output_path = dir.path().join("diagram.svg");
    std::fs::write(&output_path, "keep me").expect("existing output");

    let output = run(&[
        "render",
        input.to_str().unwrap(),
        "-o",
        output_path.to_str().unwrap(),
    ]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("already exists"));
    assert_eq!(
        std::fs::read_to_string(&output_path).expect("existing output"),
        "keep me",
        "the existing file is untouched"
    );
}

#[test]
fn a_failed_write_leaves_no_output_and_a_retry_succeeds() {
    let dir = TempDir::new("write-failure");
    let input = dir.write("diagram.mmd", "flowchart LR\n  A --> B\n");
    // The parent directory does not exist yet: creation fails before any byte is written.
    let missing = dir.path().join("nested");
    let target = missing.join("diagram.svg");

    let output = run(&[
        "render",
        input.to_str().unwrap(),
        "-o",
        target.to_str().unwrap(),
    ]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("cannot create"),
        "{}",
        stderr(&output)
    );
    assert!(!target.exists());

    // The same command after creating the directory succeeds: nothing was left to block it.
    std::fs::create_dir_all(&missing).expect("create parent");
    let output = run(&[
        "render",
        input.to_str().unwrap(),
        "-o",
        target.to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(target.exists());
}

#[test]
fn render_reports_a_parse_error_without_creating_the_output() {
    let dir = TempDir::new("parse-error");
    let input = dir.write("diagram.mmd", "flowchart LR\n  A[unterminated\n");
    let output_path = dir.path().join("diagram.svg");

    let output = run(&[
        "render",
        input.to_str().unwrap(),
        "-o",
        output_path.to_str().unwrap(),
    ]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("error"), "{}", stderr(&output));
    assert!(!output_path.exists(), "no output after a failed render");
}

#[test]
fn render_rejects_unknown_extensions_and_missing_paths() {
    let dir = TempDir::new("usage");
    let input = dir.write("diagram.mmd", "flowchart LR\n  A --> B\n");
    let input = input.to_str().unwrap();

    // An extension nothing maps to needs an explicit format.
    let unknown = dir.path().join("diagram.bin");
    let output = run(&["render", input, "-o", unknown.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("--format"), "{}", stderr(&output));
    assert!(!unknown.exists());

    // No output and no format: nothing to decide, so usage error.
    let output = run(&["render", input]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("--format"), "{}", stderr(&output));

    let output = run(&["render"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("needs an input"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn help_lists_the_modes_and_exits_zero() {
    for args in [vec!["--help"], vec!["-h"], vec!["render", "--help"]] {
        let output = run(&args);
        assert!(output.status.success(), "{args:?} exits 0");
        let usage = String::from_utf8(output.stdout).expect("utf-8 help");
        for needle in ["render", "--worker", "--format", "unicode", "--theme"] {
            assert!(usage.contains(needle), "{args:?} mentions `{needle}`");
        }
        // PNG flags only exist in a build that can write PNG.
        assert_eq!(usage.contains("--scale"), cfg!(feature = "png"), "{args:?}");
    }
}

#[test]
fn render_reads_stdin_and_writes_stdout_when_asked() {
    let output = run_with_input(
        &["render", "-", "--format", "svg"],
        "flowchart LR\n  A[Start] --> B[Done]\n",
    );

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
    let svg = String::from_utf8(output.stdout).expect("utf-8 svg");
    assert!(svg.starts_with("<svg"), "{:.60}", svg);
}

#[test]
fn render_draws_terminal_flowcharts_and_quadrant_charts() {
    let output = run_with_input(
        &["render", "-", "--format", "unicode"],
        "flowchart LR\nA-->B\n",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let unicode = String::from_utf8(output.stdout).expect("utf-8 text");
    assert!(unicode.contains('┌') || unicode.contains('─'), "{unicode}");
    assert!(!unicode.contains('\u{1b}'), "plain by default: {unicode:?}");

    // `--format ascii` uses only ASCII box characters.
    let output = run_with_input(
        &["render", "-", "--format", "ascii"],
        "flowchart LR\nA-->B\n",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let ascii = String::from_utf8(output.stdout).expect("utf-8 text");
    assert!(ascii.contains('+') && ascii.contains('-'), "{ascii}");
    assert!(ascii.is_ascii(), "{ascii}");

    let output = run_with_input(
        &["render", "-", "--format", "unicode"],
        "quadrantChart\n  Campaign A: [0.3, 0.6]\n",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let chart = String::from_utf8(output.stdout).expect("utf-8 text");
    assert!(chart.contains("● Campaign A"), "{chart}");
}

#[test]
fn unknown_extension_lists_only_available_formats() {
    let output = run(&["render", "-", "-o", "out.unknown"]);
    assert_eq!(output.status.code(), Some(2));
    let error = stderr(&output);
    assert!(error.contains("--format svg"), "{error}");
    assert_eq!(error.contains("|png|"), cfg!(feature = "png"));
}

#[test]
fn render_applies_the_theme_and_transparency_flags() {
    let dir = TempDir::new("theme");
    let input = dir.write("diagram.mmd", "flowchart LR\n  A --> B\n");
    let input = input.to_str().unwrap();
    let dark = dir.path().join("dark.svg");
    let transparent = dir.path().join("transparent.svg");

    let output = run(&[
        "render",
        input,
        "-o",
        dark.to_str().unwrap(),
        "--theme",
        "tokyo-night",
    ]);
    assert!(output.status.success(), "{}", stderr(&output));

    let output = run(&[
        "render",
        input,
        "-o",
        transparent.to_str().unwrap(),
        "--theme",
        "tokyo-night",
        "--transparent",
    ]);
    assert!(output.status.success(), "{}", stderr(&output));

    let opaque_svg = std::fs::read_to_string(&dark).expect("svg");
    let transparent_svg = std::fs::read_to_string(&transparent).expect("svg");
    assert_ne!(
        opaque_svg, transparent_svg,
        "--transparent changes the canvas"
    );

    // The same input through the one-shot JSON protocol gets the same colors.
    let reply = run_with_input(
        &[],
        r#"{"code":"flowchart LR\n  A --> B","theme":"tokyo-night"}"#,
    );
    let reply: serde_json::Value = serde_json::from_slice(&reply.stdout).expect("json reply");
    assert_eq!(reply["ok"], true, "{reply}");

    let output = run(&[
        "render",
        input,
        "-o",
        dir.path().join("typo.svg").to_str().unwrap(),
        "--theme",
        "typo",
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("unknown theme"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn unknown_arguments_fail_instead_of_waiting_for_stdin() {
    let output = run(&["--nope"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("unknown argument"));
}

#[test]
fn render_and_worker_are_exclusive() {
    let dir = TempDir::new("modes");
    let input = dir.write("diagram.mmd", "flowchart LR\n  A --> B\n");
    let output_path = dir.path().join("diagram.svg");

    let output = run(&[
        "render",
        input.to_str().unwrap(),
        "-o",
        output_path.to_str().unwrap(),
        "--worker",
    ]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("different modes"));
}

#[cfg(feature = "png")]
fn png_size(path: &Path) -> (u32, u32) {
    let bytes = std::fs::read(path).expect("png file");
    let mut reader = png::Decoder::new(std::io::Cursor::new(&bytes))
        .read_info()
        .expect("png header");
    let mut buffer = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buffer).expect("png data");
    (info.width, info.height)
}

#[cfg(feature = "png")]
#[test]
fn render_writes_a_png_at_the_requested_scale() {
    let dir = TempDir::new("png");
    let input = dir.write("diagram.mmd", "flowchart LR\n  开始 --> 结束\n");
    let input = input.to_str().unwrap();
    let one = dir.path().join("one.png");
    let two = dir.path().join("two.png");

    for (path, scale) in [(&one, "1"), (&two, "2")] {
        let output = run(&[
            "render",
            input,
            "-o",
            path.to_str().unwrap(),
            "--scale",
            scale,
        ]);
        assert!(output.status.success(), "{}", stderr(&output));
    }

    let bytes = std::fs::read(&one).expect("png file");
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "PNG signature");

    let (width, height) = png_size(&one);
    let (double_width, double_height) = png_size(&two);
    assert!(width > 100 && height > 20, "diagram: {width}x{height}");
    assert!(
        double_width.abs_diff(width * 2) <= 2 && double_height.abs_diff(height * 2) <= 2,
        "scale 2 is twice scale 1: {width}x{height} -> {double_width}x{double_height}"
    );
}

#[cfg(not(feature = "png"))]
#[test]
fn png_output_explains_the_missing_feature() {
    let dir = TempDir::new("no-png");
    let input = dir.write("diagram.mmd", "flowchart LR\n  A --> B\n");
    let output_path = dir.path().join("diagram.png");

    let output = run(&[
        "render",
        input.to_str().unwrap(),
        "-o",
        output_path.to_str().unwrap(),
    ]);

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("--features cli,png"),
        "{}",
        stderr(&output)
    );
    assert!(!output_path.exists());
}

#[test]
fn render_accepts_bg_fg_shiki_and_new_color_modes() {
    let dir = TempDir::new("palette");
    let input = dir.write("diagram.mmd", "flowchart LR\n  A --> B\n");
    let input = input.to_str().unwrap();

    // `--bg` / `--fg` alone switch to Mono Mode and show up in the SVG.
    let mono = run(&[
        "render", input, "--format", "svg", "--bg", "#0a1628", "--fg", "#60a5fa",
    ]);
    assert!(mono.status.success(), "{}", stderr(&mono));
    let svg = String::from_utf8_lossy(&mono.stdout);
    assert!(
        svg.contains("--bg:#0a1628") || svg.contains("#0a1628"),
        "{svg}"
    );

    // A bare color without `#` is normalized rather than rejected.
    let bare = run(&["render", input, "--format", "svg", "--bg", "0a1628"]);
    assert!(bare.status.success(), "{}", stderr(&bare));

    // A real VS Code theme file drives the palette.
    let theme = dir.write(
        "theme.json",
        r##"{ "type": "dark",
             "colors": {
               "editor.background": "#102030",
               "editor.foreground": "#e0e0e0",
               "focusBorder": "#ff00aa"
             },
             "tokenColors": [] }"##,
    );
    let shiki = run(&[
        "render",
        input,
        "--format",
        "svg",
        "--shiki-theme",
        theme.to_str().unwrap(),
    ]);
    assert!(shiki.status.success(), "{}", stderr(&shiki));
    let svg = String::from_utf8_lossy(&shiki.stdout);
    assert!(
        svg.contains("#102030") || svg.contains("--bg:#102030"),
        "{svg}"
    );

    // Two palettes are a usage error, not a silent precedence rule.
    let conflict = run(&[
        "render",
        input,
        "--format",
        "svg",
        "--theme",
        "tokyo-night",
        "--shiki-theme",
        theme.to_str().unwrap(),
    ]);
    assert_eq!(conflict.status.code(), Some(2));
    assert!(
        stderr(&conflict).contains("pass one"),
        "{}",
        stderr(&conflict)
    );

    // `--color auto` writes plain text when stdout is a pipe.
    let auto = run(&["render", input, "--format", "unicode", "--color", "auto"]);
    assert!(auto.status.success(), "{}", stderr(&auto));
    let text = String::from_utf8_lossy(&auto.stdout);
    assert!(!text.contains('\x1b'), "piped output stays plain: {text}");
    assert!(text.contains('A'));

    // `--color html` wraps labels in spans.
    let html = run(&["render", input, "--format", "unicode", "--color", "html"]);
    assert!(html.status.success(), "{}", stderr(&html));
    assert!(
        String::from_utf8_lossy(&html.stdout).contains("<span style=\"color:"),
        "{}",
        String::from_utf8_lossy(&html.stdout)
    );
}

#[test]
fn interactive_and_css_vars_only_apply_to_svg() {
    let dir = TempDir::new("svgonly");
    let input = dir.write(
        "diagram.mmd",
        "xychart-beta\n  x-axis [a, b]\n  bar [1, 2]\n",
    );
    let input = input.to_str().unwrap();

    let interactive = run(&["render", input, "--format", "svg", "--interactive"]);
    assert!(interactive.status.success(), "{}", stderr(&interactive));
    let svg = String::from_utf8_lossy(&interactive.stdout);
    assert!(svg.contains("xychart-bar-group"), "{svg}");

    for format in ["png", "unicode", "ascii"] {
        let output = run(&["render", input, "--format", format, "--interactive"]);
        assert_eq!(output.status.code(), Some(2), "{format}");
        assert!(
            stderr(&output).contains("`--interactive` only applies to SVG"),
            "{format}: {}",
            stderr(&output)
        );
    }

    let css_vars = run(&[
        "render",
        input,
        "--format",
        "svg",
        "--theme",
        "tokyo-night",
        "--css-vars",
    ]);
    assert!(css_vars.status.success(), "{}", stderr(&css_vars));
    let svg = String::from_utf8_lossy(&css_vars.stdout);
    assert!(svg.contains("var(--"), "{svg}");
    assert!(svg.contains("--bg:#1a1b26"), "{svg}");

    // resvg cannot resolve the variables, so this must be rejected instead of drawn wrong.
    let png = run(&[
        "render",
        input,
        "--format",
        "png",
        "--theme",
        "tokyo-night",
        "--css-vars",
    ]);
    assert_eq!(png.status.code(), Some(2));
    assert!(
        stderr(&png).contains("`--css-vars` only applies to SVG"),
        "{}",
        stderr(&png)
    );

    // Without a palette there is nothing to turn into variables.
    let no_palette = run(&["render", input, "--format", "svg", "--css-vars"]);
    assert_eq!(no_palette.status.code(), Some(2));
    assert!(
        stderr(&no_palette).contains("needs a palette"),
        "{}",
        stderr(&no_palette)
    );
}

#[test]
fn the_json_protocol_accepts_a_shiki_theme_and_the_new_flags() {
    let reply = run_with_input(
        &[],
        r##"{"code":"flowchart LR\n  A --> B","theme":"tokyo-night","cssVars":true,"interactive":true}"##,
    );
    let reply: serde_json::Value = serde_json::from_slice(&reply.stdout).expect("json reply");
    assert_eq!(reply["ok"], true, "{reply}");

    // The theme object (not just its text) is accepted.
    let reply = run_with_input(
        &[],
        r##"{"code":"flowchart LR\n  A --> B","shikiTheme":{"type":"dark","colors":{"editor.background":"#101010","editor.foreground":"#eeeeee"}}}"##,
    );
    let reply: serde_json::Value = serde_json::from_slice(&reply.stdout).expect("json reply");
    assert_eq!(reply["ok"], true, "{reply}");

    let reply = run_with_input(
        &[],
        r#"{"code":"flowchart LR\n  A --> B","strict":true,"shikiTheme":"{ not json }"}"#,
    );
    let reply: serde_json::Value = serde_json::from_slice(&reply.stdout).expect("json reply");
    assert_eq!(reply["ok"], false, "{reply}");
    assert_eq!(reply["errorCode"], "invalid_shiki_theme", "{reply}");
}

#[test]
fn worker_distinguishes_null_ids_and_replies_to_every_line() {
    let responses = worker_requests(&[
        "  ",
        r#"{"id":null,"code":"","budget":"wrong"}"#,
        r#"{"code":"","budget":"confirmed"}"#,
    ]);
    assert_eq!(responses.len(), 3);
    assert_eq!(responses[0]["errorCode"], "invalid_json");
    assert_eq!(responses[1]["errorCode"], "invalid_budget");
    assert!(responses[1].get("id").unwrap().is_null());
    assert!(responses[2].get("id").is_none());
}

#[test]
fn terminal_budget_is_selectable() {
    let source = format!("flowchart LR\n%% {}\n A-->B", "x".repeat(129 * 1024));
    let args = ["render", "-", "--format", "ascii"];
    let refused = run_with_input(&args, &source);
    assert!(!refused.status.success());
    assert!(!stderr(&refused).contains("cannot draw"));
    assert!(stderr(&refused).contains("--budget confirmed"));
    let accepted = run_with_input(
        &["render", "-", "--format", "ascii", "--budget", "confirmed"],
        &source,
    );
    assert!(accepted.status.success(), "{}", stderr(&accepted));
    assert_eq!(run(&["--worker", "--help"]).status.code(), Some(2));
}

#[test]
fn closed_stdout_is_a_successful_pipeline_exit() {
    let dir = TempDir::new("broken-pipe");
    let path = dir.write("input.mmd", "flowchart LR\n A-->B");
    for args in [
        vec!["--help"],
        vec!["--version"],
        vec!["render", path.to_str().unwrap(), "--format", "svg"],
    ] {
        let mut child = cli()
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
    }
}

#[test]
fn strict_mode_reports_too_large_for_flowchart_edge_budget_exceeded() {
    let left_10 = (0..10)
        .map(|i| format!("L{i}"))
        .collect::<Vec<_>>()
        .join(" & ");
    let right_100 = (0..100)
        .map(|i| format!("R{i}"))
        .collect::<Vec<_>>()
        .join(" & ");
    let over_default = format!("flowchart LR\\n  {left_10} --> {right_100}\\n  L0 --> R0\\n");
    let req = format!(r#"{{"id":99,"code":"{over_default}","strict":true}}"#);
    let replies = worker_requests(&[&req]);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["id"], 99);
    assert_eq!(replies[0]["ok"], false);
    assert_eq!(replies[0]["errorCode"], "too_large", "{}", replies[0]);
}

#[test]
fn large_syntax_errors_do_not_suggest_switching_formats() {
    let source = format!("flowchart LR\n A[unclosed\n%% {}", "x".repeat(135000));
    let output = run_with_input(
        &["render", "-", "--format", "ascii", "--budget", "confirmed"],
        &source,
    );
    assert_eq!(output.status.code(), Some(1));
    let message = stderr(&output);
    assert!(message.contains("Unterminated"), "{message}");
    assert!(!message.contains("cannot draw"), "{message}");
}

#[cfg(feature = "png")]
#[test]
fn render_outlines_labels_when_asked() {
    let dir = TempDir::new("outline");
    let input = dir.write(
        "diagram.mmd",
        "flowchart LR\n  A[用户输入] --> B[渲染输出]\n",
    );
    let plain = dir.path().join("plain.svg");
    let outlined = dir.path().join("outlined.svg");

    for (path, extra) in [(&plain, None), (&outlined, Some("--outline-text"))] {
        let mut args = vec![
            "render".to_string(),
            input.to_str().unwrap().to_string(),
            "-o".to_string(),
            path.to_str().unwrap().to_string(),
        ];
        args.extend(extra.map(|flag| flag.to_string()));
        let output = run(&args.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(output.status.success(), "{}", stderr(&output));
    }

    let plain_svg = std::fs::read_to_string(&plain).expect("plain svg");
    let outlined_svg = std::fs::read_to_string(&outlined).expect("outlined svg");
    assert!(plain_svg.contains("<text"), "the default render keeps text");
    assert!(
        !outlined_svg.contains("<text"),
        "an outlined render has no text left: {outlined_svg:.120}"
    );
    assert!(outlined_svg.contains("<path"), "labels became paths");
}

#[cfg(feature = "png")]
#[test]
fn render_refuses_outlining_where_it_cannot_apply() {
    let dir = TempDir::new("outline-usage");
    let input = dir.write("diagram.mmd", "flowchart LR\n  A --> B\n");
    let output_path = dir.path().join("diagram.svg");

    // PNG and terminal output have nothing to outline, and outlining would drop the hover
    // tooltips `--interactive` adds.
    for (format, extra, expected) in [
        ("png", vec![], "only applies to SVG output"),
        ("unicode", vec![], "only applies to SVG output"),
        ("svg", vec!["--interactive"], "cannot be combined"),
    ] {
        let mut args = vec![
            "render".to_string(),
            input.to_str().unwrap().to_string(),
            "--format".to_string(),
            format.to_string(),
            "--outline-text".to_string(),
        ];
        args.extend(extra.into_iter().map(str::to_string));
        let output = run(&args.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(
            output.status.code(),
            Some(2),
            "`--format {format}` is a usage error"
        );
        assert!(stderr(&output).contains(expected), "{}", stderr(&output));
        assert!(!output_path.exists(), "nothing is written");
    }
}

#[cfg(feature = "png")]
#[test]
fn the_protocol_outlines_labels_and_refuses_the_conflict() {
    let source = "flowchart LR\\n  A[用户输入] --> B[渲染输出]";
    let plain = format!(r#"{{"code":"{source}"}}"#);
    let outlined = format!(r#"{{"code":"{source}","outlineText":true}}"#);
    let conflicting = format!(r#"{{"code":"{source}","outlineText":true,"interactive":true}}"#);

    let plain_reply: serde_json::Value =
        serde_json::from_slice(&run_with_input(&[], &plain).stdout).expect("plain reply");
    let outlined_reply: serde_json::Value =
        serde_json::from_slice(&run_with_input(&[], &outlined).stdout).expect("outlined reply");

    assert_eq!(outlined_reply["ok"], true, "{outlined_reply}");
    assert_eq!(
        field_names(&outlined_reply),
        ["dataUri", "height", "ok", "width"],
        "an outlined reply keeps the documented shape"
    );
    assert_eq!(outlined_reply["width"], plain_reply["width"]);
    assert_eq!(outlined_reply["height"], plain_reply["height"]);
    assert_ne!(
        outlined_reply["dataUri"], plain_reply["dataUri"],
        "the outlined document is a different SVG"
    );

    let conflict: serde_json::Value =
        serde_json::from_slice(&run_with_input(&[], &conflicting).stdout).expect("conflict reply");
    assert_eq!(conflict["ok"], false);
    assert_eq!(conflict["errorCode"], "outline_conflict", "{conflict}");
}

#[cfg(not(feature = "png"))]
#[test]
fn outlining_is_refused_by_a_build_that_cannot_do_it() {
    let request = r#"{"code":"flowchart LR\nA-->B","outlineText":true}"#;
    let reply: serde_json::Value =
        serde_json::from_slice(&run_with_input(&[], request).stdout).expect("one-shot reply");
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["errorCode"], "outline_unsupported", "{reply}");

    let output = run(&["render", "-", "--format", "svg", "--outline-text"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("--features cli,png"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn mdlb_cli_and_worker_match() {
    let code = "flowchart LR\nA-->B";
    let file = run_with_input(
        &[
            "render",
            "-",
            "--format",
            "mdlb",
            "--layout",
            "shoal",
            "--curve",
            "basis",
            "--compatibility",
            "v13",
        ],
        code,
    );
    assert!(file.status.success(), "{}", stderr(&file));
    assert!(file.stdout.starts_with(b"MDLB"));
    let request = serde_json::json!({"code":code,"layout":"shoal","curve":"basis","format":"mdlb","compatibility":"v13"});
    let reply = run_with_input(&["--worker"], &format!("{request}\n"));
    let json: serde_json::Value = serde_json::from_slice(&reply.stdout).unwrap();
    assert_eq!(
        json["dataUri"],
        format!(
            "data:application/octet-stream;base64,{}",
            nsh_mermaid::svg::encode_base64(&file.stdout)
        )
    );
}

#[test]
fn embedded_protocol_and_native_viewport() {
    let output = cli().arg("--capabilities").output().unwrap();
    let caps: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(caps["protocolVersion"], 1);
    assert_eq!(caps["outlineText"], cfg!(feature = "png"));
    let responses = worker_requests(&[
        r#"{"id":1,"protocolVersion":2,"code":"graph TD;A-->B"}"#,
        r#"{"id":2,"code":"graph TD;A-->B","timeoutMs":0,"strict":true}"#,
        r#"{"cancel":2}"#,
        r#"{"id":3,"code":"flowchart LR\nA[输入]-->B[输出]","svgProfile":"native","output":"svg","protocolVersion":1}"#,
        r#"{"code":"graph TD;A-->B","svgProfile":"native","cssVars":true}"#,
        r#"{"code":"graph TD;A-->B","svgProfile":"portable","output":"svg"}"#,
        r#"{"code":"graph TD;A-->B"}"#,
    ]);
    assert_eq!(responses.len(), 6);
    assert_eq!(responses[0]["errorCode"], "unsupported_protocol");
    assert_eq!(responses[1]["errorCode"], "render_cancelled");
    let svg = responses[2]["svg"].as_str().unwrap();
    let root = svg.split('>').next().unwrap();
    assert!(root.contains("viewBox=") && root.contains("height=") && !root.contains("100%"));
    assert!(svg.contains("输入") && !svg.contains("<foreignObject"));
    assert!(responses[2].get("dataUri").is_none());
    assert_eq!(responses[3]["errorCode"], "profile_conflict");
    if cfg!(feature = "png") {
        let portable = responses[4]["svg"].as_str().unwrap();
        assert!(!portable.contains("<text") && portable.contains("viewBox="));
    } else {
        assert_eq!(responses[4]["errorCode"], "outline_unsupported");
    }
    assert!(responses[5]["dataUri"].is_string());
}

#[test]
fn mdlb_preserves_strict_errors_and_rejects_svg_styles() {
    let replies = worker_requests(&[
        r#"{"code":"graph TD;A-->B","format":"mdlb","timeoutMs":0,"strict":true}"#,
        r#"{"code":"","format":"mdlb","strict":true}"#,
        r#"{"code":"graph TD;A-->B","format":"mdlb","padding":10}"#,
        r#"{"code":"graph TD;A-->B","format":"mdlb","customCss":"text{}"}"#,
        r#"{"code":"graph TD;A-->B","format":"mdlb","borderRadius":2}"#,
        r#"{"code":"graph TD;A-->B","format":"mdlb","strokeWidth":2}"#,
    ]);
    assert_eq!(replies.len(), 6);
    assert_eq!(replies[0]["errorCode"], "render_cancelled");
    assert_eq!(replies[1]["errorCode"], "empty_source");
    for reply in &replies[2..] {
        assert_eq!(reply["errorCode"], "format_conflict");
    }
    for flag in ["--padding", "--stroke-width", "--border-radius"] {
        let result = run(&["render", "-", "--format", "mdlb", flag, "2"]);
        assert_eq!(result.status.code(), Some(2));
        assert!(stderr(&result).contains(flag));
    }
}

#[test]
fn mdlb_uses_the_same_v12_diagnostic_as_svg() {
    let replies = worker_requests(&[
        r#"{"code":"json\n{}","format":"svg","compatibility":"v12","strict":true}"#,
        r#"{"code":"json\n{}","format":"mdlb","compatibility":"v12","strict":true}"#,
    ]);
    assert_eq!(replies[0]["errorCode"], "merman.parse.no_diagram_detected");
    assert_eq!(replies[0], replies[1]);
}

#[test]
fn array_frames_never_cancel_or_render() {
    let positional = format!("[42,\"graph TD;A-->B\"{}]", ",null".repeat(31));
    let replies = worker_requests(&[
        "  [42]",
        &positional,
        r#"{"id":43,"code":"graph TD;A-->B"}"#,
    ]);
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["errorCode"], "invalid_json");
    assert_eq!(replies[1]["errorCode"], "invalid_json");
    assert_eq!(replies[2]["id"], 43);
    let output = run_with_input(&[], &positional);
    let reply: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["errorCode"], "invalid_json");
}

#[test]
fn pretty_object_id_keeps_a_single_response_line() {
    let input = "{\"id\":{\r\n\"key\":18446744073709551617\n},\"code\":\"\"}";
    let output = run_with_input(&[], input);
    let reply = String::from_utf8(output.stdout).unwrap();
    assert_eq!(reply.lines().count(), 1);
    assert!(reply.contains("18446744073709551617"));
}

#[cfg(feature = "png")]
#[test]
fn outline_rejects_css_vars_even_without_a_palette() {
    let replies =
        worker_requests(&[r#"{"code":"graph TD;A-->B","outlineText":true,"cssVars":true}"#]);
    assert_eq!(replies[0]["errorCode"], "outline_conflict");
}
