//! Runs a flow file with this SDK and no window. See `README.md` beside this file.

mod tool;

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let code = tool::cli(
        std::env::args().skip(1),
        |name| std::env::var(name).ok(),
        &mut std::io::stdout(),
    )
    .await;
    ExitCode::from(code)
}
