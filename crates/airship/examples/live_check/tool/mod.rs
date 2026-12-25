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

exit code:
  0  every step worked, every request got an answer with a status below 400, and the SDK
     shut down in order
  1  a step failed, a request was refused or got no answer, the run was interrupted, or the
     SDK did not shut down in order
  2  the flow could not be run";

/// Runs the tool and returns its exit code. `env` is the environment that the flow reads its
/// `${NAME}` values from. The run ends early, but in order, when `stop` is over.
pub async fn cli(
    args: impl IntoIterator<Item = String>,
    env: impl Fn(&str) -> Option<String>,
    stop: impl Future<Output = ()>,
    out: &mut dyn Write,
) -> u8 {
    // Made before the flow is read: an error in the flow may repeat what a variable holds.
    let secret = Secret::default();
    let mut console = Console::new(out, secret.clone());
    match check(args, &env, secret, stop, &mut console).await {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(error) => {
            console.line(format!("live_check: {error}"));
            2
        }
    }
}

/// Says whether nothing went wrong in the run.
async fn check(
    args: impl IntoIterator<Item = String>,
    env: &dyn Fn(&str) -> Option<String>,
    secret: Secret,
    stop: impl Future<Output = ()>,
    console: &mut Console<'_>,
) -> Result<bool, String> {
    let Some(args) = Args::read(args)? else {
        console.line(USAGE);
        return Ok(true);
    };
    let text = fs::read_to_string(&args.flow)
        .map_err(|error| format!("cannot read {}: {error}", args.flow.display()))?;
    let flow = flow::parse(&text, env, &secret)?;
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
    let stop = async {
        stop.await;
        console.line("live_check: interrupted, shutting down the SDK");
    };
    let report = run::run(&flow, args.storage.as_deref(), &output, stop).await?;
    report::write(&report, &output)?;
    report::print(&report, &output, console);
    Ok(report.is_ok())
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
