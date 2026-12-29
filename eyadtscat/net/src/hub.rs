//! The hub: owners announce what they rent out, renters send jobs, the hub runs
//! them, verifies them and keeps the account book.
use crate::job::{Job, Peer};
use crate::{connect, Args, STALL, STATUS_BUSY, TICK};
use eyabt_sdk::{parse_node_id_hex, Event, Eyabt, NodeId, STATUS_DENIED, STATUS_FAILED};
use eyadtscat::hub::{Accounts, Message, SavedJob, MAX_REQUEST};
use eyadtscat::market::{self, Offer};
use eyadtscat::dashboard::{self, View};
use eyadtscat::{journal::Journal, sched::Sched, task, task::Task};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

pub const HUB_SERVICE: &str = "eyad.hub";
/// How often an owner's device says it is available.
pub const ANNOUNCE_EVERY: Duration = Duration::from_secs(10);
/// An offer not repeated for this long is stale.
const FRESH: Duration = Duration::from_secs(35);

struct Rented {
    /// What is on disk. Its request also stops a re-send from charging again.
    saved: SavedJob,
    journal: Journal,
    job: Job,
    failed: Option<String>,
    /// Which devices agreed on each chunk, for the dashboard.
    by: HashMap<usize, Vec<String>>,
}

impl Rented {
    fn running(&self) -> bool {
        self.failed.is_none() && !self.job.sched.over()
    }
}

/// Builds a job from what is saved, with the results verified before a restart.
fn open(dir: &Path, renter: NodeId, saved: SavedJob) -> Result<Rented, String> {
    let Some(Message::Submit { replicas, tasks, .. }) = Message::decode(&saved.request) else { return Err("not a job".into()) };
    let replicas = replicas as usize;
    let peers = saved.devices.iter().map(|(id, price)| Ok(Peer::new(parse_node_id_hex(id)?, *price))).collect::<Result<_, String>>()?;
    let path = dir.join(format!("{renter}.journal"));
    let (journal, done) = Journal::open(&path, &tasks, replicas).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut sched = Sched::new(tasks, replicas);
    for (chunk, data) in done {
        sched.restore(chunk, data);
    }
    Ok(Rented { saved, journal, job: Job::new(sched, peers, replicas), failed: None, by: HashMap::new() })
}

fn load(dir: &Path) -> Result<HashMap<NodeId, Rented>, String> {
    let mut jobs = HashMap::new();
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().is_none_or(|e| e != "job") {
            continue;
        }
        // A damaged job is left on disk and reported, not silently dropped.
        let one = || -> Result<(NodeId, Rented), String> {
            let renter = parse_node_id_hex(path.file_stem().and_then(|s| s.to_str()).ok_or("bad name")?)?;
            let saved = SavedJob::decode(&std::fs::read(&path).map_err(|e| e.to_string())?).ok_or("damaged")?;
            Ok((renter, open(dir, renter, saved)?))
        };
        match one() {
            Ok((renter, rented)) => {
                jobs.insert(renter, rented);
            }
            Err(e) => eprintln!("{}: {e}", path.display()),
        }
    }
    Ok(jobs)
}

struct Hub {
    book: PathBuf,
    /// Where jobs are kept across restarts.
    dir: PathBuf,
    offers: HashMap<NodeId, (Offer, Instant)>,
    /// The latest job of each renter; its results stay until the next one.
    jobs: HashMap<NodeId, Rented>,
    /// Whose job the dashboard shows.
    latest: Option<NodeId>,
}

type Reply = (u16, Vec<u8>);

fn refuse(why: impl ToString) -> Reply {
    (STATUS_DENIED, why.to_string().into_bytes())
}

impl Hub {
    fn accounts(&self) -> Result<Accounts, String> {
        Accounts::read(&self.book).map_err(|e| format!("{}: {e}", self.book.display()))
    }

