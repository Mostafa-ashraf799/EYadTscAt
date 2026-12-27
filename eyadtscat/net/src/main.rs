//! EYadTscAt over EYabT: every message is end-to-end encrypted, and both sides
//! know exactly which node they are talking to.
use eyabt_sdk::{load_or_create, parse_node_id_hex, Event, Eyabt, NodeClient, NodeId, STATUS_DENIED, STATUS_FAILED};
use eyadtscat::{engine::Engine, journal::Journal, ledger, limits::Limits, market, market::Offer, market::Wallet, sched::Sched, task, task::Task};
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::path::PathBuf;
use std::process::exit;
use std::sync::{mpsc, Arc};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

mod tunnel;

const SERVICE: &str = "eyad.work";
const TICK: Duration = Duration::from_millis(5);
const STALL: Duration = Duration::from_secs(180);
const OFFER_WAIT: Duration = Duration::from_secs(20);
const RETRY_AFTER: Duration = Duration::from_secs(5);
/// Longest wait between a worker's attempts to get back to the bridge.
const MAX_BACKOFF: Duration = Duration::from_secs(15);
/// The worker is paused or still on an earlier chunk: ask again later.
const STATUS_BUSY: u16 = 100;
/// Still computing: ask for the same chunk again.
const STATUS_WORKING: u16 = 101;
/// Answer "still computing" before the network's 60s request deadline.
const HOLD: Duration = Duration::from_secs(30);
/// A worker that is still computing after this long is given up on.
const TASK_LIMIT: Duration = Duration::from_secs(25 * 60);

const USAGE: &str = "usage:
  eyad-net id     --key FILE
  eyad-net worker --key FILE --connect ADDR --bridge ID --coordinator ID [--engine 127.0.0.1:8080]
                 [--threads n] [--cpu percent] [--max-temp celsius]
                 [--rent PRICE] [--allow primes,render,ai,image] [--for-hours n]
                 while running, type: pause | resume | quit
  eyad-net primes <limit>    NET --worker ID --worker ID [--replicas n] [--journal FILE] [--ledger FILE]
  eyad-net report <ledger.csv>
  eyad-net market     NET --worker ID [--worker ID ...]     show what devices offer
  eyad-net wallet     <wallet.csv> [--add TER]              test credit and spending
  renting (any job): --wallet FILE [--budget TER] [--max-price TER]
  PRICE is TER per work unit, for example 0.002
  eyad-net tunnel-serve --key FILE --listen ADDR --peer ID --to 127.0.0.1:PORT
  eyad-net tunnel-open  --key FILE --connect ADDR --peer ID --listen 127.0.0.1:PORT
  eyad-net render <file.bmp> NET --worker ID --worker ID [--replicas n]
  eyad-net ai <prompts.txt>  NET --worker ID --worker ID [--replicas n] [--max-tokens n]
  eyad-net image <prompts.txt> <folder> NET --worker ID --worker ID [--replicas n] [--size 512x512] [--steps 8] [--seed 42]
  NET = --key FILE --connect ADDR --bridge ID
  --journal FILE saves progress; run the same command again to continue";

struct Args(Vec<String>);

impl Args {
    fn all(&self, flag: &str) -> Vec<&str> {
        self.0.windows(2).filter(|w| w[0] == flag).map(|w| w[1].as_str()).collect()
    }
    fn opt(&self, flag: &str) -> Option<&str> {
        self.all(flag).first().copied()
    }
    fn need(&self, flag: &str) -> Result<&str, String> {
        self.opt(flag).ok_or_else(|| format!("{flag} is required\n{USAGE}"))
    }
    fn node(&self, flag: &str) -> Result<NodeId, String> {
        parse_node_id_hex(self.need(flag)?)
    }
}

fn connect(a: &Args) -> Result<Eyabt, String> {
    let key = PathBuf::from(a.need("--key")?);
    let (identity, _) = load_or_create(&key)?;
    let addr: SocketAddr = a.need("--connect")?.parse().map_err(|_| "--connect must be ip:port")?;
    let state = key.with_extension("mail");
    // The bridge ID is mandatory: no unknown relay is accepted.
    let node = NodeClient::connect_pinned(Arc::new(identity), &addr, &state, a.node("--bridge")?)
        .map_err(|e| format!("cannot reach the bridge: {e}"))?;
    Ok(Eyabt::new(node))
}

