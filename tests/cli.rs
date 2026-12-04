//! End-to-end tests that run the `excali` binary.

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use tempfile::TempDir;

const LABELS: &str = include_str!("fixtures/labels.excalidraw");

fn excali() -> Command {
    cargo_bin_cmd!("excali")
}

/// A temp dir containing `labels.excalidraw`.
fn workdir() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("labels.excalidraw");
    fs::write(&input, LABELS).unwrap();
    (dir, input)
}

/// Width and height from a PNG's IHDR chunk.
fn png_size(data: &[u8]) -> (u32, u32) {
    assert!(data.starts_with(b"\x89PNG\r\n\x1a\n"), "not a PNG");
    let be = |b: &[u8]| u32::from_be_bytes(b.try_into().unwrap());
    (be(&data[16..20]), be(&data[20..24]))
}

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn defaults_to_png_next_to_input() {
    let (_dir, input) = workdir();
    excali().arg(&input).assert().success();
    png_size(&fs::read(input.with_extension("png")).unwrap());
}

#[test]
fn format_from_output_extension() {
    let (dir, input) = workdir();
    for (ext, magic) in [("png", &b"\x89PNG"[..]), ("svg", b"<svg"), ("pdf", b"%PDF")] {
        let out = dir.path().join(format!("out.{ext}"));
        excali().arg(&input).arg("-o").arg(&out).assert().success();
        assert!(fs::read(&out).unwrap().starts_with(magic), "{ext}");
    }
}

#[test]
fn format_flag_overrides_extension() {
    let (dir, input) = workdir();
    let out = dir.path().join("out.png");
    excali()
        .arg(&input)
        .args(["-f", "svg", "-o"])
        .arg(&out)
        .assert()
        .success();
    assert!(fs::read(&out).unwrap().starts_with(b"<svg"));
}

#[test]
fn stdin_to_stdout() {
    let output = excali()
        .args(["-", "-f", "svg"])
        .write_stdin(LABELS)
        .assert()
        .success()
        .get_output()
        .clone();
    assert!(output.stdout.starts_with(b"<svg"));
}

#[test]
fn scale_and_max_width_set_png_size() {
    let (dir, input) = workdir();
    let size = |args: &[&str]| {
        let out = dir.path().join("out.png");
        excali()
            .arg(&input)
            .args(args)
            .arg("-o")
            .arg(&out)
            .assert()
            .success();
        png_size(&fs::read(&out).unwrap())
    };
    let (w, h) = size(&[]);
    assert_eq!(size(&["-s", "2"]), (w * 2, h * 2));
    let (mw, mh) = size(&["--max-width", "200"]);
    assert_eq!(mw, 200);
    assert!(
        (mh as f64 - h as f64 * 200.0 / w as f64).abs() <= 1.0,
        "aspect ratio kept"
    );
    assert_eq!(size(&["-s", "2", "--max-width", "100000"]), (w * 2, h * 2));
}

#[test]
fn max_width_applies_to_svg_and_pdf() {
    let (dir, input) = workdir();
    let svg = dir.path().join("out.svg");
    excali()
        .arg(&input)
        .args(["--max-width", "200", "-o"])
        .arg(&svg)
        .assert()
        .success();
    assert!(
        fs::read_to_string(&svg)
            .unwrap()
            .starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" version="1.1" width="200""#)
    );

    let pdf = dir.path().join("out.pdf");
    excali()
        .arg(&input)
        .args(["--max-width", "200", "-o"])
        .arg(&pdf)
        .assert()
        .success();
    let pdf = String::from_utf8_lossy(&fs::read(&pdf).unwrap()).into_owned();
    assert!(
        pdf.contains("/MediaBox [0 0 200 "),
        "page should be 200pt wide"
    );
}

#[test]
fn svg_embeds_fonts_unless_disabled() {
    let (dir, input) = workdir();
    let out = dir.path().join("out.svg");
    excali().arg(&input).arg("-o").arg(&out).assert().success();
    assert!(fs::read_to_string(&out).unwrap().contains("@font-face"));

    excali()
        .arg(&input)
        .args(["--no-embed-fonts", "-o"])
        .arg(&out)
        .assert()
        .success();
    assert!(!fs::read_to_string(&out).unwrap().contains("@font-face"));
}

#[test]
fn transparent_and_background_flags() {
    let (dir, input) = workdir();
    let out = dir.path().join("out.svg");
    excali()
        .arg(&input)
        .args(["--background", "#123456", "-o"])
        .arg(&out)
        .assert()
        .success();
    assert!(
        fs::read_to_string(&out)
            .unwrap()
            .contains(r##"fill="#123456""##)
    );

    excali()
        .arg(&input)
        .args(["--transparent", "-o"])
        .arg(&out)
        .assert()
        .success();
    assert!(
        !fs::read_to_string(&out)
            .unwrap()
            .contains(r##"fill="#ffffff""##)
    );
}

#[test]
fn batch_renders_good_files_and_reports_bad_ones() {
    let (dir, input) = workdir();
    let bad = dir.path().join("bad.excalidraw");
    fs::write(&bad, "not json").unwrap();
    let missing = dir.path().join("missing.excalidraw");

    let output = excali()
        .arg(&input)
        .arg(&bad)
        .arg(&missing)
        .assert()
        .failure()
        .get_output()
        .clone();
    let err = stderr(&output);
    assert!(
        input.with_extension("png").exists(),
        "good file still rendered"
    );
    assert!(
        err.contains("bad.excalidraw") && err.contains("missing.excalidraw"),
        "{err}"
    );
    assert!(err.contains("2 of 3 files failed"), "{err}");
}

#[test]
fn rejects_invalid_arguments() {
    let (dir, input) = workdir();
    let fails_with = |args: &[&str], msg: &str| {
        let output = excali()
            .arg(&input)
            .args(args)
            .assert()
            .failure()
            .get_output()
            .clone();
        assert!(
            stderr(&output).contains(msg),
            "{args:?}: {}",
            stderr(&output)
        );
    };
    fails_with(&["-s", "0"], "--scale must be positive");
    fails_with(&["--max-width", "0"], "--max-width must be positive");
    fails_with(
        &["--transparent", "--background", "red"],
        "cannot be used with",
    );
    fails_with(&["-f", "gif"], "invalid value 'gif'");

    let other = dir.path().join("other.excalidraw");
    fs::write(&other, LABELS).unwrap();
    let output = excali()
        .arg(&input)
        .arg(&other)
        .args(["-o", "x.png"])
        .assert()
        .failure()
        .get_output()
        .clone();
    assert!(stderr(&output).contains("--output can only be used with a single input"));
}

#[test]
fn renders_every_fixture_in_every_format() {
    let dir = tempfile::tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for entry in fs::read_dir(fixtures).unwrap() {
        let input = entry.unwrap().path();
        for ext in ["png", "svg", "pdf"] {
            let out = dir
                .path()
                .join(input.with_extension(ext).file_name().unwrap());
            excali().arg(&input).arg("-o").arg(&out).assert().success();
            assert!(fs::metadata(&out).unwrap().len() > 0, "{}", out.display());
        }
    }
}
