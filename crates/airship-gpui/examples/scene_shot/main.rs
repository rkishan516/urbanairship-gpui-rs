//! Draws in-app scenes in a real GPUI window and takes pictures of them.
//!
//! `tools/scene-parity/README.md` says how to run it and what it writes.

mod args;
mod flow;
mod images;
mod result;
mod runner;
mod scene_file;
mod shot;
mod stage;
mod tree;
mod uia;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args = match args::Args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(reason) => {
            eprintln!("scene_shot: {reason}\n\n{}", args::USAGE);
            return ExitCode::from(runner::REFUSED);
        }
    };
    let plan = match runner::Plan::read(args, &|name| std::env::var(name).ok()) {
        Ok(plan) => plan,
        Err(reason) => {
            eprintln!("scene_shot: {reason}");
            return ExitCode::from(runner::REFUSED);
        }
    };
    ExitCode::from(runner::run(plan))
}
