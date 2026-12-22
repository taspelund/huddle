//! End-to-end: config discovery, `exclude`, `--check`, and in-place writes.

use std::path::{Path, PathBuf};
use std::process::Command;

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("huddle-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn huddle(args: &[&str], cwd: &Path) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_huddle")).args(args).current_dir(cwd).output().unwrap();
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
    std::fs::write(root.join("huddle.toml"), "indent_width = 4\nexclude = [\"vendor\"]\n").unwrap();
    std::fs::create_dir_all(root.join("rtl/sub")).unwrap();
    std::fs::create_dir_all(root.join("vendor")).unwrap();
    std::fs::write(root.join("rtl/sub/m.sv"), UNFORMATTED).unwrap();
    std::fs::write(root.join("vendor/v.sv"), UNFORMATTED).unwrap();
    // A nearer config overrides the root one for files below it.
    std::fs::create_dir_all(root.join("tb")).unwrap();
    std::fs::write(root.join("tb/.huddle.toml"), "indent_width = 3\n").unwrap();
    std::fs::write(root.join("tb/t.sv"), UNFORMATTED).unwrap();

    let (code, stdout, _) = huddle(&["--check", "."], &root);
    assert_eq!(code, 1);
    assert!(stdout.contains("m.sv") && stdout.contains("t.sv"), "{stdout}");
    assert!(!stdout.contains("v.sv"), "excluded file listed: {stdout}");

    let (code, _, stderr) = huddle(&["."], &root);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(std::fs::read_to_string(root.join("rtl/sub/m.sv")).unwrap(), "module m;\n    assign a = b;\nendmodule\n");
    assert_eq!(std::fs::read_to_string(root.join("tb/t.sv")).unwrap(), "module m;\n   assign a = b;\nendmodule\n");
    assert_eq!(std::fs::read_to_string(root.join("vendor/v.sv")).unwrap(), UNFORMATTED);

    let (code, stdout, _) = huddle(&["--check", "."], &root);
    assert_eq!((code, stdout.as_str()), (0, ""));

    // A file named on the command line is formatted even when excluded.
    let (code, _, _) = huddle(&["vendor/v.sv"], &root);
    assert_eq!(code, 0);
    assert_ne!(std::fs::read_to_string(root.join("vendor/v.sv")).unwrap(), UNFORMATTED);
}

#[test]
fn unknown_config_key_is_an_error() {
    let root = tempdir("badkey");
    std::fs::write(root.join("huddle.toml"), "indent_wdth = 4\n").unwrap();
    std::fs::write(root.join("m.sv"), UNFORMATTED).unwrap();
    let (code, _, stderr) = huddle(&["m.sv"], &root);
    assert_eq!(code, 2);
    assert!(stderr.contains("indent_wdth"), "{stderr}");
    assert_eq!(std::fs::read_to_string(root.join("m.sv")).unwrap(), UNFORMATTED);
}

#[test]
fn stdin_uses_the_config_of_stdin_filepath() {
    let root = tempdir("stdin");
    std::fs::write(root.join("huddle.toml"), "indent_width = 4\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_huddle"))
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

    let (code, _, stderr) = huddle(&["e.vhd"], &root);
    assert_eq!(code, 0, "{stderr}");
    let expected = b"-- Gr\xf6\xdfe\nentity e is\n  port (\n    a : in bit  -- \xe9\n  );\nend;\n";
    assert_eq!(std::fs::read(root.join("e.vhd")).unwrap(), expected);
}

/// Runs huddle with `input` on stdin.
fn huddle_stdin(args: &[&str], cwd: &Path, input: &[u8]) -> (i32, Vec<u8>, String) {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_huddle"))
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.code().unwrap(), out.stdout, String::from_utf8(out.stderr).unwrap())
}

const FORMATTED: &str = "module m;\n  assign a = b;\nendmodule\n";
const UNFORMATTED_VHDL: &str = "entity e is port(a:in bit);end;\n";
const FORMATTED_VHDL: &str = "entity e is\n  port (\n    a : in bit\n  );\nend;\n";
/// Parses only up to the `specify` block, which is kept as written.
const UNSUPPORTED: &str = "module m;\n  specify\n    (a => b) = 1;\n  endspecify\nendmodule\n";