fn worker(a: &Args) -> Result<(), String> {
    let boss = a.node("--coordinator")?;
    let engine = match a.opt("--engine") {
        Some(addr) => {
            let key = std::env::var("SAKMT_API_KEY").or_else(|_| std::env::var("COLI_API_KEY")).ok();
            let mut engine = Engine::local(addr, key)?;
            engine.check()?;
            println!("AI engine ready at {addr}, model {}", engine.model().unwrap_or("unnamed"));
            Some(Arc::new(engine))
        }
        None => None,
    };
    let number = |flag: &str, or: u32| a.opt(flag).map_or(Ok(or), |v| v.parse().map_err(|_| format!("{flag} needs a number")));
    let limits = Arc::new(Limits {
        threads: number("--threads", 1)? as usize,
        cpu_percent: number("--cpu", 100)?,
        max_temp: a.opt("--max-temp").map(|_| number("--max-temp", 0)).transpose()?,
        ..Limits::default()
    });
    limits.check()?;
    // What the owner rents out. Images need a different engine, so ask for them by name.
    let allowed = match a.opt("--allow") {
        Some(list) => market::parse_kinds(list).ok_or("--allow takes: primes,render,ai,image")?,
        None if engine.is_some() => market::PRIMES | market::RENDER | market::AI,
        None => market::PRIMES | market::RENDER,
    };
    let price = a
        .opt("--rent")
        .map_or(Some(0), market::parse_ter)
        .filter(|p| *p <= market::MAX_PRICE)
        .ok_or("--rent: a price in TER per work unit, up to 1000")?;
    let kinds = if engine.is_some() { allowed } else { allowed & (market::PRIMES | market::RENDER) };
    let offer = Offer { kinds, threads: limits.threads as u16, cpu_percent: limits.cpu_percent as u8, price };
    let until = match a.opt("--for-hours") {
        Some(h) => {
            let hours: u64 = h.parse().ok().filter(|h| (1..=8760).contains(h)).ok_or("--for-hours: 1 to 8760")?;
            Some(Instant::now() + Duration::from_secs(hours * 3600))
        }
        None => None,
    };
    // Bad arguments or a bad key stop here; only the network is retried.
    a.need("--connect")?.parse::<SocketAddr>().map_err(|_| "--connect must be ip:port")?;
    a.node("--bridge")?;
    load_or_create(&PathBuf::from(a.need("--key")?))?;
    let owner = limits.clone();
    // If there is no keyboard (a background service) this thread just ends.
    thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            match line.trim() {
                "pause" => owner.paused.store(true, Ordering::SeqCst),
                "resume" => owner.paused.store(false, Ordering::SeqCst),
                "quit" => exit(0),
                _ => {
                    println!("commands: pause, resume, quit");
                    continue;
                }
            }
            println!("ok: {}", line.trim());
        }
    });
    let online = || -> Result<Eyabt, String> {
        let mut wait = Duration::from_secs(1);
        loop {
            match connect(a).and_then(|mut app| {
                app.register_service(SERVICE).map_err(|e| e.to_string())?;
                Ok(app)
            }) {
                Ok(app) => return Ok(app),
                Err(e) => eprintln!("{e}; trying again in {}s", wait.as_secs()),
            }
            sleep(wait);
            wait = (wait * 2).min(MAX_BACKOFF);
        }
    };
    let mut app = online()?;
    println!("worker ready: {}", app.id());
    println!("offering: {} at {} TER per unit", market::kind_names(offer.kinds), market::show(offer.price));
    let (tx, rx) = mpsc::channel();
    // The last task and, once finished, its result, kept so it can be asked for again.
    let mut job: Option<(Vec<u8>, Option<Result<Vec<u8>, String>>)> = None;
    let mut waiting: Option<([u8; 16], Instant)> = None;
    loop {
        let events = match app.poll() {
            Ok(events) => events,
            Err(e) => {
                eprintln!("connection lost: {e}");
                // Release the old link before opening a new one.
                drop(app);
                sleep(Duration::from_secs(1));
                app = online()?;
                println!("connected again");
                waiting = None;
                continue;
            }
        };
        for event in events {
            let Event::Request { from, id, service, body } = event else { continue };
            if from != boss || service != SERVICE {
                let _ = app.respond(from, id, STATUS_DENIED, b"refused");
                continue;
            }
            // The rental period is over: no new work, no offer.
            let over = until.is_some_and(|t| Instant::now() >= t);
            if body == market::ASK_OFFER {
                let _ = match over {
                    true => app.respond(from, id, STATUS_DENIED, b"closed"),
                    false => app.respond(from, id, 0, &offer.encode()),
                };
                continue;
            }
            let same = job.as_ref().is_some_and(|j| j.0 == body);
            if !same {
                let computing = job.as_ref().is_some_and(|j| j.1.is_none());
                if computing || limits.paused.load(Ordering::SeqCst) {
                    let _ = app.respond(from, id, STATUS_BUSY, b"busy");
                    continue;
                }
                let Some(task) = Task::decode(&body).filter(|t| !over && offer.kinds & market::kind(t) != 0) else {
                    let _ = app.respond(from, id, STATUS_DENIED, b"refused");
                    continue;
                };
                // Compute on another thread so the link stays alive meanwhile.
                job = Some((body, None));
                let (tx, engine, limits) = (tx.clone(), engine.clone(), limits.clone());
                thread::spawn(move || {
                    let _ = tx.send(task.run(engine.as_deref(), &limits));
                });
            }
            if let Some((old, _)) = waiting.replace((id, Instant::now())) {
                let _ = app.respond(boss, old, STATUS_WORKING, b"working");
            }
        }
        if let Ok(result) = rx.try_recv() {
            if let Err(e) = &result {
                eprintln!("could not do the work: {e}");
            }
            if let Some(job) = &mut job {
                job.1 = Some(result);
            }
        }
        if let Some((id, since)) = waiting {
            let sent = match job.as_ref().and_then(|j| j.1.as_ref()) {
                Some(Ok(data)) => Some(app.respond(boss, id, 0, data)),
                Some(Err(e)) => Some(app.respond(boss, id, STATUS_FAILED, e.as_bytes())),
                None if since.elapsed() >= HOLD => Some(app.respond(boss, id, STATUS_WORKING, b"working")),
                None => None,
            };
            if let Some(sent) = sent {
                waiting = None;
                if let Err(e) = sent {
                    eprintln!("could not answer: {e}");
                }
            }
        }
        // A failure is not remembered: the next request tries again.
        if waiting.is_none() && job.as_ref().is_some_and(|j| matches!(j.1, Some(Err(_)))) {
            job = None;
        }
        sleep(TICK);
    }
}

