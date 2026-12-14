use gp_driver::{
    IdentityDigests, LensChoice, LineLink, MemoryCap, Options, Outcome, Pace, RunSpec, RunState, SMOKE_SPEC,
    SpecId, Stamp, StepperError, TeachError, Teacher, check_smoke, parse_spec_file,
    particle_state_bits_equal, slice_benchmark_fixture, stream, write_rollout_tables,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[allow(
    clippy::disallowed_types,
    reason = "wall-clock benchmark measurement for rollout only; no wall clock reaches state, seal, or ledger"
)]
mod clock {
    use std::time::Instant;

    pub(crate) struct Stopwatch(Instant);
    impl Stopwatch {
        pub(crate) fn start() -> Self {
            Self(Instant::now())
        }
        pub(crate) fn ms(&self) -> f64 {
            self.0.elapsed().as_secs_f64() * 1000.0
        }
    }
}

const USAGE: &str = "usage:
  gp-driver smoke --out DIR [--source-commit SHA]
  gp-driver run SPEC --out DIR [--lens arena|bedside] [--memory-cap-gb N] [--source-commit SHA]
  gp-driver checkpoint SPEC --at-ms MS --out BUNDLE_DIR [--lens arena|bedside] [--memory-cap-gb N] [--source-commit SHA]
  gp-driver branch --from BUNDLE_DIR --out DIR [--lens arena|bedside] [--memory-cap-gb N] [--source-commit SHA] SPEC...
  gp-driver rollout --benchmark [--particles N] [--steps N] [--dt-ms N] [--out DIR]
  gp-driver rollout --spec FILE [--out DIR]
  gp-driver stream SPEC [--lens bedside|arena] [--port N] [--pace RATE|pause|unbounded] [--wait-for-client]
  gp-driver interact SPEC --out DIR [--memory-cap-gb N] [--source-commit SHA]
  gp-driver status --out DIR --identity A0-SUMMARY [--lens arena|bedside] SPEC...
stream serves GET /events and POST /pace (a rate, pause, resume or unbounded) on 127.0.0.1.
The default port is 8787 and the default pace is 1. Port 0 prints the assigned port.
Stream uses the bedside lens by default. Run and status use the lens in the saved spec.
interact writes one JSON line per beat on stdout and takes one answer line on stdin, none or an event line,
and reports on stderr. Exit 0: written or present. 1: an error or a live partial. 2: usage or a spec. 3: a fault.";

const DEFAULT_CAP_GB: u32 = 8;

enum Failure {
    Usage(String),
    Teach(TeachError),
    Stepper(StepperError),
}
impl From<TeachError> for Failure {
    fn from(error: TeachError) -> Self {
        Self::Teach(error)
    }
}
impl From<StepperError> for Failure {
    fn from(error: StepperError) -> Self {
        Self::Stepper(error)
    }
}
impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::Teach(TeachError::Io(error))
    }
}

enum Command {
    Smoke {
        out: PathBuf,
        options: Options,
    },
    Run {
        spec: PathBuf,
        out: PathBuf,
        options: Options,
        closed: bool,
        lens: Option<LensChoice>,
    },
    Checkpoint {
        spec: PathBuf,
        at_ms: u32,
        out: PathBuf,
        options: Options,
        lens: Option<LensChoice>,
    },
    Branch {
        from: PathBuf,
        out: PathBuf,
        specs: Vec<PathBuf>,
        options: Options,
        lens: Option<LensChoice>,
    },
    RolloutBenchmark {
        particles: usize,
        steps: u64,
        dt_ms: u64,
        out: Option<PathBuf>,
    },
    RolloutSpec {
        spec: PathBuf,
        out: Option<PathBuf>,
    },
    Stream {
        spec: PathBuf,
        port: u16,
        pace: Pace,
        lens: LensChoice,
        wait_for_client: bool,
    },
    Status {
        out: PathBuf,
        identity: PathBuf,
        specs: Vec<PathBuf>,
        lens: Option<LensChoice>,
    },
}