#[test]
fn stdin_without_a_path_is_formatted_as_systemverilog() {
    let root = tempdir("stdin-plain");
    let (code, stdout, stderr) = huddle_stdin(&[], &root, UNFORMATTED.as_bytes());
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(String::from_utf8(stdout).unwrap(), FORMATTED);
}

#[test]
fn dash_reads_stdin() {
    let root = tempdir("stdin-dash");
    let (code, stdout, _) = huddle_stdin(&["-"], &root, UNFORMATTED.as_bytes());
    assert_eq!(code, 0);
    assert_eq!(String::from_utf8(stdout).unwrap(), FORMATTED);
}

#[test]
fn stdin_filepath_extension_selects_vhdl() {
    let root = tempdir("stdin-vhdl-path");
    let (code, stdout, stderr) = huddle_stdin(&["--stdin-filepath", "rtl/e.vhd"], &root, UNFORMATTED_VHDL.as_bytes());
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(String::from_utf8(stdout).unwrap(), FORMATTED_VHDL);
}

#[test]
fn lang_flag_selects_vhdl_for_stdin() {
    let root = tempdir("stdin-lang");
    let (code, stdout, stderr) = huddle_stdin(&["--lang", "vhdl"], &root, UNFORMATTED_VHDL.as_bytes());
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(String::from_utf8(stdout).unwrap(), FORMATTED_VHDL);
}

#[test]
fn check_on_stdin_shows_the_diff() {
    let root = tempdir("stdin-check");
    let (code, stdout, _) = huddle_stdin(&["--check"], &root, UNFORMATTED.as_bytes());
    let diff = "Diff in <stdin>:1:\n module m;\n-assign a=b;\n+  assign a = b;\n endmodule\n";
    assert_eq!((code, String::from_utf8(stdout).unwrap().as_str()), (1, diff));
    let (code, stdout, _) = huddle_stdin(&["--check"], &root, FORMATTED.as_bytes());
    assert_eq!((code, stdout.as_slice()), (0, b"".as_slice()));
}

#[test]
fn stdin_errors_name_stdin() {
    let root = tempdir("stdin-error");
    let (code, stdout, stderr) = huddle_stdin(&[], &root, b"module m; /* never closed\n");
    assert_eq!(code, 2);
    assert!(stdout.is_empty());
    assert!(stderr.contains("<stdin>: line 1: unterminated block comment"), "{stderr}");
}

#[test]
fn check_shows_diffs_and_writes_nothing() {
    let root = tempdir("check");
    // Two changes far enough apart to make two hunks.
    let unformatted = "module m;\nassign a=b;\n  assign c = d;\n  assign e = f;\n  assign g = h;\n  assign i = j;\n  assign k = l;\n  assign m = n;\n  assign o = p;\nassign q=r;\nendmodule\n";
    std::fs::write(root.join("a.sv"), unformatted).unwrap();
    std::fs::write(root.join("b.sv"), FORMATTED).unwrap();
    let (code, stdout, _) = huddle(&["--check", "a.sv", "b.sv"], &root);
    let expected = "\
Diff in a.sv:1:
 module m;
-assign a=b;
+  assign a = b;
   assign c = d;
   assign e = f;
   assign g = h;
Diff in a.sv:7:
   assign k = l;
   assign m = n;
   assign o = p;
-assign q=r;
+  assign q = r;
 endmodule
";
    assert_eq!((code, stdout.as_str()), (1, expected));
    let (code, stdout, _) = huddle(&["--check", "-l", "a.sv", "b.sv"], &root);
    assert_eq!((code, stdout.as_str()), (1, "a.sv\n"));
    assert_eq!(std::fs::read_to_string(root.join("a.sv")).unwrap(), unformatted);

    // Changes to trailing white space and to line endings stay visible.
    let mixed = "module m;\r\n  assign a = b;  \r\n  assign c = d;\t\n  assign e = f;\nendmodule\r\n";
    std::fs::write(root.join("c.sv"), mixed).unwrap();
    let (code, stdout, _) = huddle(&["--check", "c.sv"], &root);
    let expected = "\
Diff in c.sv:1:
 module m;
-  assign a = b;··␍
-  assign c = d;→
-  assign e = f;
+  assign a = b;␍
+  assign c = d;␍
+  assign e = f;␍
 endmodule
";
    assert_eq!((code, stdout.as_str()), (1, expected));
}

