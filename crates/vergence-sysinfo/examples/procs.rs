//! Prints the busiest processes twice a second apart, as the process list
//! will read them, with GPU use where the system keeps it: `cargo run -p vergence-sysinfo --example procs [count]`.

use vergence_sysinfo::{bytes_text, procs::Processes, topology};

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(15);
    let mut ps = Processes::new(&topology());
    ps.sample();
    std::thread::sleep(std::time::Duration::from_secs(2));
    let t = std::time::Instant::now();
    let mut list = ps.sample();
    let took = t.elapsed();
    list.sort_by(|a, b| b.cpu_percent.total_cmp(&a.cpu_percent));
    println!(
        "{:>7} {:<10} {:>3} {:>3} {:>2} {:>6} {:>9} {:>4} {:>4} {:>9}  NAME",
        "PID", "USER", "PRI", "NI", "S", "CPU%", "RES", "THR", "NOW", "P SHARE"
    );
    for p in list.iter().take(n) {
        println!(
            "{:>7} {:<10.10} {:>3} {:>3} {:>2} {:>6.1} {:>9} {:>4} {:>4} {:>9} {:>5} {:>8} {:>9}  {}{}",
            p.pid,
            p.user,
            p.priority,
            p.nice,
            p.state.letter(),
            p.cpu_percent,
            bytes_text(p.resident),
            p.threads,
            p.kind_now(),
            p.performance_share().map_or("-".into(), |s| format!("{:.0}%", s * 100.0)),
            p.gpu.as_ref().map_or("-".into(), |g| format!("{:.1}", g.percent)),
            p.gpu.as_ref().map_or("-".into(), |g| format!("{:.1}s", g.ms as f64 / 1000.0)),
            p.gpu.as_ref().map_or("-".into(), |g| bytes_text(g.memory)),
            if p.kernel { "[" } else { "" },
            if p.kernel { format!("{}]", p.name) } else { p.name.clone() },
        );
    }
    let kernel = list.iter().filter(|p| p.kernel).count();
    let threads: u32 = list.iter().map(|p| p.threads).sum();
    println!("{} processes ({kernel} kernel), {threads} threads; read in {took:?}", list.len());
    for p in list.iter().filter(|p| p.gpu.is_some()) {
        let g = p.gpu.as_ref().unwrap();
        let engines: Vec<String> =
            g.engines.iter().map(|e| format!("{} {:.1}% {:.1}s", e.word, e.percent, e.ms as f64 / 1000.0)).collect();
        println!("  GPU {} {} ({}): {}", p.pid, p.name, g.driver, engines.join(", "));
    }
}