fn command(arguments: &[String]) -> Result<Command, String> {
    let (verb, rest) = arguments.split_first().ok_or("no command")?;
    let mut positional = Vec::new();
    let mut flags = BTreeMap::new();
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match word.strip_prefix("--") {
            Some(flag) => {
                let value = if flag == "wait-for-client" || flag == "benchmark" {
                    String::new()
                } else {
                    words.next().ok_or(format!("--{flag} takes a value"))?.clone()
                };
                if flags.insert(flag.to_string(), value).is_some() {
                    return Err(format!("--{flag} given twice"));
                }
            }
            None => positional.push(PathBuf::from(word)),
        }
    }
    let allowed: &[&str] = match verb.as_str() {
        "smoke" => &["out", "source-commit"],
        "run" => &["out", "lens", "memory-cap-gb", "source-commit"],
        "checkpoint" => &["at-ms", "out", "lens", "memory-cap-gb", "source-commit"],
        "branch" => &["from", "out", "lens", "memory-cap-gb", "source-commit"],
        "rollout" => &["benchmark", "particles", "steps", "dt-ms", "spec", "out"],
        "interact" => &["out", "memory-cap-gb", "source-commit"],
        "stream" => &["lens", "port", "pace", "wait-for-client"],
        "status" => &["out", "identity", "lens"],
        other => return Err(format!("no command {other}")),
    };
    if let Some(flag) = flags.keys().find(|flag| !allowed.contains(&flag.as_str())) {
        return Err(format!("{verb} takes no --{flag}"));
    }
    if verb == "rollout" {
        if !positional.is_empty() {
            return Err("rollout takes flags, not positional paths".to_string());
        }
        let out = flags.get("out").map(PathBuf::from);
        if flags.contains_key("benchmark") {
            if flags.contains_key("spec") {
                return Err("rollout takes --benchmark or --spec, not both".to_string());
            }
            let particles = flags
                .get("particles")
                .map(|v| v.parse().map_err(|_| format!("invalid --particles {v}")))
                .transpose()?
                .unwrap_or(64);
            let steps = flags
                .get("steps")
                .map(|v| v.parse().map_err(|_| format!("invalid --steps {v}")))
                .transpose()?
                .unwrap_or(3000);
            let dt_ms = flags
                .get("dt-ms")
                .map(|v| v.parse().map_err(|_| format!("invalid --dt-ms {v}")))
                .transpose()?
                .unwrap_or(100);
            return Ok(Command::RolloutBenchmark {
                particles,
                steps,
                dt_ms,
                out,
            });
        }
        let spec = PathBuf::from(
            flags
                .get("spec")
                .ok_or("rollout requires --benchmark or --spec FILE")?,
        );
        return Ok(Command::RolloutSpec { spec, out });
    }
    let lens = flags.get("lens").map(|word| word.parse()).transpose()?;
    if verb == "stream" {
        let [spec] = positional.as_slice() else {
            return Err("stream takes one spec".to_string());
        };
        return Ok(Command::Stream {
            spec: spec.clone(),
            port: flags
                .get("port")
                .map(|port| port.parse().map_err(|_| format!("invalid port {port}")))
                .transpose()?
                .unwrap_or(8787),
            pace: flags
                .get("pace")
                .map(|word| word.parse())
                .transpose()?
                .unwrap_or(Pace::REAL_TIME),
            lens: lens.unwrap_or(LensChoice::Bedside),
            wait_for_client: flags.contains_key("wait-for-client"),
        });
    }
    let out = PathBuf::from(flags.get("out").ok_or("--out DIR is required")?);
    let cap = match flags.get("memory-cap-gb") {
        Some(given) => MemoryCap::gb(given.parse().map_err(|_| format!("--memory-cap-gb {given}"))?),
        None => MemoryCap::gb(DEFAULT_CAP_GB),
    };
    let source_commit = flags
        .get("source-commit")
        .cloned()
        .unwrap_or_else(|| "unrecorded".to_string());
    let options = Options { cap, source_commit };
    let closed = verb == "interact";
    match (verb.as_str(), positional.len()) {
        ("smoke", 0) => Ok(Command::Smoke { out, options }),
        ("run" | "interact", 1) => Ok(Command::Run {
            spec: positional.remove(0),
            out,
            options,
            closed,
            lens,
        }),
        ("checkpoint", 1) => {
            let at_ms = flags
                .get("at-ms")
                .ok_or("checkpoint requires --at-ms MS")?
                .parse()
                .map_err(|_| "invalid --at-ms".to_string())?;
            Ok(Command::Checkpoint {
                spec: positional.remove(0),
                at_ms,
                out,
                options,
                lens,
            })
        }
        ("branch", 1..) => Ok(Command::Branch {
            from: PathBuf::from(flags.get("from").ok_or("branch requires --from BUNDLE_DIR")?),
            out,
            specs: positional,
            options,
            lens,
        }),
        ("status", 1..) => Ok(Command::Status {
            lens,
            out,
            identity: PathBuf::from(flags.get("identity").ok_or("--identity A0-SUMMARY is required")?),
            specs: positional,
        }),
        _ => Err(format!("{verb}: wrong arguments")),
    }
}