#[test]
fn config_flag_overrides_discovered_config() {
    let root = tempdir("config-flag");
    std::fs::write(root.join("huddle.toml"), "indent_width = 4\n").unwrap();
    std::fs::write(root.join("other.toml"), "indent_width = 3\n").unwrap();
    std::fs::write(root.join("m.sv"), UNFORMATTED).unwrap();
    let (code, _, stderr) = huddle(&["--config", "other.toml", "m.sv"], &root);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(std::fs::read_to_string(root.join("m.sv")).unwrap(), "module m;\n   assign a = b;\nendmodule\n");
}

#[test]
fn print_config_shows_the_file_and_its_values() {
    let root = tempdir("print-config");
    std::fs::create_dir_all(root.join("rtl")).unwrap();
    std::fs::write(root.join("huddle.toml"), "max_width = 80\n").unwrap();
    let (code, stdout, _) = huddle(&["--print-config", "rtl"], &root);
    assert_eq!(code, 0);
    assert!(stdout.starts_with("# from ") && stdout.contains("huddle.toml"), "{stdout}");
    assert!(stdout.contains("max_width = 80") && stdout.contains("indent_width = 2"), "{stdout}");
    // The printed config is itself a valid config.
    let printed: String = stdout.lines().filter(|l| !l.starts_with('#')).map(|l| format!("{l}\n")).collect();
    std::fs::write(root.join("rtl/huddle.toml"), printed).unwrap();
    let (code, stdout2, stderr) = huddle(&["--print-config", "rtl"], &root);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout2.contains("max_width = 80"), "{stdout2}");
}

#[test]
fn print_config_without_a_file_shows_defaults() {
    let root = tempdir("print-defaults");
    let (code, stdout, _) = huddle(&["--print-config"], &root);
    assert_eq!(code, 0);
    assert!(stdout.starts_with("# defaults"), "{stdout}");
    assert!(stdout.contains("max_width = 100"), "{stdout}");
}

#[test]
fn out_of_range_config_values_are_errors() {
    for (text, key) in [("max_width = 10\n", "max_width"), ("indent_width = 0\n", "indent_width")] {
        let root = tempdir(&format!("range-{key}"));
        std::fs::write(root.join("huddle.toml"), text).unwrap();
        std::fs::write(root.join("m.sv"), UNFORMATTED).unwrap();
        let (code, _, stderr) = huddle(&["m.sv"], &root);
        assert_eq!(code, 2, "{text}");
        assert!(stderr.contains(key), "{stderr}");
        assert_eq!(std::fs::read_to_string(root.join("m.sv")).unwrap(), UNFORMATTED);
    }
}

#[test]
fn smallest_allowed_config_values_are_accepted() {
    let root = tempdir("range-min");
    std::fs::write(root.join("huddle.toml"), "max_width = 20\nindent_width = 1\n").unwrap();
    std::fs::write(root.join("m.sv"), UNFORMATTED).unwrap();
    let (code, _, stderr) = huddle(&["m.sv"], &root);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(std::fs::read_to_string(root.join("m.sv")).unwrap(), "module m;\n assign a = b;\nendmodule\n");
}

#[test]
fn invalid_enum_value_in_config_is_an_error() {
    let root = tempdir("bad-enum");
    std::fs::write(root.join("huddle.toml"), "port_list = \"diagonal\"\n").unwrap();
    std::fs::write(root.join("m.sv"), UNFORMATTED).unwrap();
    let (code, _, stderr) = huddle(&["m.sv"], &root);
    assert_eq!(code, 2);
    assert!(stderr.contains("diagonal"), "{stderr}");
}

