//! `ai-lockfile` command line.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ai_lockfile::audit::{self, Requirement};
use ai_lockfile::diff::{self, Report};
use ai_lockfile::lock::{DEFAULT_LOCK_PATH, write_atomic};
use ai_lockfile::rules::Ecosystem;
use ai_lockfile::{Lock, Result, RuleSet, cyclonedx, scan};
use clap::{Args, Parser, Subcommand, ValueEnum};

/// Lockfile for the AI and agent side of a project: frameworks, provider SDKs, models,
/// guardrails, settings, tools, MCP servers, prompts and skills, found by scanning
/// Python and TypeScript code without running it.
///
/// Exit codes: 0 = success / matches, 1 = the project differs from ai.lock (verify),
/// 2 = error, invalid lock, or a --require policy failed.
#[derive(Parser)]
#[command(version, about, long_about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Scan the project and write ai.lock.
    Generate {
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        tests: Tests,
    },
    /// Scan the project and check it matches ai.lock. Never writes.
    Verify {
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        require: Require,
        #[command(flatten)]
        format: Format,
    },
    /// Show differences: ai.lock vs the project, or between two lockfiles.
    #[command(override_usage = "ai-lockfile diff [OPTIONS] [OLD NEW]")]
    Diff {
        /// Two lockfiles, OLD then NEW (e.g. base branch vs pull request). With them, the project
        /// is not scanned and `--root` and `--lock` are ignored. The exit code is 0 even when there are differences.
        #[arg(num_args = 2, value_names = ["OLD", "NEW"])]
        locks: Vec<PathBuf>,
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        format: Format,
    },
    /// Summarize what ai.lock pins and what it cannot.
    Audit {
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        require: Require,
        #[command(flatten)]
        format: Format,
    },
    /// Export ai.lock as a CycloneDX 1.6 BOM (JSON).
    Export {
        #[command(flatten)]
        target: Target,
        /// Output file; standard output when absent.
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
    },
    /// List what the embedded rules detect.
    Rules,
}

#[derive(Args)]
struct Target {
    /// Project root to scan.
    #[arg(long, value_name = "DIR", default_value = ".")]
    root: PathBuf,
    /// Lockfile path (default: ai.lock in the project root).
    #[arg(short = 'l', long = "lock", value_name = "FILE")]
    lock: Option<PathBuf>,
}

impl Target {
    fn lock_path(&self) -> PathBuf {
        self.lock
            .clone()
            .unwrap_or_else(|| self.root.join(DEFAULT_LOCK_PATH))
    }
}

#[derive(Args)]
struct Tests {
    /// Also scan test code: directories such as `test`, `tests`, `__tests__`, `fixtures`, `e2e`
    /// and `spec`, and files such as `test_*.py`, `*_test.py`, `conftest.py`, `*.test.*` and
    /// `*.spec.*` (full list: docs/format.md). Recorded in ai.lock and kept by later runs;
    /// `verify` and `diff` read it from there.
    #[arg(long, conflicts_with = "exclude_tests")]
    include_tests: bool,
    /// Stop scanning test code (undoes a recorded `--include-tests`).
    #[arg(long)]
    exclude_tests: bool,
}

