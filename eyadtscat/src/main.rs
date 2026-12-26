use eyadtscat::{coordinator, task, transport::Tcp, worker};
use std::process::exit;

const USAGE: &str = "usage:
  eyad worker <host:port>
  eyad primes <limit> [--listen addr] [--replicas n]
  eyad render <file.bmp> [--listen addr] [--replicas n]";

fn die(m: &str) -> ! {
    eprintln!("{m}");
    exit(1)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(cmd), Some(target)) = (args.first(), args.get(1)) else { die(USAGE) };
    if cmd == "worker" {
        let mut link = Tcp::connect(target.as_str()).unwrap_or_else(|e| die(&format!("connect: {e}")));
        match worker::run(&mut link, None, &Default::default()) {
            Ok(n) => println!("job finished, this device completed {n} chunks"),
            Err(e) => die(&format!("stopped: {e}")),
        }
        return;
    }
    let mut listen = "127.0.0.1:7700".to_string();
    let mut cfg = coordinator::Config::default();
    for pair in args[2..].chunks(2) {
        match (pair[0].as_str(), pair.get(1)) {
            ("--listen", Some(v)) => listen = v.clone(),
            ("--replicas", Some(v)) => cfg.replicas = v.parse().unwrap_or_else(|_| die(USAGE)),
            _ => die(USAGE),
        }
    }
    let (w, h) = (1600u32, 1200u32);
    let tasks = match cmd.as_str() {
        "primes" => {
            let limit: u64 = target.parse().unwrap_or_else(|_| die(USAGE));
            if limit > 1_000_000_000 {
                die("limit must be at most 1000000000");
            }
            task::split_primes(limit, 100)
        }
        "render" => task::split_render(w, h, 48),
        _ => die(USAGE),
    };
    let tcp = Tcp::listen(&listen).unwrap_or_else(|e| die(&format!("listen: {e}")));
    println!("waiting for at least {} workers on {listen}", cfg.replicas);
    let results = coordinator::run(tcp, tasks, cfg).unwrap_or_else(|e| die(&format!("job failed: {e}")));
    if cmd == "primes" {
        let total: u64 = results.iter().map(|r| u64::from_le_bytes(r[..8].try_into().unwrap())).sum();
        println!("primes below {target}: {total}");
    } else {
        std::fs::write(target, task::bmp(w, h, &results.concat())).unwrap_or_else(|e| die(&e.to_string()));
        println!("saved {target}");
    }
}