fn spec_at(path: &Path, lens: Option<LensChoice>) -> Result<RunSpec, Failure> {
    let text =
        fs::read_to_string(path).map_err(|error| Failure::Usage(format!("{}: {error}", path.display())))?;
    let spec =
        RunSpec::parse(&text).map_err(|error| Failure::Usage(format!("{}: {error}", path.display())))?;
    Ok(match lens {
        Some(choice) => spec.with_lens(choice),
        None => spec,
    })
}

fn outcome(id: SpecId, outcome: &Outcome) -> (String, u8) {
    let (word, path, code) = match outcome {
        Outcome::AlreadyPresent(path) => ("present", path, 0),
        Outcome::Complete(path) => ("complete", path, 0),
        Outcome::AlreadyFaulted(path) | Outcome::Faulted(path) => ("fault", path, 3),
    };
    (format!("{word} {id} {}", path.display()), code)
}

fn run(
    spec: &Path,
    out: &Path,
    options: &Options,
    closed: bool,
    lens: Option<LensChoice>,
) -> Result<u8, Failure> {
    let spec = spec_at(spec, lens)?;
    let teacher = Teacher::new(spec.core())?;
    let result = if closed {
        teacher.interact(&spec, &mut LineLink::stdio(), options, out)?
    } else {
        teacher.run(&spec, options, out)?
    };
    let (line, code) = outcome(spec.id(), &result);
    if closed {
        eprintln!("{line}");
    } else {
        println!("{line}");
    }
    Ok(code)
}

fn smoke(out: &Path, options: &Options) -> Result<u8, Failure> {
    let spec =
        RunSpec::parse(SMOKE_SPEC).map_err(|error| Failure::Usage(format!("the smoke spec: {error}")))?;
    let teacher = Teacher::new(spec.core())?;
    let result = teacher.run(&spec, options, out)?;
    let (line, _) = outcome(spec.id(), &result);
    println!("{line}");
    let directory = match &result {
        Outcome::AlreadyPresent(path) | Outcome::Complete(path) => path,
        Outcome::AlreadyFaulted(_) | Outcome::Faulted(_) => {
            println!("smoke: failed: the run faulted");
            return Ok(1);
        }
    };
    print!("{}", fs::read_to_string(directory.join(gp_driver::SUMMARY))?);
    match check_smoke(directory) {
        Ok(checks) => {
            for check in checks {
                println!("smoke: {check}");
            }
            println!("smoke: passed");
            Ok(0)
        }
        Err(failure) => {
            println!("smoke: failed: {failure}");
            Ok(1)
        }
    }
}

