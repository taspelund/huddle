//! Benchmarks for `hdlfmt::format`.
//!
//! Three groups:
//!
//! - **scaling**: generated inputs at three sizes. Each reports the time
//!   at the largest size and the growth exponent k, where time grows as
//!   size^k between the smallest and largest sizes, and size is the larger
//!   of the input and the output. Formatting should be
//!   close to linear (k near 1); k above `MAX_EXPONENT` is reported as
//!   superlinear.
//! - **corpus**: the projects `scripts/corpus.sh` clones, if they are in
//!   $HDLFMT_CORPUS (default ~/.cache/hdlfmt-corpus). Besides time, it
//!   reports how much of the corpus hdlfmt formats: files with code kept
//!   as written, and output lines whose code, not counting a trailing
//!   comment, is longer than the width.
//! - Any argument that does not start with `--` selects benchmarks whose
//!   names contain it.
//!
//! Usage:
//!
//!   cargo bench --bench format [-- [FILTER] [--save-baseline NAME]
//!       [--baseline NAME] [--check]]
//!
//! Times are the fastest of several runs, which varies least with other
//! load on the machine.
//!
//! `--save-baseline` writes the results to target/hdlfmt-bench/NAME.toml.
//! `--baseline` compares against that file. `--check` exits with 1 if a
//! benchmark is more than `MAX_SLOWDOWN` slower than the baseline, if a
//! corpus project has more files kept as written or more overlong lines
//! than the baseline, if a scaling exponent is above `MAX_EXPONENT`, or if
//! the corpus has an internal error.

use hdlfmt::config::Config;
use hdlfmt::{Lang, format};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A time this much slower than the baseline fails `--check`.
const MAX_SLOWDOWN: f64 = 1.25;
/// A growth exponent above this fails `--check`.
const MAX_EXPONENT: f64 = 1.3;

struct Args {
    filters: Vec<String>,
    save: Option<String>,
    baseline: Option<String>,
    check: bool,
}

fn parse_args() -> Args {
    let mut args = Args { filters: Vec::new(), save: None, baseline: None, check: false };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--save-baseline" => args.save = it.next(),
            "--baseline" => args.baseline = it.next(),
            "--check" => args.check = true,
            // cargo bench passes --bench; other flags are ignored too.
            _ if a.starts_with("--") => {}
            _ => args.filters.push(a),
        }
    }
    args
}

/// Formats `src` repeatedly and returns the fastest time of one call.
/// Other work on the machine only ever adds time, so the fastest run is
/// the steadiest measure of hdlfmt itself.
fn time(src: &str, lang: Lang, cfg: &Config) -> Duration {
    // Run at least 5 times and for at least 300 ms.
    let mut samples = Vec::new();
    let start = Instant::now();
    while samples.len() < 5 || start.elapsed() < Duration::from_millis(300) {
        let t = Instant::now();
        let out = format(src, lang, cfg);
        samples.push(t.elapsed());
        std::hint::black_box(out).expect("benchmark input failed to format");
        if samples.len() >= 1000 {
            break;
        }
    }
    samples.into_iter().min().unwrap()
}

/// A generated input: `make(n)` builds an input of size n.
struct Scaling {
    name: &'static str,
    lang: Lang,
    cfg: Config,
    sizes: [usize; 3],
    make: fn(usize) -> String,
}

fn sv_rtl(n: usize) -> String {
    let mut s = String::from("module top #(parameter W = 8) (input logic clk, input logic rst_n, input logic [W-1:0] d, output logic [W-1:0] q);\n");
    for i in 0..n {
        s.push_str(&format!(
            "  logic [W-1:0] r{i}, n{i}; // stage {i}
  always_ff @(posedge clk or negedge rst_n) if (!rst_n) r{i} <= '0; else r{i} <= n{i};
  always_comb begin
    case (r{i}[1:0])
      2'd0: n{i} = r{i} + d;
      2'd1: n{i} = (r{i} << 1) ^ {{d[W-2:0], d[W-1]}};
      default: n{i} = r{i} & ~d;
    endcase
  end
  stage #(.W(W)) u_stage{i} (.clk(clk), .rst_n(rst_n), .in(r{i}), .out(), .valid(valid[{i}]));
"
        ));
    }
    s.push_str("endmodule\n");
    s
}

