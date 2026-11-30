//! `menel-cli` binary: forwards the command line to [`menel_cli::commands::run`].
#![forbid(unsafe_code)]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = std::io::stdout().lock();
    let mut err = std::io::stderr().lock();
    let code = menel_cli::commands::run(
        &args,
        &mut menel_cli::commands::Io {
            out: &mut out,
            err: &mut err,
        },
    );
    std::process::exit(code);
}
