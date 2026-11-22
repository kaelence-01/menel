//! Throughput sanity check for `AlacrittyEngine::feed` (run with `--release`):
//! `cargo run --release -p menel-core --example feed_bench [MB]`.

use std::time::Instant;

use menel_core::{AlacrittyEngine, TerminalEngine, signals::Scanner};

fn main() {
    let mb: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(50);
    // `menel-bench plain`-style lines: 100 printable columns plus CRLF.
    let mut data = Vec::with_capacity(mb << 20);
    let mut seq = 0u64;
    while data.len() < mb << 20 {
        let head = format!("{seq:08} ");
        data.extend_from_slice(head.as_bytes());
        data.extend((0..100 - head.len()).map(|i| b'a' + (i % 26) as u8));
        data.extend_from_slice(b"\r\n");
        seq += 1;
    }
    let mut engine = AlacrittyEngine::new(120, 40);
    let start = Instant::now();
    for chunk in data.chunks(64 * 1024) {
        engine.feed(chunk);
    }
    let secs = start.elapsed().as_secs_f64();
    let mib = data.len() as f64 / (1 << 20) as f64;
    println!(
        "feed:    {mib:.1} MiB in {secs:.3} s = {:.1} MiB/s",
        mib / secs
    );

    let mut scanner = Scanner::new();
    let start = Instant::now();
    let signals: usize = data.chunks(64 * 1024).map(|c| scanner.push(c).len()).sum();
    let secs = start.elapsed().as_secs_f64();
    println!(
        "scanner: {mib:.1} MiB in {secs:.3} s = {:.1} MiB/s ({signals} signals)",
        mib / secs
    );
    println!("last row: {:?}", engine.snapshot_text().last());
}