fn vhdl_rtl(n: usize) -> String {
    let mut s = String::from("architecture rtl of top is\n");
    for i in 0..n {
        s.push_str(&format!("  signal r{i}, n{i} : std_logic_vector(7 downto 0); -- stage {i}\n"));
    }
    s.push_str("begin\n");
    for i in 0..n {
        s.push_str(&format!(
            "  p{i} : process (clk) begin if rising_edge(clk) then if rst = '1' then r{i} <= (others => '0'); else r{i} <= n{i}; end if; end if; end process;
  n{i} <= std_logic_vector(unsigned(r{i}) + 1) when sel = '1' else r{i} xor d;
  u{i} : entity work.stage generic map (W => 8) port map (clk => clk, d => r{i}, q => open);
"
        ));
    }
    s.push_str("end architecture;\n");
    s
}

fn scaling_benchmarks() -> Vec<Scaling> {
    let d = Config::default;
    let sv = Lang::SystemVerilog;
    vec![
        Scaling { name: "scaling/sv_rtl", lang: sv, cfg: d(), sizes: [25, 100, 400], make: sv_rtl },
        Scaling {
            name: "scaling/sv_rtl_width_40",
            lang: sv,
            cfg: Config { max_width: 40, ..d() },
            sizes: [25, 100, 400],
            make: sv_rtl,
        },
        Scaling { name: "scaling/vhdl_rtl", lang: Lang::Vhdl, cfg: d(), sizes: [25, 100, 400], make: vhdl_rtl },
        Scaling {
            name: "scaling/long_sum",
            lang: sv,
            cfg: d(),
            sizes: [250, 1000, 4000],
            make: |n| {
                let terms: Vec<String> = (0..n).map(|i| format!("t{i}")).collect();
                format!("module m;\n  assign y = {};\nendmodule\n", terms.join(" + "))
            },
        },
        Scaling {
            name: "scaling/wide_concat",
            lang: sv,
            cfg: d(),
            sizes: [250, 1000, 4000],
            make: |n| {
                let items: Vec<String> = (0..n).map(|i| format!("b{i}")).collect();
                format!("module m;\n  assign y = {{{}}};\nendmodule\n", items.join(", "))
            },
        },
        Scaling {
            name: "scaling/deep_parens",
            lang: sv,
            cfg: d(),
            sizes: [100, 400, 1600],
            make: |n| format!("module m;\n  assign y = {}a{};\nendmodule\n", "(".repeat(n), " + b)".repeat(n)),
        },
        Scaling {
            name: "scaling/ternary_chain",
            lang: sv,
            cfg: d(),
            sizes: [25, 100, 400],
            make: |n| {
                let arms: String = (0..n).map(|i| format!("s{i} ? v{i} : ")).collect();
                format!("module m;\n  assign y = {arms}dflt;\nendmodule\n")
            },
        },
        Scaling {
            name: "scaling/deep_begin_end",
            lang: sv,
            cfg: d(),
            sizes: [25, 100, 400],
            make: |n| {
                format!(
                    "module m;\n  initial {}x = 1;{}\nendmodule\n",
                    "begin if (c) ".repeat(n),
                    " end".repeat(n)
                )
            },
        },
        Scaling {
            // Each condition holds an index the resolver may wrap.
            name: "scaling/deep_indexed_conditions",
            lang: sv,
            cfg: d(),
            sizes: [25, 100, 400],
            make: |n| {
                let opens: String = (0..n)
                    .map(|i| format!("if (cond_{i} && data[idx_{i}*WIDTH +: WIDTH]) begin\n"))
                    .collect();
                format!("module m;\n  always_comb begin\n{opens}x = 1;\n{}  end\nendmodule\n", "end\n".repeat(n))
            },
        },
        Scaling {
            name: "scaling/many_ports",
            lang: sv,
            cfg: d(),
            sizes: [125, 500, 2000],
            make: |n| {
                let ports: Vec<String> = (0..n).map(|i| format!("input logic [{}:0] p{i}", i % 32)).collect();
                format!("module m ({});\nendmodule\n", ports.join(", "))
            },
        },
        Scaling {
            name: "scaling/many_case_items",
            lang: sv,
            cfg: d(),
            sizes: [250, 1000, 4000],
            make: |n| {
                let items: String = (0..n).map(|i| format!("      {i}: y = v{i};\n")).collect();
                format!("module m;\n  always_comb\n    case (s)\n{items}    endcase\nendmodule\n")
            },
        },
        Scaling {
            name: "scaling/comment_lines",
            lang: sv,
            cfg: d(),
            sizes: [500, 2000, 8000],
            make: |n| {
                let lines: String = (0..n).map(|i| format!("  wire w{i}; // comment {i}\n")).collect();
                format!("module m;\n{lines}endmodule\n")
            },
        },
    ]
}