struct Peer {
    id: NodeId,
    doing: Option<([u8; 16], usize)>,
    wait_until: Instant,
    gone: bool,
    banned: bool,
    /// When the current chunk was first handed to this worker.
    since: Instant,
}

/// Asks every device for its offer. Silence or refusal is `None`.
fn ask_offers(app: &mut Eyabt, ids: &[NodeId]) -> Result<Vec<Option<Offer>>, String> {
    let mut offers: Vec<Option<Offer>> = vec![None; ids.len()];
    let mut open = Vec::new();
    for (n, &id) in ids.iter().enumerate() {
        match app.request(id, SERVICE, market::ASK_OFFER) {
            Ok(request) => open.push((n, request)),
            Err(e) => eprintln!("cannot ask worker {n}: {e}"),
        }
    }
    let asked = Instant::now();
    while !open.is_empty() && asked.elapsed() < OFFER_WAIT {
        for event in app.poll().map_err(|e| e.to_string())? {
            let (request, reply) = match event {
                Event::Response { id, status, body, .. } => (id, (status == 0).then(|| Offer::decode(&body)).flatten()),
                Event::RequestFailed { id, .. } => (id, None),
                _ => continue,
            };
            if let Some(at) = open.iter().position(|o| o.1 == request) {
                offers[open.swap_remove(at).0] = reply;
            }
        }
        sleep(TICK);
    }
    Ok(offers)
}

