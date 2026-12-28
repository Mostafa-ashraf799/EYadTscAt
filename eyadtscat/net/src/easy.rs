//! The short commands: `server` for the operator, `join` for a device owner,
//! and `--code` for a renter. They only fill in the long options.
use crate::{hub, Args};
use eyabt_sdk::load_or_create;
use eyadtscat::invite::Invite;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

/// Where keys and the operator's book live: EYAD_HOME, or .eyadtscat in the
/// user's home folder.
fn home() -> Result<PathBuf, String> {
    let dir = match std::env::var_os("EYAD_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => {
            let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
            PathBuf::from(home.ok_or("cannot find your home folder; set EYAD_HOME")?).join(".eyadtscat")
        }
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

fn id_of(key: &Path) -> Result<String, String> {
    Ok(load_or_create(key)?.0.node_id().to_string())
}

/// Turns `--code X` into the options it stands for. `name` is the default key.
pub fn expand(a: &mut Args, name: &str) -> Result<String, String> {
    let code = a.need("--code")?;
    let invite = Invite::parse(code).ok_or("that invite code is damaged: copy the whole line")?;
    let key = match a.opt("--key") {
        Some(key) => PathBuf::from(key),
        None => {
            let key = home()?.join(name);
            a.push("--key", key.to_str().ok_or("the home folder's name is not valid text")?);
            key
        }
    };
    a.push("--connect", &invite.address.to_string());
    a.push("--bridge", &invite.bridge);
    a.push("--hub", &invite.hub);
    id_of(&key)
}

/// A device joins: `join CODE [--rent PRICE] [limits]`.
pub fn join(mut a: Args) -> Result<Args, String> {
    if a.0.first().is_some_and(|f| !f.starts_with("--")) {
        let code = a.0.remove(0);
        a.push("--code", &code);
    }
    let id = expand(&mut a, "device.key")?;
    let hub = a.need("--hub")?.to_string();
    a.push("--coordinator", &hub);
    a.0.push("--announce".into());
    println!("this device's ID (send it to the hub's operator for approval):\n  {id}");
    Ok(a)
}

struct Bridge(Child);

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The operator's one command: runs the bridge and the hub, prints the code.
pub fn server(mut a: Args) -> Result<(), String> {
    let address: SocketAddr = a
        .need("--address")?
        .parse()
        .map_err(|_| "--address: this computer's ip:port as other devices see it, e.g. 192.168.1.10:7000")?;
    if address.ip().is_unspecified() || address.port() == 0 {
        return Err("--address must be the address other devices can reach".into());
    }
    let dir = match a.opt("--dir") {
        Some(dir) => PathBuf::from(dir),
        None => home()?.join("server"),
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = |name: &str| dir.join(name).to_str().map(String::from).ok_or("the folder's name is not valid text");

    // The bridge program sits beside this one.
    let cli = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(format!("eyabt-cli{}", std::env::consts::EXE_SUFFIX));
    if !cli.is_file() {
        return Err(format!("put the eyabt-cli program next to this one: {} is missing", cli.display()));
    }
    let out = Command::new(&cli).args(["id", "--identity-file", &path("bridge.key")?]).output().map_err(|e| e.to_string())?;
    let bridge = String::from_utf8_lossy(&out.stdout)
        .split(|c: char| !c.is_ascii_hexdigit())
        .find(|w| w.len() == 64)
        .ok_or("could not read the bridge's ID")?
        .to_string();
    let listen = if address.is_ipv4() { "0.0.0.0" } else { "[::]" };
    // Stop early if something else holds the port: we would talk to it instead.
    let listen = format!("{listen}:{}", address.port());
    drop(std::net::TcpListener::bind(&listen).map_err(|e| format!("cannot use {listen}: {e}"))?);
    let log = std::fs::File::create(dir.join("bridge.log")).map_err(|e| e.to_string())?;
    let child = Command::new(&cli)
        .args(["relay", "--enable", "--identity-file", &path("bridge.key")?, "--local-listen", &listen])
        .stdin(Stdio::null())
        .stdout(log.try_clone().map_err(|e| e.to_string())?)
        .stderr(log)
        .spawn()
        .map_err(|e| format!("cannot start the bridge: {e}"))?;
    let mut running = Bridge(child);
    let local = SocketAddr::new(if address.is_ipv4() { [127, 0, 0, 1].into() } else { std::net::Ipv6Addr::LOCALHOST.into() }, address.port());
    for tries in 0.. {
        if TcpStream::connect_timeout(&local, Duration::from_millis(200)).is_ok() {
            break;
        }
        if tries > 100 || running.0.try_wait().map_err(|e| e.to_string())?.is_some() {
            return Err(format!("the bridge did not start; see {}", dir.join("bridge.log").display()));
        }
        sleep(Duration::from_millis(100));
    }

    let hub_key = path("hub.key")?;
    let invite = Invite { address, bridge: bridge.clone(), hub: id_of(Path::new(&hub_key))? };
    let (book, me) = (path("book.csv")?, std::env::args().next().unwrap_or_else(|| "eyad-net".into()));
    println!("\ninvite code (give it to device owners and renters):\n\n  {}\n", invite.code());
    println!("approve a device:   {me} operator \"{book}\" --approve DEVICE_ID");
    println!("give test credit:   {me} operator \"{book}\" --credit RENTER_ID --amount 100\n");
    for (flag, value) in [("--key", &hub_key), ("--connect", &local.to_string()), ("--bridge", &bridge), ("--book", &book)] {
        a.push(flag, value);
    }
    if a.opt("--dashboard").is_none() {
        a.push("--dashboard", "127.0.0.1:8088");
    }
    hub::serve(&a)
}