    fn submit(&mut self, from: NodeId, request: Vec<u8>, message: Message) -> Result<Reply, String> {
        let Message::Submit { replicas, max_price, budget, tasks } = message else { return Ok(refuse("refused")) };
        let book = self.accounts()?;
        let renter = from.to_string();
        let balance = book.balance(&renter);
        if balance == 0 {
            return Ok(refuse("no credit on this account"));
        }
        if self.jobs.get(&from).is_some_and(|r| r.saved.request == request && r.failed.is_none()) {
            return Ok((0, b"accepted".to_vec()));
        }
        // One job at a time, so two jobs can never spend the same credit.
        if self.jobs.values().any(Rented::running) {
            return Ok((STATUS_BUSY, b"the hub is busy".to_vec()));
        }
        // A renter's own devices do not earn from the renter's own jobs.
        let ids: Vec<NodeId> = self
            .offers
            .iter()
            .filter(|(id, (_, seen))| **id != from && seen.elapsed() < FRESH && book.approved.contains(&id.to_string()))
            .map(|(id, _)| *id)
            .collect();
        let offers: Vec<Option<Offer>> = ids.iter().map(|id| self.offers.get(id).map(|o| o.0)).collect();
        let replicas = replicas as usize;
        let chosen = match market::choose(&tasks, &offers, replicas, max_price, budget.min(balance)) {
            Ok(chosen) => chosen,
            Err(why) => return Ok(refuse(why)),
        };
        eprintln!("job from {renter}: {} tasks on {} devices", tasks.len(), chosen.len());
        let devices = chosen.iter().filter_map(|&n| offers[n].map(|o| (ids[n].to_string(), o.price))).collect();
        // The old journal belongs to the old job.
        match std::fs::remove_file(self.dir.join(format!("{renter}.journal"))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
        self.jobs.remove(&from);
        let saved = SavedJob { spent: 0, devices, request };
        saved.save(&self.dir.join(format!("{renter}.job"))).map_err(|e| format!("cannot save the job: {e}"))?;
        self.jobs.insert(from, open(&self.dir, from, saved)?);
        self.latest = Some(from);
        Ok((0, b"accepted".to_vec()))
    }

    fn answer(&mut self, from: NodeId, body: Vec<u8>) -> Result<Reply, String> {
        let Some(message) = Message::decode(&body) else { return Ok(refuse("not understood")) };
        Ok(match message {
            Message::Announce(offer) => {
                // Unapproved devices are not even remembered.
                if !self.accounts()?.approved.contains(&from.to_string()) {
                    return Ok(refuse("this device is not approved"));
                }
                self.offers.insert(from, (offer, Instant::now()));
                self.enlist(from, offer)?;
                (0, Vec::new())
            }
            Message::Submit { .. } => self.submit(from, body, message)?,
            Message::Status => match self.jobs.get(&from) {
                None => refuse("no job"),
                Some(r) => {
                    let (done, all) = r.job.sched.progress();
                    let state = if r.failed.is_some() { 2 } else { u8::from(done == all) };
                    let mut b = vec![state];
                    b.extend_from_slice(&(done as u32).to_le_bytes());
                    b.extend_from_slice(&(all as u32).to_le_bytes());
                    b.extend_from_slice(&r.saved.spent.to_le_bytes());
                    b.extend_from_slice(r.failed.as_deref().unwrap_or("").as_bytes());
                    (0, b)
                }
            },
            Message::Fetch(chunk) => {
                let chunk = chunk as usize;
                match self.jobs.get(&from).filter(|r| chunk < r.job.sched.progress().1) {
                    Some(r) => match r.job.sched.accepted(chunk) {
                        Some(data) => (0, data.to_vec()),
                        None => (STATUS_FAILED, b"not verified".to_vec()),
                    },
                    None => refuse("no such result"),
                }
            }
            Message::Balance => (0, self.accounts()?.balance(&from.to_string()).to_le_bytes().to_vec()),
        })
    }

    /// What the dashboard shows. IDs and numbers only, never prompts or results.
    fn snapshot(&self, view: &Mutex<View>, drawn: &mut (Option<NodeId>, usize)) -> Result<(), String> {
        let book = self.accounts()?;
        let quote = |s: &str| format!("\"{s}\"");
        let busy: Vec<&str> = self
            .jobs
            .values()
            .filter(|r| r.running())
            .flat_map(|r| r.saved.devices.iter().map(|d| d.0.as_str()))
            .collect();
        let devices: Vec<String> = book
            .approved
            .iter()
            .map(|id| {
                let offer = parse_node_id_hex(id).ok().and_then(|n| self.offers.get(&n)).filter(|o| o.1.elapsed() < FRESH).map(|o| o.0);
                let (tasks, owed) = book.owed.get(id).copied().unwrap_or_default();
                let o = offer.unwrap_or(Offer { kinds: 0, threads: 0, cpu_percent: 0, price: 0 });
                format!(
                    "{{\"id\":{},\"online\":{},\"busy\":{},\"price\":{},\"threads\":{},\"cpu\":{},\"tasks\":{tasks},\"owed\":{owed}}}",
                    quote(id),
                    offer.is_some(),
                    busy.contains(&id.as_str()),
                    o.price,
                    o.threads,
                    o.cpu_percent
                )
            })
            .collect();
        let renters: Vec<String> =
            book.renters().map(|id| format!("{{\"id\":{},\"balance\":{}}}", quote(id), book.balance(id))).collect();
        let latest = self.latest.or_else(|| self.jobs.keys().next().copied());
        let mut job = "null".to_string();
        if let Some((renter, r)) = latest.and_then(|id| Some((id, self.jobs.get(&id)?))) {
            let (done, total) = r.job.sched.progress();
            let chunks: Vec<String> = (0..total)
                .map(|i| match r.job.sched.accepted(i) {
                    None => "null".into(),
                    Some(_) => format!("[{}]", r.by.get(&i).map_or(String::new(), |v| v.iter().map(|d| quote(d)).collect::<Vec<_>>().join(","))),
                })
                .collect();
            let state = if r.failed.is_some() { "failed" } else if done == total { "done" } else { "running" };
            let size = match *r.job.sched.task(0) {
                Task::Render { width, height, .. } => Some((width, height)),
                _ => None,
            };
            job = format!(
                "{{\"id\":{},\"kind\":{},\"state\":{},\"done\":{done},\"total\":{total},\"picture\":{},\"chunks\":[{}]}}",
                quote(&renter.to_string()[..8]),
                quote(&market::kind_names(market::kind(r.job.sched.task(0)))),
                quote(state),
                size.is_some(),
                chunks.join(",")
            );
            // The picture is large, so it is rebuilt only when it grew.
            if let Some((width, height)) = size.filter(|_| *drawn != (Some(renter), done)) {
                let mut pixels = vec![0u8; width as usize * height as usize];
                for i in 0..total {
                    if let (Task::Render { y0, .. }, Some(data)) = (r.job.sched.task(i), r.job.sched.accepted(i)) {
                        let at = *y0 as usize * width as usize;
                        if let Some(part) = pixels.get_mut(at..at + data.len()) {
                            part.copy_from_slice(data);
                        }
                    }
                }
                view.lock().unwrap_or_else(|e| e.into_inner()).picture = Arc::new(task::bmp(width, height, &pixels));
                *drawn = (Some(renter), done);
            }
        }
        view.lock().unwrap_or_else(|e| e.into_inner()).json =
            format!("{{\"devices\":[{}],\"renters\":[{}],\"job\":{job}}}", devices.join(","), renters.join(","));
        Ok(())
    }

    /// Lets a device that appeared mid-job help, so one that left can be
    /// replaced. The renter's price limit and budget still hold.
    fn enlist(&mut self, device: NodeId, offer: Offer) -> Result<(), String> {
        let book = self.accounts()?;
        let Some((renter, rented)) = self.jobs.iter_mut().find(|(_, r)| r.running()) else { return Ok(()) };
        if *renter == device || rented.job.has(device) || rented.saved.devices.len() >= u8::MAX as usize {
            return Ok(());
        }
        let Some(Message::Submit { replicas, max_price, budget, .. }) = Message::decode(&rented.saved.request) else { return Ok(()) };
        let (_, total) = rented.job.sched.progress();
        let sched = &rented.job.sched;
        let needed = (0..total).fold(0, |k, i| k | market::kind(sched.task(i)));
        let left: Vec<Task> = (0..total).filter(|&i| sched.accepted(i).is_none()).map(|i| sched.task(i).clone()).collect();
        let mut prices = rented.job.prices();
        prices.push(offer.price);
        let worst = market::most(&left, &prices, replicas as usize);
        let renter = renter.to_string();
        if offer.kinds & needed != needed
            || offer.price > max_price
            || worst > book.balance(&renter)
            || worst.saturating_add(rented.saved.spent) > budget
        {
            return Ok(());
        }
        rented.saved.devices.push((device.to_string(), offer.price));
        rented.saved.save(&self.dir.join(format!("{renter}.job"))).map_err(|e| format!("cannot save the job: {e}"))?;
        rented.job.add(Peer::new(device, offer.price));
        eprintln!("\n{device} joined the running job");
        Ok(())
    }

    /// Devices and renters may still hold keys from before a restart, and
    /// their messages would be unreadable. Writing to them first replaces those.
    fn greet(&self, app: &mut Eyabt) -> Result<(), String> {
        let book = self.accounts()?;
        for id in book.approved.iter().chain(book.renters()) {
            if let Ok(id) = parse_node_id_hex(id) {
                // Whether they are there to answer does not matter.
                let _ = app.request(id, "eyad.hello", &[]);
            }
        }
        Ok(())
    }

    /// Moves the running job along with one network event.
    fn advance(&mut self, app: &mut Eyabt, event: Event) -> Result<(), String> {
        let Some((renter, rented)) = self.jobs.iter_mut().find(|(_, r)| r.running()) else { return Ok(()) };
        let Some(settled) = rented.job.handle(app, event) else { return Ok(()) };
        // Saved before paying: a crash here favors the renter, never charges twice.
        if let (true, Some(result)) = (settled.first, rented.job.sched.accepted(settled.chunk)) {
            rented.journal.save(settled.chunk, result).map_err(|e| format!("cannot save progress: {e}"))?;
        }
        if settled.first {
            let agreed = settled.voters.iter().filter(|v| v.2).map(|v| v.0.to_string()).collect();
            rented.by.insert(settled.chunk, agreed);
        }
        let units = market::units(rented.job.sched.task(settled.chunk));
        for (device, price, matched) in settled.voters {
            if matched && price > 0 {
                Accounts::pay(&self.book, &renter.to_string(), &device.to_string(), units, price)
                    .map_err(|e| format!("cannot write the account book: {e}"))?;
                rented.saved.spent += units * price;
            }
        }
        rented.saved.save(&self.dir.join(format!("{renter}.job"))).map_err(|e| format!("cannot save the job: {e}"))?;
        Ok(())
    }
}

pub fn serve(a: &Args) -> Result<(), String> {
    let book = PathBuf::from(a.need("--book")?);
    let mut dir = book.clone().into_os_string();
    dir.push(".jobs");
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let jobs = load(&dir)?;
    let running = jobs.values().filter(|r| r.running()).count();
    if running > 0 {
        eprintln!("continuing {running} unfinished job");
    }
    let mut hub = Hub { book, dir, offers: HashMap::new(), jobs, latest: None };
    hub.accounts()?;
    let online = |hub: &Hub| -> Result<Eyabt, String> {
        let mut app = connect(a)?;
        app.register_service(HUB_SERVICE).map_err(|e| e.to_string())?;
        hub.greet(&mut app)?;
        Ok(app)
    };
    let mut app = online(&hub)?;
    println!("hub ready: {}", app.id());
    let view = Arc::new(Mutex::new(View::default()));
    let watched = match a.opt("--dashboard") {
        Some(addr) => {
            let at = dashboard::serve(addr, view.clone()).map_err(|e| format!("--dashboard: {e}"))?;
            println!("dashboard: http://{at}/");
            true
        }
        None => false,
    };
    let (mut drawn, mut shown) = ((None, 0), None::<Instant>);
    loop {
        if watched && shown.is_none_or(|t| t.elapsed() >= Duration::from_millis(400)) {
            hub.snapshot(&view, &mut drawn)?;
            shown = Some(Instant::now());
        }
        if let Some(r) = hub.jobs.values_mut().find(|r| r.running()) {
            r.job.dispatch(&mut app);
        }
        let events = match app.poll() {
            Ok(events) => events,
            Err(e) => {
                eprintln!("connection lost: {e}");
                for r in hub.jobs.values_mut() {
                    r.job.disconnected();
                }
                drop(app);
                app = loop {
                    sleep(Duration::from_secs(2));
                    match online(&hub) {
                        Ok(app) => break app,
                        Err(e) => eprintln!("{e}; trying again"),
                    }
                };
                continue;
            }
        };
        for event in events {
            match event {
                Event::Request { from, id, service, body } => {
                    let (status, reply) = match service == HUB_SERVICE {
                        // A broken account book stops the hub: it must not guess.
                        true => hub.answer(from, body)?,
                        false => refuse("refused"),
                    };
                    if let Err(e) = app.respond(from, id, status, &reply) {
                        eprintln!("could not answer: {e}");
                    }
                }
                other => hub.advance(&mut app, other)?,
            }
        }
        if let Some(r) = hub.jobs.values_mut().find(|r| r.running()) {
            r.job.check();
            if r.job.sched.over() {
                if let Err(why) = r.job.sched.take_failure() {
                    eprintln!("job failed: {why}");
                    r.failed = Some(why);
                }
            }
        }
        sleep(TICK);
    }
}

/// One request to the hub and its answer.
fn ask(app: &mut Eyabt, hub: NodeId, message: &[u8]) -> Result<Reply, String> {
    let started = Instant::now();
    loop {
        let request = app.request(hub, HUB_SERVICE, message).map_err(|e| e.to_string())?;
        'answer: loop {
            for event in app.poll().map_err(|e| e.to_string())? {
                match event {
                    Event::Response { from, id, status, body } if from == hub && id == request => return Ok((status, body)),
                    Event::RequestFailed { id, .. } if id == request => break 'answer,
                    _ => {}
                }
            }
            sleep(TICK);
        }
        if started.elapsed() > STALL {
            return Err("the hub does not answer".into());
        }
        sleep(Duration::from_secs(2));
    }
}