fn run_job(a: &Args, tasks: Vec<Task>) -> Result<Vec<Vec<u8>>, String> {
    let mut peers = Vec::new();
    for hex in a.all("--worker") {
        let id = parse_node_id_hex(hex)?;
        // The same device listed twice must not get two votes.
        if peers.iter().all(|p: &Peer| p.id != id) {
            peers.push(Peer { id, doing: None, wait_until: Instant::now(), gone: false, banned: false, since: Instant::now() });
        }
    }
    let replicas: usize = a.opt("--replicas").unwrap_or("2").parse().map_err(|_| USAGE)?;
    if replicas == 0 || peers.len() < replicas {
        return Err(format!("need at least {replicas} different --worker IDs"));
    }
    if tasks.is_empty() || tasks.iter().any(|t| !t.valid()) {
        return Err("invalid or empty job".into());
    }
    let wallet = a.opt("--wallet").map(PathBuf::from);
    if wallet.is_none() && (a.opt("--budget").is_some() || a.opt("--max-price").is_some()) {
        return Err("--budget and --max-price need --wallet".into());
    }
    let ter = |flag: &str, or: u64| a.opt(flag).map_or(Ok(or), |v| market::parse_ter(v).ok_or(format!("{flag}: an amount in TER")));
    // What each device is paid per unit, fixed before any work starts.
    let mut prices = vec![0; peers.len()];
    let (mut journal, saved) = match a.opt("--journal") {
        Some(path) => {
            let (j, saved) = Journal::open(path.as_ref(), &tasks, replicas).map_err(|e| format!("{path}: {e}"))?;
            (Some(j), saved)
        }
        None => (None, Vec::new()),
    };
    let mut sched = Sched::new(tasks, replicas);
    for (chunk, data) in saved {
        sched.restore(chunk, data);
    }
    let (done, all) = sched.progress();
    if done > 0 {
        eprintln!("continuing: {done}/{all} chunks already verified");
    }
    if sched.over() {
        return sched.take_results();
    }
    let mut app = connect(a)?;
    if let Some(path) = &wallet {
        let have = Wallet::read(path).map_err(|e| format!("{}: {e}", path.display()))?.balance();
        let budget = ter("--budget", have)?.min(have);
        let ids: Vec<NodeId> = peers.iter().map(|p| p.id).collect();
        let offers = ask_offers(&mut app, &ids)?;
        // Chunks already verified were paid for in the earlier run.
        let left: Vec<Task> = (0..all).filter(|&i| sched.accepted(i).is_none()).map(|i| sched.task(i).clone()).collect();
        let chosen = market::choose(&left, &offers, replicas, ter("--max-price", market::MAX_PRICE)?, budget)?;
        let dearest: Vec<u64> = chosen.iter().filter_map(|&n| offers[n].map(|o| o.price)).collect();
        eprintln!("renting {} devices; this job costs at most {} TER", chosen.len(), market::show(market::most(&left, &dearest, replicas)));
        peers = chosen
            .iter()
            .map(|&n| Peer { id: peers[n].id, doing: None, wait_until: Instant::now(), gone: false, banned: false, since: Instant::now() })
            .collect();
        prices = dearest;
    }
    let mut progress = Instant::now();
    while !sched.over() {
        for (n, peer) in peers.iter_mut().enumerate() {
            if peer.gone || peer.doing.is_some() || Instant::now() < peer.wait_until {
                continue;
            }
            let Some(chunk) = sched.assign(n as u32) else { continue };
            match app.request(peer.id, SERVICE, &sched.task(chunk).encode()) {
                Ok(id) => {
                    peer.doing = Some((id, chunk));
                    peer.since = Instant::now();
                }
                Err(e) => {
                    sched.release(chunk);
                    peer.wait_until = Instant::now() + RETRY_AFTER;
                    eprintln!("cannot ask worker {n}: {e}");
                }
            }
        }
        let events = match app.poll() {
            Ok(events) => events,
            Err(e) => {
                eprintln!("\nconnection lost: {e}");
                // Whatever was in flight goes back in the queue.
                for peer in &mut peers {
                    if let Some((_, chunk)) = peer.doing.take() {
                        sched.release(chunk);
                    }
                    peer.wait_until = Instant::now() + RETRY_AFTER;
                }
                drop(app);
                let lost = Instant::now();
                app = loop {
                    sleep(Duration::from_secs(2));
                    match connect(a) {
                        Ok(app) => break app,
                        Err(e) if lost.elapsed() > STALL => return Err(e),
                        Err(e) => eprintln!("{e}; trying again"),
                    }
                };
                eprintln!("connected again");
                progress = Instant::now();
                continue;
            }
        };
        for event in events {
            let (from, request, reply) = match event {
                Event::Response { from, id, status, body } => (from, id, Some((status, body))),
                Event::RequestFailed { to, id } => (to, id, None),
                _ => continue,
            };
            let Some(n) = peers.iter().position(|p| p.id == from && p.doing.is_some_and(|d| d.0 == request)) else {
                continue;
            };
            let Some((_, chunk)) = peers[n].doing.take() else { continue };
            match reply {
                Some((0, data)) if sched.task(chunk).accepts(&data) => {
                    progress = Instant::now();
                    let was_open = sched.accepted(chunk).is_none();
                    let verdict = sched.submit(chunk, n as u32, data);
                    if let Some(path) = a.opt("--ledger") {
                        for (voter, matched) in &verdict {
                            let id = peers[*voter as usize].id.to_string();
                            ledger::record(path.as_ref(), &id, chunk, *matched).map_err(|e| format!("{path}: {e}"))?;
                        }
                    }
                    if let (true, Some(journal), Some(result)) = (was_open, journal.as_mut(), sched.accepted(chunk)) {
                        journal.save(chunk, result).map_err(|e| format!("cannot save progress: {e}"))?;
                    }
                    // Only results that matched the accepted one are paid.
                    if let Some(path) = &wallet {
                        let units = market::units(sched.task(chunk));
                        for &(voter, matched) in &verdict {
                            if matched && prices[voter as usize] > 0 {
                                let id = peers[voter as usize].id.to_string();
                                Wallet::pay(path, &id, units, prices[voter as usize]).map_err(|e| format!("cannot record payment: {e}"))?;
                            }
                        }
                    }
                    for (voter, matched) in &verdict {
                        if !matched && sched.banned(*voter) && !peers[*voter as usize].banned {
                            peers[*voter as usize].banned = true;
                            eprintln!("\nworker {voter} keeps returning wrong results and gets no more work");
                        }
                    }
                    let (done, all) = sched.progress();
                    eprint!("\r{done}/{all} chunks verified{}", if done == all { "\n" } else { "" });
                }
                // No answer: maybe offline for a moment. Try again later.
                None => {
                    sched.release(chunk);
                    peers[n].wait_until = Instant::now() + RETRY_AFTER;
                    eprintln!("worker {n} did not answer; its chunk goes back in the queue");
                }
                Some((STATUS_WORKING, _)) if peers[n].since.elapsed() < TASK_LIMIT => {
                    // It is alive and computing: ask again for the same chunk.
                    progress = Instant::now();
                    match app.request(peers[n].id, SERVICE, &sched.task(chunk).encode()) {
                        Ok(id) => peers[n].doing = Some((id, chunk)),
                        Err(e) => {
                            sched.release(chunk);
                            peers[n].wait_until = Instant::now() + RETRY_AFTER;
                            eprintln!("cannot ask worker {n}: {e}");
                        }
                    }
                }
                Some((STATUS_BUSY, _)) => {
                    sched.release(chunk);
                    peers[n].wait_until = Instant::now() + RETRY_AFTER;
                }
                Some((status, _)) => {
                    sched.release(chunk);
                    peers[n].gone = true;
                    eprintln!("worker {n} failed (status {status}) and is no longer used");
                }
            }
        }
        if !sched.over()
            && peers.iter().any(|p| p.banned)
            && peers.iter().filter(|p| !p.gone && !p.banned).count() < replicas
        {
            sched.fail("not enough trustworthy workers left; add another --worker".into());
        }
        if progress.elapsed() > STALL || peers.iter().filter(|p| !p.gone).count() == 0 {
            sched.fail("no progress from the workers".into());
        }
        sleep(TICK);
    }
    sched.take_results()
}