#[test]
fn gitignored_files_are_skipped_in_directory_walks() {
    let root = tempdir("gitignore");
    let git = Command::new("git").args(["init", "-q"]).current_dir(&root).status().unwrap();
    assert!(git.success());
    std::fs::write(root.join(".gitignore"), "build/\n").unwrap();
    std::fs::create_dir_all(root.join("build")).unwrap();
    std::fs::write(root.join("build/gen.sv"), UNFORMATTED).unwrap();
    std::fs::write(root.join("m.sv"), UNFORMATTED).unwrap();
    let (code, _, stderr) = huddle(&["."], &root);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(std::fs::read_to_string(root.join("m.sv")).unwrap(), FORMATTED);
    assert_eq!(std::fs::read_to_string(root.join("build/gen.sv")).unwrap(), UNFORMATTED);
}

#[test]
fn exclude_globs_match_nested_paths() {
    let root = tempdir("exclude-glob");
    std::fs::write(root.join("huddle.toml"), "exclude = [\"**/gen_*.sv\"]\n").unwrap();
    std::fs::create_dir_all(root.join("a/b")).unwrap();
    std::fs::write(root.join("a/b/gen_x.sv"), UNFORMATTED).unwrap();
    std::fs::write(root.join("a/b/m.sv"), UNFORMATTED).unwrap();
    let (code, _, stderr) = huddle(&["a"], &root);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(std::fs::read_to_string(root.join("a/b/gen_x.sv")).unwrap(), UNFORMATTED);
    assert_eq!(std::fs::read_to_string(root.join("a/b/m.sv")).unwrap(), FORMATTED);
}

#[test]
fn every_supported_extension_is_formatted_and_others_are_skipped() {
    let root = tempdir("extensions");
    for ext in ["v", "vh", "sv", "svh"] {
        std::fs::write(root.join(format!("m.{ext}")), UNFORMATTED).unwrap();
    }
    for ext in ["vhd", "vhdl"] {
        std::fs::write(root.join(format!("e.{ext}")), UNFORMATTED_VHDL).unwrap();
    }
    std::fs::write(root.join("notes.txt"), UNFORMATTED).unwrap();
    let (code, _, stderr) = huddle(&["."], &root);
    assert_eq!(code, 0, "{stderr}");
    for ext in ["v", "vh", "sv", "svh"] {
        assert_eq!(std::fs::read_to_string(root.join(format!("m.{ext}"))).unwrap(), FORMATTED, "{ext}");
    }
    for ext in ["vhd", "vhdl"] {
        assert_eq!(std::fs::read_to_string(root.join(format!("e.{ext}"))).unwrap(), FORMATTED_VHDL, "{ext}");
    }
    assert_eq!(std::fs::read_to_string(root.join("notes.txt")).unwrap(), UNFORMATTED);
}

#[test]
fn naming_a_file_of_unknown_type_is_an_error() {
    let root = tempdir("unknown-type");
    std::fs::write(root.join("notes.txt"), UNFORMATTED).unwrap();
    let (code, _, stderr) = huddle(&["notes.txt"], &root);
    assert_eq!(code, 2);
    assert!(stderr.contains("notes.txt"), "{stderr}");
}

#[test]
fn naming_a_missing_path_is_an_error() {
    let root = tempdir("missing");
    let (code, _, stderr) = huddle(&["nope.sv"], &root);
    assert_eq!(code, 2);
    assert!(stderr.contains("nope.sv"), "{stderr}");
}

#[test]
fn a_file_that_does_not_lex_is_left_alone_and_the_rest_are_formatted() {
    let root = tempdir("lex-error");
    let broken = "module m;\n\n  /* never closed\n";
    std::fs::write(root.join("broken.sv"), broken).unwrap();
    std::fs::write(root.join("ok.sv"), UNFORMATTED).unwrap();
    let (code, _, stderr) = huddle(&["."], &root);
    assert_eq!(code, 2);
    assert!(stderr.contains("broken.sv: line 3: unterminated block comment"), "{stderr}");
    assert_eq!(std::fs::read_to_string(root.join("broken.sv")).unwrap(), broken);
    assert_eq!(std::fs::read_to_string(root.join("ok.sv")).unwrap(), FORMATTED);
}

#[test]
fn unsupported_syntax_warns_with_the_file_and_line() {
    let root = tempdir("warn");
    std::fs::write(root.join("m.sv"), UNSUPPORTED).unwrap();
    let (code, _, stderr) = huddle(&["m.sv"], &root);
    assert_eq!(code, 0);
    assert!(stderr.contains("warning: m.sv: line 2: kept as written"), "{stderr}");
    assert_eq!(std::fs::read_to_string(root.join("m.sv")).unwrap(), UNSUPPORTED);
}