/// Everything a run measured, keyed by benchmark name: seconds for times,
/// and plain numbers for exponents and counts.
type Results = BTreeMap<String, f64>;

fn run_scaling(args: &Args, results: &mut Results, problems: &mut Vec<String>) {
    println!("{:<34} {:>12} {:>12} {:>8}", "scaling", "time", "MiB/s", "k");
    for b in scaling_benchmarks() {
        if !selected(args, b.name) {
            continue;
        }
        let inputs: Vec<String> = b.sizes.iter().map(|&n| (b.make)(n)).collect();
        let times: Vec<Duration> = inputs.iter().map(|src| time(src, b.lang, &b.cfg)).collect();
        // Deep nesting makes the output grow faster than the input, since
        // every level adds indentation, so growth is measured against the
        // larger of the two.
        let size = |src: &str| src.len().max(format(src, b.lang, &b.cfg).unwrap().text.len()) as f64;
        let size_ratio = size(&inputs[2]) / size(&inputs[0]);
        let exponent = (times[2].as_secs_f64() / times[0].as_secs_f64()).ln() / size_ratio.ln();
        let mib_per_s = inputs[2].len() as f64 / times[2].as_secs_f64() / (1 << 20) as f64;
        let flag = if exponent > MAX_EXPONENT { "  superlinear" } else { "" };
        println!("{:<34} {:>12} {:>12.2} {:>8.2}{flag}", b.name, show(times[2]), mib_per_s, exponent);
        results.insert(format!("{}/time", b.name), times[2].as_secs_f64());
        results.insert(format!("{}/exponent", b.name), exponent);
        if exponent > MAX_EXPONENT {
            problems.push(format!("{}: time grows as size^{exponent:.2}", b.name));
        }
    }
}

fn corpus_dir() -> PathBuf {
    match std::env::var_os("HDLFMT_CORPUS") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache/hdlfmt-corpus"),
    }
}

fn hdl_files(dir: &Path, out: &mut Vec<(PathBuf, Lang)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.file_name().is_some_and(|n| n == ".git") {
            continue;
        }
        if path.is_dir() {
            hdl_files(&path, out);
        } else if let Some(lang) = Lang::from_path(&path) {
            out.push((path, lang));
        }
    }
}

fn run_corpus(args: &Args, results: &mut Results, problems: &mut Vec<String>) {
    let dir = corpus_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        println!("\ncorpus: {} not found; run scripts/corpus.sh to clone it", dir.display());
        return;
    };
    let mut projects: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    projects.sort();
    projects.retain(|p| selected(args, &format!("corpus/{}", p.file_name().unwrap().to_string_lossy())));
    if projects.is_empty() {
        return;
    }
    println!(
        "\n{:<34} {:>6} {:>9} {:>10} {:>8} {:>9} {:>9} {:>9}",
        "corpus", "files", "KiB", "time", "MiB/s", "kept", "overlong", "errors"
    );
    let cfg = Config::default();
    for project in projects {
        let name = format!("corpus/{}", project.file_name().unwrap().to_string_lossy());
        let mut files = Vec::new();
        hdl_files(&project, &mut files);
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let sources: Vec<(String, Lang)> = files
            .iter()
            .filter_map(|(p, lang)| {
                let bytes = std::fs::read(p).ok()?;
                let text = String::from_utf8(bytes).unwrap_or_else(|e| e.into_bytes().into_iter().map(char::from).collect());
                Some((text, *lang))
            })
            .collect();
        let bytes: usize = sources.iter().map(|(s, _)| s.len()).sum();

        // Quality, from one pass.
        let (mut kept, mut overlong, mut errors) = (0, 0, 0);
        for (src, lang) in &sources {
            match format(src, *lang, &cfg) {
                Ok(out) => {
                    kept += usize::from(!out.warnings.is_empty());
                    overlong += out
                        .text
                        .lines()
                        .filter(|l| hdlfmt::lexer::columns(code_part(l, *lang)) as usize > cfg.max_width)
                        .count();
                }
                Err(hdlfmt::Error::Lex { .. }) => {}
                Err(_) => errors += 1,
            }
        }

        // Time: the fastest of three passes over every file, one at a time.
        let t = (0..3)
            .map(|_| {
                let t = Instant::now();
                for (src, lang) in &sources {
                    let _ = std::hint::black_box(format(src, *lang, &cfg));
                }
                t.elapsed()
            })
            .min()
            .unwrap();
        let mib_per_s = bytes as f64 / t.as_secs_f64() / (1 << 20) as f64;
        println!(
            "{name:<34} {:>6} {:>9} {:>10} {mib_per_s:>8.2} {kept:>9} {overlong:>9} {errors:>9}",
            sources.len(),
            bytes / 1024,
            show(t),
        );
        results.insert(format!("{name}/time"), t.as_secs_f64());
        results.insert(format!("{name}/files_kept_as_written"), kept as f64);
        results.insert(format!("{name}/overlong_lines"), overlong as f64);
        if errors > 0 {
            problems.push(format!("{name}: {errors} files hit an internal error"));
        }
    }
}