fn status(out: &Path, identity: &Path, specs: &[PathBuf], lens: Option<LensChoice>) -> Result<u8, Failure> {
    let identity = IdentityDigests::read(identity)?;
    let mut code = 0;
    for path in specs {
        let spec = match spec_at(path, lens) {
            Ok(spec) => spec,
            Err(Failure::Usage(error)) => {
                println!("invalid {error}");
                code = 2;
                continue;
            }
            Err(failure) => return Err(failure),
        };
        let id = spec.id();
        let state = RunState::of(out, id)?;
        let word = match &state {
            RunState::Present(made_by) if *made_by != identity => "stale",
            state => state.word(),
        };
        let held = matches!(state, RunState::Partial { held: true, .. });
        let suffix = if held { " held" } else { "" };
        println!("{word} {id} {}{suffix}", path.display());
    }
    Ok(code)
}

fn checkpoint_cmd(
    spec_path: &Path,
    at_ms: u32,
    out: &Path,
    options: &Options,
    lens: Option<LensChoice>,
) -> Result<u8, Failure> {
    let spec = spec_at(spec_path, lens)?;
    let at = Stamp::after_anchor_ms(at_ms)
        .ok_or_else(|| Failure::Usage(format!("--at-ms {at_ms} is before the 1000 ms fence")))?;
    let teacher = Teacher::new(spec.core())?;
    let bundle = teacher.save_checkpoint(&spec, at, options, out)?;
    println!("checkpoint {} {}", spec.id(), bundle.display());
    Ok(0)
}

fn branch_cmd(
    from: &Path,
    out: &Path,
    specs: &[PathBuf],
    options: &Options,
    lens: Option<LensChoice>,
) -> Result<u8, Failure> {
    let mut loaded = Vec::with_capacity(specs.len());
    for path in specs {
        loaded.push(spec_at(path, lens)?);
    }
    let teacher = Teacher::new(loaded[0].core())?;
    let mut exit_code = 0u8;
    for spec in loaded {
        let result = teacher.resume_branch(from, &spec, options, out)?;
        let (line, code) = outcome(spec.id(), &result);
        println!("{line}");
        if code != 0 {
            exit_code = code;
        }
    }
    Ok(exit_code)
}

fn rollout_benchmark(particles: usize, steps: u64, dt_ms: u64, out: Option<&Path>) -> Result<u8, Failure> {
    if particles == 0 || steps == 0 || dt_ms == 0 {
        return Err(Failure::Usage(
            "particles, steps, and dt-ms must be positive".to_string(),
        ));
    }
    let (system, mut batch_states, traits, drive) = slice_benchmark_fixture(particles, dt_ms);
    let until_ns = steps * dt_ms * 1_000_000;
    let single_initial = batch_states[0].clone();

    let watch = clock::Stopwatch::start();
    let max_ledger_ratio = system.rollout_batch(&mut batch_states, &traits, &drive, until_ns)?;
    let wall_ms = watch.ms();

    let mut solo_state = single_initial;
    let solo_ratio = system.advance_particle(0, &mut solo_state, &traits[0], &drive, until_ns)?;
    let worst_ratio = if solo_ratio > max_ledger_ratio {
        solo_ratio
    } else {
        max_ledger_ratio
    };
    let batch_bit_parity = particle_state_bits_equal(&solo_state, &batch_states[0]);
    if let Some(dir) = out {
        write_rollout_tables(dir, &system, &batch_states)?;
    }
    let total_halvings: u64 = batch_states.iter().map(|s| s.halvings).sum();
    let total_excursions: u64 = batch_states.iter().map(|s| s.excursions).sum();
    println!(
        "{{\"particles\":{particles},\"steps\":{steps},\"dt_ms\":{dt_ms},\"wall_ms\":{wall_ms:.3},\"batch_bit_parity\":{batch_bit_parity},\"max_ledger_ratio\":{worst_ratio:.6},\"halvings\":{total_halvings},\"excursions\":{total_excursions}}}"
    );
    Ok(if batch_bit_parity { 0 } else { 1 })
}