#[test]
fn quiet_hides_warnings() {
    let root = tempdir("quiet");
    std::fs::write(root.join("m.sv"), UNSUPPORTED).unwrap();
    let (code, _, stderr) = huddle(&["-q", "m.sv"], &root);
    assert_eq!((code, stderr.as_str()), (0, ""));
}

#[test]
fn strict_makes_unsupported_syntax_an_error_and_writes_nothing() {
    let root = tempdir("strict");
    let unformatted_unsupported = UNSUPPORTED.replace("module m;", "module m;\nassign a=b;");
    std::fs::write(root.join("m.sv"), &unformatted_unsupported).unwrap();
    let (code, _, stderr) = huddle(&["--strict", "m.sv"], &root);
    assert_eq!(code, 2);
    assert!(stderr.contains("--strict"), "{stderr}");
    assert_eq!(std::fs::read_to_string(root.join("m.sv")).unwrap(), unformatted_unsupported);
}

#[test]
fn strict_on_stdin_fails_only_for_unsupported_syntax() {
    let root = tempdir("stdin-strict");
    let (code, stdout, stderr) = huddle_stdin(&["--strict"], &root, UNSUPPORTED.as_bytes());
    assert_eq!(code, 2);
    assert!(stdout.is_empty() && stderr.contains("--strict"), "{stderr}");
    let (code, stdout, stderr) = huddle_stdin(&["--strict"], &root, UNFORMATTED.as_bytes());
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(String::from_utf8(stdout).unwrap(), FORMATTED);
}

#[test]
fn crlf_and_byte_order_mark_survive_in_place_formatting() {
    let root = tempdir("crlf-bom");
    std::fs::write(root.join("m.sv"), format!("\u{feff}{}", UNFORMATTED.replace('\n', "\r\n"))).unwrap();
    let (code, _, stderr) = huddle(&["m.sv"], &root);
    assert_eq!(code, 0, "{stderr}");
    let expected = format!("\u{feff}{}", FORMATTED.replace('\n', "\r\n"));
    assert_eq!(std::fs::read_to_string(root.join("m.sv")).unwrap(), expected);
}

#[cfg(unix)]
#[test]
fn in_place_writes_keep_permissions_and_follow_symlinks() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempdir("perms");
    std::fs::write(root.join("real.sv"), UNFORMATTED).unwrap();
    std::fs::set_permissions(root.join("real.sv"), std::fs::Permissions::from_mode(0o640)).unwrap();
    std::os::unix::fs::symlink("real.sv", root.join("link.sv")).unwrap();
    let (code, _, stderr) = huddle(&["link.sv"], &root);
    assert_eq!(code, 0, "{stderr}");
    assert!(std::fs::symlink_metadata(root.join("link.sv")).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read_to_string(root.join("real.sv")).unwrap(), FORMATTED);
    let mode = std::fs::metadata(root.join("real.sv")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
    // No temporary file is left behind.
    let names: Vec<_> = std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
}

#[test]
fn formatting_many_files_gives_the_same_result_as_one_at_a_time() {
    let root = tempdir("many");
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    let mut copied = Vec::new();
    for entry in std::fs::read_dir(&cases).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        let is_input = ["sv", "v", "vhd"].iter().any(|e| name.ends_with(&format!(".{e}")));
        if !is_input || name.contains(".expected.") || cases.join(format!("{}.toml", name.split('.').next().unwrap())).exists() {
            continue;
        }
        std::fs::copy(&path, root.join(&name)).unwrap();
        copied.push(name);
    }
    let (code, _, stderr) = huddle(&["-q", "."], &root);
    assert_eq!(code, 0, "{stderr}");
    for name in &copied {
        let (_, one, _) = huddle_stdin(&["--stdin-filepath", name], &root, std::fs::read(cases.join(name)).unwrap().as_slice());
        assert_eq!(std::fs::read(root.join(name)).unwrap(), one, "{name}");
    }
    let (code, stdout, _) = huddle(&["--check", "-q", "."], &root);
    assert_eq!((code, stdout.as_str()), (0, ""));
}
