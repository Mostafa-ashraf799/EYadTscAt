//! The hub: owners announce what they rent out, renters send jobs, the hub runs
//! them, verifies them and keeps the account book.
use crate::job::{Job, Peer};
use crate::{connect, Args, STALL, STATUS_BUSY, TICK};
use eyabt_sdk::{Event, Eyabt, NodeId, STATUS_DENIED, STATUS_FAILED};
use eyadtscat::hub::{Accounts, Message, MAX_REQUEST};
use eyadtscat::market::{self, Offer};
use eyadtscat::{sched::Sched, task::Task};
use std::collections::HashMap;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

pub const HUB_SERVICE: &str = "eyad.hub";
/// How often an owner's device says it is available.
pub const ANNOUNCE_EVERY: Duration = Duration::from_secs(10);
/// An offer not repeated for this long is stale.
const FRESH: Duration = Duration::from_secs(35);

struct Rented {
    /// The submit request, so that sending it again does not charge again.
    request: Vec<u8>,
    job: Job,
    failed: Option<String>,
    spent: u64,
}

impl Rented {
    fn running(&self) -> bool {
        self.failed.is_none() && !self.job.sched.over()
    }
}

struct Hub {
    book: PathBuf,
    offers: HashMap<NodeId, (Offer, Instant)>,
    /// The latest job of each renter; its results stay until the next one.
    jobs: HashMap<NodeId, Rented>,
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
        if self.jobs.get(&from).is_some_and(|r| r.request == request && r.failed.is_none()) {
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
        let peers: Vec<Peer> = chosen.iter().filter_map(|&n| offers[n].map(|o| Peer::new(ids[n], o.price))).collect();
        eprintln!("job from {renter}: {} tasks on {} devices", tasks.len(), peers.len());
        let job = Job::new(Sched::new(tasks, replicas), peers, replicas);
        self.jobs.insert(from, Rented { request, job, failed: None, spent: 0 });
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
                    b.extend_from_slice(&r.spent.to_le_bytes());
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

    /// Moves the running job along with one network event.
    fn advance(&mut self, app: &mut Eyabt, event: Event) -> Result<(), String> {
        let Some((renter, rented)) = self.jobs.iter_mut().find(|(_, r)| r.running()) else { return Ok(()) };
        let Some(settled) = rented.job.handle(app, event) else { return Ok(()) };
        let units = market::units(rented.job.sched.task(settled.chunk));
        for (device, price, matched) in settled.voters {
            if matched && price > 0 {
                Accounts::pay(&self.book, &renter.to_string(), &device.to_string(), units, price)
                    .map_err(|e| format!("cannot write the account book: {e}"))?;
                rented.spent += units * price;
            }
        }
        Ok(())
    }
}

pub fn serve(a: &Args) -> Result<(), String> {
    let mut hub = Hub { book: PathBuf::from(a.need("--book")?), offers: HashMap::new(), jobs: HashMap::new() };
    hub.accounts()?;
    let online = || -> Result<Eyabt, String> {
        let mut app = connect(a)?;
        app.register_service(HUB_SERVICE).map_err(|e| e.to_string())?;
        Ok(app)
    };
    let mut app = online()?;
    println!("hub ready: {}", app.id());
    loop {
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
                    match online() {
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