fn text(reply: &[u8]) -> String {
    String::from_utf8_lossy(reply).chars().filter(|c| !c.is_control()).collect()
}

pub fn balance(a: &Args) -> Result<(), String> {
    let (status, body) = ask(&mut connect(a)?, a.node("--hub")?, &Message::Balance.encode())?;
    let amount = body[..].try_into().ok().filter(|_| status == 0).ok_or_else(|| text(&body))?;
    println!("balance {} TER", market::show(u64::from_le_bytes(amount)));
    Ok(())
}

/// Sends a job to the hub and brings the verified results back.
pub fn rent(a: &Args, tasks: Vec<Task>, replicas: u8) -> Result<Vec<Vec<u8>>, String> {
    let amount = |flag: &str, or: u64| a.opt(flag).map_or(Ok(or), |v| market::parse_ter(v).ok_or(format!("{flag}: an amount in TER")));
    let count = tasks.len();
    let submit = Message::Submit {
        replicas,
        max_price: amount("--max-price", market::MAX_PRICE)?,
        budget: amount("--budget", u64::MAX)?,
        tasks,
    }
    .encode();
    if submit.len() > MAX_REQUEST {
        return Err("this job is too large for one request: send fewer or shorter prompts".into());
    }
    let hub = a.node("--hub")?;
    let mut app = connect(a)?;
    let mut waiting = false;
    loop {
        match ask(&mut app, hub, &submit)? {
            (0, _) => break,
            (STATUS_BUSY, _) => {
                if !std::mem::replace(&mut waiting, true) {
                    eprintln!("the hub is busy; waiting for our turn");
                }
                sleep(Duration::from_secs(5));
            }
            (_, why) => return Err(text(&why)),
        }
    }
    let mut shown = u32::MAX;
    loop {
        let (status, b) = ask(&mut app, hub, &Message::Status.encode())?;
        if status != 0 || b.len() < 17 {
            return Err(text(&b));
        }
        let done = u32::from_le_bytes([b[1], b[2], b[3], b[4]]);
        let spent = u64::from_le_bytes(b[9..17].try_into().map_err(|_| "bad status")?);
        if done != shown {
            eprintln!("{done}/{count} chunks verified");
            shown = done;
        }
        match b[0] {
            0 => sleep(Duration::from_secs(1)),
            1 => {
                eprintln!("this job cost {} TER", market::show(spent));
                break;
            }
            _ => return Err(format!("job failed after paying {} TER: {}", market::show(spent), text(&b[17..]))),
        }
    }
    (0..count as u32)
        .map(|i| match ask(&mut app, hub, &Message::Fetch(i).encode())? {
            (0, data) => Ok(data),
            (_, why) => Err(text(&why)),
        })
        .collect()
}

/// The operator's tool for the account book.
pub fn operator(a: &Args, book: &str) -> Result<(), String> {
    let path = PathBuf::from(book);
    let io = |e: std::io::Error| format!("{book}: {e}");
    if let Some(id) = a.opt("--approve") {
        let id = eyabt_sdk::parse_node_id_hex(id)?.to_string();
        Accounts::approve(&path, &id).map_err(io)?;
    }
    if let Some(id) = a.opt("--credit") {
        let id = eyabt_sdk::parse_node_id_hex(id)?.to_string();
        let amount = a.opt("--amount").and_then(market::parse_ter).ok_or("--credit needs --amount TER")?;
        Accounts::credit(&path, &id, amount).map_err(io)?;
    }
    let accounts = Accounts::read(&path).map_err(io)?;
    for renter in accounts.renters() {
        println!("renter {renter}: balance {} TER", market::show(accounts.balance(renter)));
    }
    for device in &accounts.approved {
        let (tasks, owed) = accounts.owed.get(device).copied().unwrap_or_default();
        println!("device {device}: owed {} TER for {tasks} verified tasks", market::show(owed));
    }
    Ok(())
}
