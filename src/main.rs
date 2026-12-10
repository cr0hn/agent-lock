//! `agent-lock` command line.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use agent_lock::diff::{self, Report};
use agent_lock::lock::DEFAULT_LOCK_PATH;
use agent_lock::{Component, Lock, Result, audit, read_manifests, render};
use clap::{Args, Parser, Subcommand, ValueEnum};

/// Pin and verify the observable configuration of AI agents.
///
/// Exit codes: 0 = matches / success, 1 = differences found (verify),
/// 2 = invalid input or lock, missing required evidence, or any other error.
#[derive(Parser)]
#[command(version, about, long_about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create or update the lockfile from the current manifests.
    Generate {
        #[command(flatten)]
        input: Input,
        #[command(flatten)]
        lock: LockPath,
    },
    /// Check that the current manifests match the lockfile. Never writes.
    Verify {
        #[command(flatten)]
        input: Input,
        #[command(flatten)]
        lock: LockPath,
        #[command(flatten)]
        require: Require,
        #[command(flatten)]
        format: Format,
    },
    /// Show differences: lockfile vs current manifests, or between two lockfiles.
    Diff {
        /// Two lockfiles to compare, OLD then NEW (e.g. base branch vs pull request).
        #[arg(num_args = 2, value_names = ["OLD", "NEW"], conflicts_with_all = ["manifest", "lock"])]
        locks: Vec<PathBuf>,
        /// Manifest(s) to compare against the lockfile.
        #[arg(short, long = "manifest", value_name = "FILE")]
        manifest: Vec<PathBuf>,
        /// Lockfile to compare against the manifests.
        #[arg(short, long, value_name = "FILE")]
        lock: Option<PathBuf>,
        /// Directory relative paths in the manifests resolve against.
        #[arg(long, value_name = "DIR", default_value = ".")]
        root: PathBuf,
        #[command(flatten)]
        format: Format,
    },
    /// Report what the lockfile pins by content, by reference, and what is unresolved.
    Audit {
        #[command(flatten)]
        lock: LockPath,
        #[command(flatten)]
        require: Require,
        #[command(flatten)]
        format: Format,
    },
    /// Print the JSON Schema of the manifest or lockfile format.
    Schema {
        /// Which document.
        #[arg(value_enum)]
        document: Document,
    },
}

#[derive(Args)]
struct Input {
    /// Manifest file(s) produced by your exporter; `-` reads standard input.
    #[arg(short, long = "manifest", value_name = "FILE", required = true)]
    manifest: Vec<PathBuf>,
    /// Directory relative paths in the manifests resolve against.
    #[arg(long, value_name = "DIR", default_value = ".")]
    root: PathBuf,
}

#[derive(Args)]
struct LockPath {
    /// Lockfile path.
    #[arg(short = 'l', long = "lock", value_name = "FILE", default_value = DEFAULT_LOCK_PATH)]
    path: PathBuf,
}

#[derive(Args)]
struct Require {
    /// Fail with exit code 2 unless these components carry complete evidence
    /// (nothing unresolved, no mutable model alias, skills fingerprinted, MCP catalog snapshots).
    #[arg(
        long = "require-complete",
        value_enum,
        value_delimiter = ',',
        value_name = "COMPONENT"
    )]
    components: Vec<Selector>,
}

