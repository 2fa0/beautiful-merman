//! Small NDJSON entry point. Keep the same request limits and wire format as the CLI.

// The private package uses distinct target names to avoid workspace output collisions.
#[cfg(standalone_worker)]
extern crate nsh_mermaid_embedded as nsh_mermaid;

#[allow(dead_code)] // Shared budgets and deadlines, without the file command parser.
mod args;
#[allow(dead_code)] // The one-shot entry point is only used by the full CLI.
mod protocol;

fn main() -> std::io::Result<()> {
    if std::env::args_os().skip(1).eq(["--capabilities"]) {
        println!("{}", protocol::capabilities());
        return Ok(());
    }
    if !std::env::args_os().skip(1).eq(["--worker"]) {
        eprintln!("usage: nsh-mermaid-worker --worker | --capabilities");
        std::process::exit(2);
    }
    match protocol::run_worker() {
        Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        result => result,
    }
}
