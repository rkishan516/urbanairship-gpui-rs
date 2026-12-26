//! Draws in-app scenes in a real GPUI window and takes pictures of them.
//!
//! `tools/scene-parity/README.md` says how to run it and what it writes.

mod args;
mod flow;
mod images;
#[path = "../../src/inline_image.rs"]
mod inline_image;
mod outputs;
mod pictures;
mod result;
mod runner;
mod scene_file;
mod sdk;
mod shapes;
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
    let environment = |name: &str| std::env::var(name).ok();
    let plan = match runner::Plan::read(args, &environment) {
        Ok(plan) => plan,
        Err(reason) => {
            // It may quote a value of the flow that stands in the wrong place.
            let token = environment("AIRSHIP_TOKEN").unwrap_or_default();
            eprintln!("scene_shot: {}", result::without(&reason, &[&token]));
            return ExitCode::from(runner::REFUSED);
        }
    };
    ExitCode::from(runner::run(plan))
}