/// The line without its trailing line comment. A trailing comment may run
/// past the width, so only the code before it counts as overlong.
fn code_part(line: &str, lang: Lang) -> &str {
    let marker = if lang == Lang::Vhdl { "--" } else { "//" };
    let mut in_string = false;
    let mut prev = ' ';
    for (i, c) in line.char_indices() {
        if c == '"' && prev != '\\' {
            in_string = !in_string;
        } else if !in_string && line[i..].starts_with(marker) {
            return line[..i].trim_end();
        }
        prev = c;
    }
    line
}

fn selected(args: &Args, name: &str) -> bool {
    args.filters.is_empty() || args.filters.iter().any(|f| name.contains(f.as_str()))
}

fn show(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s >= 1.0 {
        format!("{s:.2} s")
    } else if s >= 1e-3 {
        format!("{:.2} ms", s * 1e3)
    } else {
        format!("{:.1} µs", s * 1e6)
    }
}

fn baseline_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("target/hdlfmt-bench").join(format!("{name}.toml"))
}

/// Prints each result next to the baseline's, and records the times that
/// got more than `MAX_SLOWDOWN` slower and the corpus counts that grew.
fn compare(name: &str, results: &Results, problems: &mut Vec<String>) {
    let path = baseline_path(name);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            problems.push(format!("reading baseline {}: {e}", path.display()));
            return;
        }
    };
    let baseline: Results = toml::from_str(&text).expect("baseline file is not valid");
    println!("\n{:<50} {:>12} {:>12} {:>8}", format!("compared with baseline {name}"), "baseline", "now", "change");
    for (key, now) in results {
        let Some(&then) = baseline.get(key) else { continue };
        let change = if then == 0.0 { 0.0 } else { (now / then - 1.0) * 100.0 };
        println!("{key:<50} {then:>12.6} {now:>12.6} {change:>7.1}%");
        if key.ends_with("/time") && *now > then * MAX_SLOWDOWN {
            problems.push(format!("{key}: {change:.0}% slower than baseline {name}"));
        }
        // More files kept as written, or more lines past the width, means
        // hdlfmt formats less of the corpus than it did.
        let is_count = key.ends_with("/files_kept_as_written") || key.ends_with("/overlong_lines");
        if is_count && now > &then {
            problems.push(format!("{key}: {then} in baseline {name}, now {now}"));
        }
    }
}

fn main() {
    let args = parse_args();
    let mut results = Results::new();
    let mut problems = Vec::new();
    run_scaling(&args, &mut results, &mut problems);
    run_corpus(&args, &mut results, &mut problems);
    if let Some(name) = &args.baseline {
        compare(name, &results, &mut problems);
    }
    if let Some(name) = &args.save {
        let path = baseline_path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, toml::to_string(&results).unwrap()).unwrap();
        println!("\nsaved baseline {}", path.display());
    }
    if !problems.is_empty() {
        println!("\nproblems:");
        for p in &problems {
            println!("  {p}");
        }
        if args.check {
            std::process::exit(1);
        }
    }
}
