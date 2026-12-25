//! The live check: a flow file run with the SDK and no window.
//!
//! The example and its test are two builds of these modules, and both enter through [`cli`].

mod flow;
mod out;
mod project;
mod record;
mod report;
mod run;
mod secret;
mod stage;

use std::{fs, io::Write, path::PathBuf};

use out::{Console, Output};
use secret::Secret;

const USAGE: &str = "\
usage: live_check --flow FILE --out DIR [--storage DIR]

  --flow FILE     the flow to run. It names the environment variables it needs.
  --out DIR       where the recording, the result and what the project serves are written
  --storage DIR   where the SDK keeps its state between runs. Without it each run is a fresh
                  install.

exit code: 0 when every step worked, 1 when a step failed, 2 when the flow could not be run";

/// Runs the tool and returns its exit code. `env` is the environment that the flow reads its
/// `${NAME}` values from.
pub async fn cli(
    args: impl IntoIterator<Item = String>,
    env: impl Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> u8 {
    let mut console = Console::new(out);
    match check(args, &env, &mut console).await {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(error) => {
            console.line(format!("live_check: {error}"));
            2
        }
    }
}

/// Says whether every step worked.
async fn check(
    args: impl IntoIterator<Item = String>,
    env: &dyn Fn(&str) -> Option<String>,
    console: &mut Console<'_>,
) -> Result<bool, String> {
    let Some(args) = Args::read(args)? else {
        console.line(USAGE);
        return Ok(true);
    };
    let text = fs::read_to_string(&args.flow)
        .map_err(|error| format!("cannot read {}: {error}", args.flow.display()))?;
    let flow = flow::parse(&text, env)?;
    let secret = Secret::of_token(&flow.settings.token);
    console.guard(secret.clone());
    // Only now, so that a flow that is refused leaves the directory as it was.
    let output = Output::prepare(&args.out, secret)?;
    console.line(format!(
        "live_check: flow {}, {} steps, against {}, {}",
        flow.name,
        flow.steps.len(),
        flow.settings.site_label,
        match &args.storage {
            Some(dir) => format!("with the install in {}", dir.display()),
            None => "as a fresh install".to_owned(),
        }
    ));
    let report = run::run(&flow, args.storage.as_deref(), &output).await?;
    report::write(&report, &output)?;
    report::print(&report, &output, console);
    Ok(report.failed == 0)
}

struct Args {
    flow: PathBuf,
    out: PathBuf,
    storage: Option<PathBuf>,
}

impl Args {
    /// `None` when the caller asks what the arguments are.
    fn read(args: impl IntoIterator<Item = String>) -> Result<Option<Self>, String> {
        let (mut flow, mut out, mut storage) = (None, None, None);
        let mut args = args.into_iter();
        while let Some(name) = args.next() {
            let place = match name.as_str() {
                "--help" | "-h" => return Ok(None),
                "--flow" => &mut flow,
                "--out" => &mut out,
                "--storage" => &mut storage,
                other => return Err(format!("unknown argument {other:?}\n\n{USAGE}")),
            };
            let value = args.next();
            let value = value.ok_or_else(|| format!("{name} needs a value\n\n{USAGE}"))?;
            *place = Some(PathBuf::from(value));
        }
        let missing = |name: &str| format!("{name} is missing\n\n{USAGE}");
        Ok(Some(Self {
            flow: flow.ok_or_else(|| missing("--flow"))?,
            out: out.ok_or_else(|| missing("--out"))?,
            storage,
        }))
    }
}
