//! End-to-end: config discovery, `exclude`, `--check`, and in-place writes.

use std::path::{Path, PathBuf};
use std::process::Command;

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hdlfmt-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn hdlfmt(args: &[&str], cwd: &Path) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_hdlfmt")).args(args).current_dir(cwd).output().unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

const UNFORMATTED: &str = "module m;\nassign a=b;\nendmodule\n";

#[test]
fn nearest_config_applies_and_exclude_skips() {
    let root = tempdir("discover");
    std::fs::write(root.join("hdlfmt.toml"), "indent_width = 4\nexclude = [\"vendor\"]\n").unwrap();
    std::fs::create_dir_all(root.join("rtl/sub")).unwrap();
    std::fs::create_dir_all(root.join("vendor")).unwrap();
    std::fs::write(root.join("rtl/sub/m.sv"), UNFORMATTED).unwrap();
    std::fs::write(root.join("vendor/v.sv"), UNFORMATTED).unwrap();
    // A nearer config overrides the root one for files below it.
    std::fs::create_dir_all(root.join("tb")).unwrap();
    std::fs::write(root.join("tb/.hdlfmt.toml"), "indent_width = 3\n").unwrap();
    std::fs::write(root.join("tb/t.sv"), UNFORMATTED).unwrap();

    let (code, stdout, _) = hdlfmt(&["--check", "."], &root);
    assert_eq!(code, 1);
    assert!(stdout.contains("m.sv") && stdout.contains("t.sv"), "{stdout}");
    assert!(!stdout.contains("v.sv"), "excluded file listed: {stdout}");

    let (code, _, stderr) = hdlfmt(&["."], &root);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(std::fs::read_to_string(root.join("rtl/sub/m.sv")).unwrap(), "module m;\n    assign a = b;\nendmodule\n");
    assert_eq!(std::fs::read_to_string(root.join("tb/t.sv")).unwrap(), "module m;\n   assign a = b;\nendmodule\n");
    assert_eq!(std::fs::read_to_string(root.join("vendor/v.sv")).unwrap(), UNFORMATTED);

    let (code, stdout, _) = hdlfmt(&["--check", "."], &root);
    assert_eq!((code, stdout.as_str()), (0, ""));

    // A file named on the command line is formatted even when excluded.
    let (code, _, _) = hdlfmt(&["vendor/v.sv"], &root);
    assert_eq!(code, 0);
    assert_ne!(std::fs::read_to_string(root.join("vendor/v.sv")).unwrap(), UNFORMATTED);
}

#[test]
fn unknown_config_key_is_an_error() {
    let root = tempdir("badkey");
    std::fs::write(root.join("hdlfmt.toml"), "indent_wdth = 4\n").unwrap();
    std::fs::write(root.join("m.sv"), UNFORMATTED).unwrap();
    let (code, _, stderr) = hdlfmt(&["m.sv"], &root);
    assert_eq!(code, 2);
    assert!(stderr.contains("indent_wdth"), "{stderr}");
    assert_eq!(std::fs::read_to_string(root.join("m.sv")).unwrap(), UNFORMATTED);
}

#[test]
fn stdin_uses_the_config_of_stdin_filepath() {
    let root = tempdir("stdin");
    std::fs::write(root.join("hdlfmt.toml"), "indent_width = 4\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_hdlfmt"))
        .args(["--stdin-filepath", "x.sv"])
        .current_dir(&root)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(UNFORMATTED.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "module m;\n    assign a = b;\nendmodule\n");
}

#[test]
fn latin1_file_is_formatted_and_keeps_its_bytes() {
    let root = tempdir("latin1");
    // "Größe" and "é" in Latin-1, which is not valid UTF-8.
    let src = b"-- Gr\xf6\xdfe\nentity e is port(a:in bit -- \xe9\n);end;\n";
    std::fs::write(root.join("e.vhd"), src).unwrap();

    let (code, _, stderr) = hdlfmt(&["e.vhd"], &root);
    assert_eq!(code, 0, "{stderr}");
    let expected = b"-- Gr\xf6\xdfe\nentity e is\n  port (\n    a : in bit  -- \xe9\n  );\nend;\n";
    assert_eq!(std::fs::read(root.join("e.vhd")).unwrap(), expected);
}
