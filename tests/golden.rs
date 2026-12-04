//! Golden tests: each `tests/fixtures/*.excalidraw` is rendered to SVG and
//! compared with `tests/golden/<name>.svg`.
//!
//! SVG is compared (not PNG) because it doesn't depend on installed fonts.
//! Fonts aren't embedded, to keep the goldens readable; embedding is covered
//! by unit tests.
//!
//! After an intentional rendering change, regenerate with:
//!
//!     UPDATE_GOLDEN=1 cargo test --test golden

use std::fs;
use std::path::Path;

use assert_cmd::cargo::cargo_bin_cmd;

#[test]
fn fixtures_match_golden_svgs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();

    let mut fixtures: Vec<_> = fs::read_dir(root.join("fixtures"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "excalidraw"))
        .collect();
    fixtures.sort();
    assert!(!fixtures.is_empty(), "no fixtures found");

    let mut mismatches = Vec::new();
    for fixture in &fixtures {
        let output = cargo_bin_cmd!("excali")
            .arg(fixture)
            .args(["-f", "svg", "--no-embed-fonts", "-o", "-"])
            .assert()
            .success()
            .get_output()
            .clone();
        let actual = String::from_utf8(output.stdout).unwrap();

        let golden = root
            .join("golden")
            .join(fixture.with_extension("svg").file_name().unwrap());
        if update {
            fs::write(&golden, &actual).unwrap();
        } else if fs::read_to_string(&golden).ok().as_deref() != Some(actual.as_str()) {
            mismatches.push(golden.display().to_string());
        }
    }

    assert!(
        mismatches.is_empty(),
        "rendered SVG differs from (or is missing) golden file(s):\n  {}\n\
         If the change is intended, run: UPDATE_GOLDEN=1 cargo test --test golden",
        mismatches.join("\n  ")
    );
}