fn main_inner() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return Err(USAGE.into());
    }
    let cmd = args.remove(0);
    let target = if matches!(cmd.as_str(), "primes" | "render" | "ai" | "image" | "report" | "wallet") && !args.is_empty() { args.remove(0) } else { String::new() };
    let a = Args(args);
    match cmd.as_str() {
        "id" => {
            let (identity, _) = load_or_create(&PathBuf::from(a.need("--key")?))?;
            println!("{}", identity.node_id());
        }
        "worker" => worker(&a)?,
        "tunnel-serve" | "tunnel-open" => {
            let (identity, _) = load_or_create(&PathBuf::from(a.need("--key")?))?;
            let addr = |flag: &str| -> Result<SocketAddr, String> { a.need(flag)?.parse().map_err(|_| format!("{flag} must be ip:port")) };
            if cmd == "tunnel-serve" {
                tunnel::serve(Arc::new(identity), a.node("--peer")?, addr("--listen")?, addr("--to")?)?;
            } else {
                tunnel::open(Arc::new(identity), a.node("--peer")?, addr("--connect")?, addr("--listen")?)?;
            }
        }
        "report" => {
            println!("{:<64}  matched  mismatched", "worker");
            for (id, t) in ledger::totals(target.as_ref()).map_err(|e| format!("{target}: {e}"))? {
                println!("{id:<64}  {:>7}  {:>10}", t.matched, t.mismatched);
            }
        }
        "market" => {
            let ids: Vec<NodeId> = a.all("--worker").iter().map(|h| parse_node_id_hex(h)).collect::<Result<_, _>>()?;
            let offers = ask_offers(&mut connect(&a)?, &ids)?;
            for (id, offer) in ids.iter().zip(offers) {
                match offer {
                    Some(o) => println!(
                        "{id}  {} TER/unit  {} threads at {}%  {}",
                        market::show(o.price),
                        o.threads,
                        o.cpu_percent,
                        market::kind_names(o.kinds)
                    ),
                    None => println!("{id}  no offer (offline or closed)"),
                }
            }
        }
        "wallet" => {
            let path = PathBuf::from(&target);
            if let Some(amount) = a.opt("--add") {
                let amount = market::parse_ter(amount).ok_or("--add: an amount in TER")?;
                Wallet::add(&path, amount).map_err(|e| format!("{target}: {e}"))?;
            }
            let w = Wallet::read(&path).map_err(|e| format!("{target}: {e}"))?;
            println!("balance {} TER (added {}, spent {})", market::show(w.balance()), market::show(w.added), market::show(w.spent));
            for (device, (tasks, amount)) in &w.owed {
                println!("owed to {device}: {} TER for {tasks} verified tasks", market::show(*amount));
            }
        }
        "primes" => {
            let limit: u64 = target.parse().ok().filter(|l| *l <= 1_000_000_000).ok_or("limit: a number up to 1000000000")?;
            let results = run_job(&a, task::split_primes(limit, 40))?;
            let total: u64 = results.iter().filter_map(|r| r[..].try_into().ok()).map(u64::from_le_bytes).sum();
            println!("primes below {limit}: {total}");
        }
        "render" => {
            let (w, h) = (1600, 1200);
            let results = run_job(&a, task::split_render(w, h, 48))?;
            std::fs::write(&target, task::bmp(w, h, &results.concat())).map_err(|e| e.to_string())?;
            println!("saved {target}");
        }
        "ai" => {
            // One prompt per line; each is an independent chunk.
            let text = std::fs::read_to_string(&target).map_err(|e| format!("{target}: {e}"))?;
            // Short by default: a reply must be ready within the request deadline.
            let max_tokens: u32 = a.opt("--max-tokens").unwrap_or("128").parse().map_err(|_| "--max-tokens needs a number")?;
            let tasks = text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| Task::Generate { prompt: l.to_string(), max_tokens })
                .collect();
            for (i, r) in run_job(&a, tasks)?.iter().enumerate() {
                // Another device wrote this: do not let it send terminal escape codes.
                let clean: String = String::from_utf8_lossy(r).chars().filter(|c| !c.is_control() || *c == '\n').collect();
                println!("--- {}\n{clean}", i + 1);
            }
        }
        "image" => {
            // One prompt per line, one picture each.
            let folder = PathBuf::from(a.0.first().filter(|f| !f.starts_with("--")).ok_or(USAGE)?);
            let text = std::fs::read_to_string(&target).map_err(|e| format!("{target}: {e}"))?;
            let (width, height) = a
                .opt("--size")
                .unwrap_or("512x512")
                .split_once('x')
                .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                .ok_or("--size must look like 512x512")?;
            let number = |flag: &str, default: &str| -> Result<u32, String> {
                a.opt(flag).unwrap_or(default).parse().map_err(|_| format!("{flag} needs a number"))
            };
            let (steps, seed) = (number("--steps", "8")?, number("--seed", "42")?);
            let tasks: Vec<Task> = text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .zip(0u32..)
                .map(|(l, i)| Task::Image { prompt: l.to_string(), width, height, steps, seed: seed.wrapping_add(i) })
                .collect();
            if tasks.is_empty() || !tasks.iter().all(Task::valid) {
                return Err("nothing to draw, or size/steps out of range: sides 256..768 in steps of 32, steps 2..50".into());
            }
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            for (i, png) in run_job(&a, tasks)?.iter().enumerate() {
                let file = folder.join(format!("{}.png", i + 1));
                std::fs::write(&file, png).map_err(|e| e.to_string())?;
                println!("saved {}", file.display());
            }
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn main() {
    if let Err(e) = main_inner() {
        eprintln!("{e}");
        exit(1);
    }
}