impl Require {
    fn components(&self) -> Vec<Component> {
        if self.components.contains(&Selector::All) {
            return Component::ALL.to_vec();
        }
        self.components
            .iter()
            .filter_map(|s| s.component())
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Selector {
    All,
    Model,
    Prompts,
    Skills,
    Tools,
    Mcp,
    Guardrails,
    Permissions,
}

impl Selector {
    fn component(self) -> Option<Component> {
        Some(match self {
            Self::All => return None,
            Self::Model => Component::Model,
            Self::Prompts => Component::Prompts,
            Self::Skills => Component::Skills,
            Self::Tools => Component::Tools,
            Self::Mcp => Component::Mcp,
            Self::Guardrails => Component::Guardrails,
            Self::Permissions => Component::Permissions,
        })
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

#[derive(Clone, Copy, ValueEnum)]
enum Document {
    Manifest,
    Lock,
}

/// Writes to stdout. A closed pipe (`agent-lock audit | head`) is not an error:
/// the exit code already decided is kept. Other write errors are reported on stderr.
fn out(s: &str) {
    if let Err(e) = std::io::stdout().lock().write_all(s.as_bytes())
        && e.kind() != std::io::ErrorKind::BrokenPipe
    {
        eprintln!("error: cannot write output: {e}");
    }
}

macro_rules! outln {
    ($($arg:tt)*) => { out(&format!("{}\n", format_args!($($arg)*))) };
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

fn current(input: &Input) -> Result<Lock> {
    Lock::build(&read_manifests(&input.manifest)?, &input.root)
}

fn print_json(v: &impl serde::Serialize) {
    outln!(
        "{}",
        serde_json::to_string_pretty(v).expect("output serializes")
    );
}

/// Prints missing evidence and returns whether any was found.
fn check_required(lock: &Lock, require: &Require) -> bool {
    let gaps = audit::missing_evidence(lock, &require.components());
    for g in &gaps {
        eprintln!("missing required evidence: {g}");
    }
    !gaps.is_empty()
}

fn run(command: Command) -> Result<ExitCode> {
    match command {
        Command::Generate { input, lock } => {
            let new = current(&input)?;
            let written = new.write(&lock.path)?;
            let state = if written { "wrote" } else { "unchanged" };
            outln!(
                "{state} {} ({} agent(s))",
                lock.path.display(),
                new.agents.len()
            );
            Ok(ExitCode::SUCCESS)
        }
        Command::Verify {
            input,
            lock,
            require,
            format,
        } => {
            let approved = Lock::read(&lock.path)?;
            let new = current(&input)?;
            if check_required(&new, &require) {
                return Ok(ExitCode::from(2));
            }
            let report = diff::compare(&approved, &new);
            output(&report, format.format);
            if report.changes.is_empty() {
                if format.format == OutputFormat::Text {
                    outln!("{} matches the current configuration", lock.path.display());
                }
                Ok(ExitCode::SUCCESS)
            } else {
                if format.format == OutputFormat::Text {
                    outln!(
                        "\n{} does not match. Review the changes, then run `agent-lock generate` and commit the lockfile.",
                        lock.path.display()
                    );
                }
                Ok(ExitCode::from(1))
            }
        }
        Command::Diff {
            locks,
            manifest,
            lock,
            root,
            format,
        } => {
            let report = if let [old, new] = locks.as_slice() {
                diff::compare(&Lock::read(old)?, &Lock::read(new)?)
            } else if manifest.is_empty() {
                return Err(agent_lock::Error::invalid(
                    "diff",
                    "give two lockfiles (OLD NEW) or --manifest",
                ));
            } else {
                let lock = lock.unwrap_or_else(|| PathBuf::from(DEFAULT_LOCK_PATH));
                let input = Input { manifest, root };
                diff::compare(&Lock::read(&lock)?, &current(&input)?)
            };
            output(&report, format.format);
            if format.format == OutputFormat::Text && report.changes.is_empty() {
                outln!("no differences");
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Audit {
            lock,
            require,
            format,
        } => {
            let l = Lock::read(&lock.path)?;
            let entries = audit::audit(&l);
            match format.format {
                OutputFormat::Text => out(&render::audit(&entries)),
                OutputFormat::Json => print_json(&entries),
            }
            Ok(if check_required(&l, &require) {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            })
        }
        Command::Schema { document } => {
            print_json(&match document {
                Document::Manifest => agent_lock::manifest_schema(),
                Document::Lock => agent_lock::lock_schema(),
            });
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn output(report: &Report, format: OutputFormat) {
    match format {
        OutputFormat::Text => out(&render::report(report)),
        OutputFormat::Json => print_json(report),
    }
}