#[derive(Args)]
struct Require {
    /// Fail with exit code 2 unless these policies hold (comma separated).
    #[arg(long, value_enum, value_delimiter = ',', value_name = "POLICY")]
    require: Vec<Policy>,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Policy {
    /// Every model is a pinned snapshot.
    PinnedModels,
    /// Every MCP server launched from a package fixes its version.
    PinnedMcp,
    /// Every component has a version resolved by a lockfile.
    ResolvedVersions,
    /// At least one guardrail is present.
    Guardrails,
}

impl Require {
    fn requirements(&self) -> Vec<Requirement> {
        self.require
            .iter()
            .map(|p| match p {
                Policy::PinnedModels => Requirement::PinnedModels,
                Policy::PinnedMcp => Requirement::PinnedMcp,
                Policy::ResolvedVersions => Requirement::ResolvedVersions,
                Policy::Guardrails => Requirement::Guardrails,
            })
            .collect()
    }
}

#[derive(Args)]
struct Format {
    /// Output format.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

/// Writes to stdout. A closed pipe (`ai-lockfile audit | head`) is not an error:
/// the exit code already decided is kept. Other write errors are reported on stderr.
fn out(s: &str) {
    if let Err(e) = std::io::stdout().lock().write_all(s.as_bytes())
        && e.kind() != std::io::ErrorKind::BrokenPipe
    {
        eprintln!("error: cannot write output: {e}");
    }
}

fn json(v: &impl serde::Serialize) -> String {
    let mut s = serde_json::to_string_pretty(v).expect("output serializes");
    s.push('\n');
    s
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.command) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}

/// Scans the project the way the committed lock says (`include-tests`).
fn current(root: &Path, rules: &RuleSet, committed: &Lock) -> Result<Lock> {
    let mut lock = scan::scan(root, rules, committed.include_tests)?;
    lock.include_tests = committed.include_tests;
    Ok(lock)
}

/// Prints failed policies and returns whether any failed.
fn failed(lock: &Lock, require: &Require) -> bool {
    let gaps = audit::check(lock, &require.requirements());
    for g in &gaps {
        eprintln!("policy failed: {g}");
    }
    !gaps.is_empty()
}

fn report(r: &Report, format: OutputFormat) {
    match format {
        OutputFormat::Text => out(&diff::render(r)),
        OutputFormat::Json => out(&json(r)),
    }
}

fn run(command: Command) -> Result<ExitCode> {
    let rules = RuleSet::embedded()?;
    match command {
        Command::Generate { target, tests } => {
            let path = target.lock_path();
            // Sticky: without a flag, keep what the existing lock recorded.
            let include_tests = if tests.include_tests || tests.exclude_tests {
                tests.include_tests
            } else {
                Lock::read(&path).is_ok_and(|l| l.include_tests)
            };
            let lock = current(
                &target.root,
                &rules,
                &Lock {
                    include_tests,
                    ..Lock::default()
                },
            )?;
            let state = if lock.write(&path)? {
                "wrote"
            } else {
                "unchanged"
            };
            out(&format!(
                "{state} {}: {} components, {} models, {} guardrails, {} MCP servers, {} tools\n",
                path.display(),
                lock.components.len(),
                lock.models.len(),
                lock.guardrails.len(),
                lock.mcp.len(),
                lock.tools.len()
            ));
            Ok(ExitCode::SUCCESS)
        }
        Command::Verify {
            target,
            require,
            format,
        } => {
            let path = target.lock_path();
            let committed = Lock::read(&path)?;
            let now = current(&target.root, &rules, &committed)?;
            if failed(&now, &require) {
                return Ok(ExitCode::from(2));
            }
            let r = diff::compare(&committed, &now);
            report(&r, format.format);
            let text = format.format == OutputFormat::Text;
            if r.changes.is_empty() && !r.rules_changed {
                if text {
                    out(&format!("{} matches the project\n", path.display()));
                }
                Ok(ExitCode::SUCCESS)
            } else {
                if text {
                    out(&format!(
                        "\n{} does not match the project. Review the changes, run `ai-lockfile generate` and commit ai.lock.\n",
                        path.display()
                    ));
                }
                Ok(ExitCode::from(1))
            }
        }
        Command::Diff {
            locks,
            target,
            format,
        } => {
            let r = if let [old, new] = locks.as_slice() {
                diff::compare(&Lock::read(old)?, &Lock::read(new)?)
            } else {
                let committed = Lock::read(&target.lock_path())?;
                diff::compare(&committed, &current(&target.root, &rules, &committed)?)
            };
            report(&r, format.format);
            if format.format == OutputFormat::Text && r.changes.is_empty() && !r.rules_changed {
                out("no differences\n");
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Audit {
            target,
            require,
            format,
        } => {
            let lock = Lock::read(&target.lock_path())?;
            let a = audit::audit(&lock);
            match format.format {
                OutputFormat::Text => out(&audit::render(&a)),
                OutputFormat::Json => out(&json(&a)),
            }
            Ok(if failed(&lock, &require) {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            })
        }
        Command::Export { target, output } => {
            let lock = Lock::read(&target.lock_path())?;
            let bom = json(&cyclonedx::export(&lock));
            match output {
                Some(path) => {
                    write_atomic(&path, bom.as_bytes())?;
                }
                None => out(&bom),
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Rules => {
            out(&rules_listing(&rules));
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn rules_listing(rules: &RuleSet) -> String {
    let mut s = String::new();
    for p in &rules.packages {
        let kind = serde_json::to_value(p.kind).expect("kind serializes");
        let eco = if p.ecosystem == Ecosystem::Pypi {
            "python"
        } else {
            "ts/js"
        };
        let _ = writeln!(
            s,
            "{eco:<7} {:<13} {:<34} {}",
            kind.as_str().unwrap_or_default(),
            p.id,
            p.name
        );
    }
    let mut providers: Vec<&str> = rules.models.iter().map(|m| m.provider.as_str()).collect();
    providers.dedup();
    let _ = writeln!(s, "\nModel id families: {}", providers.join(", "));
    let guardrails: Vec<&str> = rules.guardrails.iter().map(|g| g.name.as_str()).collect();
    let _ = writeln!(s, "Guardrail usages: {}", guardrails.join(", "));
    s
}
