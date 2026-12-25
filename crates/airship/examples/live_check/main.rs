//! Runs a flow file with this SDK and no window. See `README.md` beside this file.

mod tool;

use std::{process::ExitCode, sync::Arc};

use tokio::sync::Notify;

#[tokio::main]
async fn main() -> ExitCode {
    let stop = Arc::new(Notify::new());
    let pressed = stop.clone();
    // Goes on listening after the first press. Without a listener, the next press would end
    // the process before the run has cleaned up.
    tokio::spawn(async move {
        while tokio::signal::ctrl_c().await.is_ok() {
            pressed.notify_one();
        }
    });
    let code = tool::cli(
        std::env::args().skip(1),
        |name| std::env::var(name).ok(),
        stop.notified(),
        &mut std::io::stdout(),
    )
    .await;
    ExitCode::from(code)
}