fn rollout_spec(spec_path: &Path, out: Option<&Path>) -> Result<u8, Failure> {
    let text = fs::read_to_string(spec_path)?;
    let parsed = parse_spec_file(&text)?;
    let (system, mut states, traits, drive, until_ns) = (
        parsed.system,
        parsed.states,
        parsed.traits,
        parsed.drive,
        parsed.until_ns,
    );
    let first_initial = states.first().cloned();
    let watch = clock::Stopwatch::start();
    let max_ledger_ratio = system.rollout_batch(&mut states, &traits, &drive, until_ns)?;
    let wall_ms = watch.ms();
    let batch_bit_parity = if let Some(mut solo) = first_initial {
        system.advance_particle(0, &mut solo, &traits[0], &drive, until_ns)?;
        particle_state_bits_equal(&solo, &states[0])
    } else {
        true
    };
    if let Some(dir) = out {
        write_rollout_tables(dir, &system, &states)?;
    }
    let particles = states.len();
    let steps = until_ns / system.dt_ns;
    let total_halvings: u64 = states.iter().map(|s| s.halvings).sum();
    let total_excursions: u64 = states.iter().map(|s| s.excursions).sum();
    println!(
        "{{\"particles\":{particles},\"steps\":{steps},\"dt_ms\":{},\"wall_ms\":{wall_ms:.3},\"batch_bit_parity\":{batch_bit_parity},\"max_ledger_ratio\":{max_ledger_ratio:.6},\"halvings\":{total_halvings},\"excursions\":{total_excursions}}}",
        system.dt_ns / 1_000_000
    );
    Ok(if batch_bit_parity { 0 } else { 1 })
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let result = match command(&arguments) {
        Err(error) => Err(Failure::Usage(error)),
        Ok(Command::Smoke { out, options }) => smoke(&out, &options),
        Ok(Command::Run {
            spec,
            out,
            options,
            closed,
            lens,
        }) => run(&spec, &out, &options, closed, lens),
        Ok(Command::Checkpoint {
            spec,
            at_ms,
            out,
            options,
            lens,
        }) => checkpoint_cmd(&spec, at_ms, &out, &options, lens),
        Ok(Command::Branch {
            from,
            out,
            specs,
            options,
            lens,
        }) => branch_cmd(&from, &out, &specs, &options, lens),
        Ok(Command::RolloutBenchmark {
            particles,
            steps,
            dt_ms,
            out,
        }) => rollout_benchmark(particles, steps, dt_ms, out.as_deref()),
        Ok(Command::RolloutSpec { spec, out }) => rollout_spec(&spec, out.as_deref()),
        Ok(Command::Stream {
            spec,
            port,
            pace,
            lens,
            wait_for_client,
        }) => spec_at(&spec, Some(lens)).and_then(|spec| {
            stream(&spec, port, pace, wait_for_client)?;
            Ok(0)
        }),
        Ok(Command::Status {
            out,
            identity,
            specs,
            lens,
        }) => status(&out, &identity, &specs, lens),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(Failure::Usage(error)) => {
            eprintln!("gp-driver: {error}\n{USAGE}");
            ExitCode::from(2)
        }
        Err(Failure::Teach(error)) => {
            let code = match error {
                TeachError::StreamFault(_) => 3,
                TeachError::StreamSpec => 2,
                _ => 1,
            };
            eprintln!("gp-driver: {error}");
            ExitCode::from(code)
        }
        Err(Failure::Stepper(error)) => {
            eprintln!("gp-driver: {error}");
            ExitCode::from(1)
        }
    }
}
