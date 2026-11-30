//! Lock, unlock or toggle the in-game overlay through the client's local RPC.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process;
use std::thread;
use std::time::{Duration, Instant};

use memchr::memmem;
use serde_json::{Value, json};

const USAGE: &str = "\
Lock, unlock or toggle the in-game overlay through the client's local RPC.

usage: sunbird-overlay-lock lock|unlock|toggle|watch [GAME_PID]
       sunbird-overlay-lock serve

For compositors without global shortcuts: bind these to keys instead.
Without GAME_PID, the PID the overlay last opened for is read from the log.

The client lets an application open a few RPC connections at once, then one
every 30 seconds, so a connection per keypress soon queues up. The first
command therefore stays in the background with its connection open, and later
ones go through it. It exits when the client closes the connection.

serve is that background part as a service: it runs in the foreground,
connects whenever the client runs, and meanwhile answers commands with an
error instead of starting a connection of their own.

toggle asks the client for the overlay's current state (OVERLAY_UPDATE), so
closing the overlay with Esc or a click doesn't put it out of step. If the
client sends no state, it falls back to the last state this command set.
watch prints every overlay event the client sends, for troubleshooting.

The local RPC handshake needs an application ID; a default one is built in,
SUNBIRD_RPC_CLIENT_ID overrides it. An application ID is public, not a secret.
";

const DEFAULT_CLIENT_ID: &str = "1576665770111410370";
/// A rate-limited handshake is answered within 30 seconds.
const HANDSHAKE_WAIT: Duration = Duration::from_secs(35);
/// How long the client gets to answer a command.
const REPLY_WAIT: Duration = Duration::from_secs(5);
/// How long the client gets to report the current state.
const STATE_WAIT: Duration = Duration::from_millis(500);
/// How much of the log a look re-reads before where the last one ended.
const OVERLAP: u64 = 256;
/// Log entries naming the game the overlay is for; its PID follows in quotes.
const PID_MARKERS: [&str; 2] = [
    r#""overlay: opened for game pid","fields":{"game_pid":""#,
    r#""overlay: shown over game pid","fields":{"game_pid":""#,
];

enum Error {
    /// Report it to whoever ran the command.
    Failure(String),
    /// The RPC connection is unusable: the background process has to stop.
    Lost(String),
}
use Error::{Failure, Lost};

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Failure(msg) | Lost(msg) => f.write_str(msg),
        }
    }
}

fn failure(e: impl fmt::Display) -> Error {
    Failure(e.to_string())
}

/// An I/O error on one of this command's own files.
fn in_file(path: &Path) -> impl Fn(io::Error) -> Error + '_ {
    move |e| Failure(format!("{}: {e}", path.display()))
}

/// An I/O error on the RPC connection.
fn lost(e: io::Error) -> Error {
    Lost(match e.kind() {
        io::ErrorKind::UnexpectedEof => "the client closed the connection".into(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
            "the client stopped responding".into()
        }
        _ => e.to_string(),
    })
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn runtime_dir() -> PathBuf {
    env_dir("XDG_RUNTIME_DIR")
        .unwrap_or_else(|| format!("/run/user/{}", unsafe { libc::getuid() }).into())
}

/// The background process listens here,
fn control_socket() -> PathBuf {
    runtime_dir().join("sunbird-overlay-lock.sock")
}

/// and holds a lock on this while it runs.
fn control_lock() -> PathBuf {
    runtime_dir().join("sunbird-overlay-lock.lock")
}

/// The client's log, followed for the game the overlay is for. After the first
/// look, each one reads only what was appended since the last.
struct GameLog {
    dir: PathBuf,
    /// Inode of the log, and how far it has been read.
    read: Option<(u64, u64)>,
    pid: Option<u32>,
}

impl GameLog {
    fn new() -> Self {
        let state = env_dir("XDG_STATE_HOME")
            .unwrap_or_else(|| env_dir("HOME").unwrap_or_default().join(".local/state"));
        GameLog {
            dir: state.join("discord-phoenix/logs"),
            read: None,
            pid: None,
        }
    }

    /// The PID the overlay last opened for.
    fn game_pid(&mut self) -> Result<u32, Error> {
        if let Ok(mut log) = File::open(self.dir.join("discord-desktop.log"))
            && let Ok(meta) = log.metadata()
        {
            let from = match self.read {
                // Re-read a little in case the last look cut an entry off.
                Some((ino, len)) if ino == meta.ino() && len <= meta.len() => {
                    len.saturating_sub(OVERLAP)
                }
                // First look, or the log has rotated: then the entry can be in an
                // older one. Newest first; the current log's entries win over both.
                _ => {
                    self.pid = ["discord-desktop.log.1", "discord-desktop.log.2"]
                        .iter()
                        .find_map(|name| last_pid(&fs::read(self.dir.join(name)).ok()?));
                    0
                }
            };
            let mut appended = Vec::new();
            if log
                .seek(SeekFrom::Start(from))
                .and_then(|_| log.read_to_end(&mut appended))
                .is_ok()
            {
                self.pid = last_pid(&appended).or(self.pid);
                self.read = Some((meta.ino(), from + appended.len() as u64));
            }
        }
        let pid = self.pid.ok_or_else(|| {
            Failure(format!(
                "no game PID in {}; is a game running with the overlay?",
                self.dir.display()
            ))
        })?;
        if !Path::new(&format!("/proc/{pid}")).exists() {
            return Err(Failure(format!(
                "game pid {pid}, the last the overlay opened for, is not running"
            )));
        }
        Ok(pid)
    }
}

/// The PID in the last complete marker entry of the log.
fn last_pid(log: &[u8]) -> Option<u32> {
    PID_MARKERS
        .iter()
        .filter_map(|marker| {
            let mut end = log.len();
            while let Some(at) = memmem::rfind(&log[..end], marker.as_bytes()) {
                let rest = &log[at + marker.len()..];
                let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
                if digits > 0 && rest.get(digits) == Some(&b'"') {
                    return Some((at, std::str::from_utf8(&rest[..digits]).ok()?.parse().ok()?));
                }
                end = at; // cut off mid-write: look further back
            }
            None
        })
        .max_by_key(|&(at, _)| at)
        .map(|(_, pid)| pid)
}

/// Which of `fds` are readable (or closed), waiting up to `timeout`; None waits forever.
fn poll(fds: &[RawFd], timeout: Option<Duration>) -> io::Result<Vec<bool>> {
    let mut pollfds: Vec<_> = fds
        .iter()
        .map(|&fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    let ms = timeout.map_or(-1, |t| {
        t.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32
    });
    while unsafe { libc::poll(pollfds.as_mut_ptr(), pollfds.len() as libc::nfds_t, ms) } < 0 {
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
    Ok(pollfds.iter().map(|p| p.revents != 0).collect())
}

/// A connection to the client's local RPC that follows the overlay's lock state.
struct Rpc {
    sock: UnixStream,
    /// Game the state below is for.
    pid: Option<u32>,
    /// As the client last reported it, or as last set here.
    locked: Option<bool>,
    nonces: u64,
}

impl Rpc {
    fn connect(client_id: &str) -> Result<Self, Error> {
        Self::handshake(Self::open()?, client_id)
    }

    /// The client's RPC socket, if it is running.
    fn open() -> Result<UnixStream, Error> {
        let runtime = runtime_dir();
        (0..10)
            .find_map(|i| UnixStream::connect(runtime.join(format!("discord-ipc-{i}"))).ok())
            .ok_or_else(|| {
                Failure(format!(
                    "no discord-ipc socket in {}; is the client running and logged in?",
                    runtime.display()
                ))
            })
    }

    /// Introduce ourselves; this is what the client rate-limits.
    fn handshake(sock: UnixStream, client_id: &str) -> Result<Self, Error> {
        sock.set_write_timeout(Some(REPLY_WAIT)).map_err(lost)?;
        let mut rpc = Rpc {
            sock,
            pid: None,
            locked: None,
            nonces: 0,
        };
        rpc.send(0, &json!({"v": 1, "client_id": client_id}))?;
        match rpc.recv(HANDSHAKE_WAIT)? {
            None => Err(Failure("the client did not answer the handshake".into())),
            Some(reply) if reply["evt"] == "READY" => Ok(rpc),
            Some(reply) => Err(Failure(format!("handshake refused: {reply}"))),
        }
    }

    fn send(&mut self, op: i32, payload: &Value) -> Result<(), Error> {
        let data = payload.to_string();
        let mut frame = Vec::with_capacity(8 + data.len());
        frame.extend(op.to_le_bytes());
        frame.extend((data.len() as i32).to_le_bytes());
        frame.extend(data.as_bytes());
        self.sock.write_all(&frame).map_err(lost)
    }

    /// The next message, or None if none starts within `timeout`. Answers pings
    /// and notes the lock state from OVERLAY_UPDATE events on the way.
    fn recv(&mut self, timeout: Duration) -> Result<Option<Value>, Error> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if !poll(&[self.sock.as_raw_fd()], Some(left)).map_err(lost)?[0] {
                return Ok(None);
            }
            // A message that has started arrives whole.
            self.sock.set_read_timeout(Some(REPLY_WAIT)).map_err(lost)?;
            let mut head = [0; 8];
            self.sock.read_exact(&mut head).map_err(lost)?;
            let op = i32::from_le_bytes(head[..4].try_into().unwrap());
            let mut body = vec![0; u32::from_le_bytes(head[4..].try_into().unwrap()) as usize];
            self.sock.read_exact(&mut body).map_err(lost)?;
            let msg: Value = serde_json::from_slice(&body)
                .map_err(|e| Lost(format!("unreadable message from the client: {e}")))?;
            match op {
                2 => return Err(Lost(format!("the client closed the connection: {msg}"))),
                3 => {
                    self.send(4, &msg)?; // ping
                    continue;
                }
                _ => {}
            }
            if msg["evt"] == "OVERLAY_UPDATE"
                && let Some(locked) = msg["data"]["locked"].as_bool()
            {
                self.locked = Some(locked);
            }
            return Ok(Some(msg));
        }
    }

    /// Send a command and return the client's reply to it.
    fn command(&mut self, cmd: &str, args: Value, evt: Option<&str>) -> Result<Value, Error> {
        self.nonces += 1;
        let nonce = format!("{}-{}", process::id(), self.nonces);
        let mut payload = json!({"cmd": cmd, "nonce": nonce, "args": args});
        if let Some(evt) = evt {
            payload["evt"] = evt.into();
        }
        self.send(1, &payload)?;
        let deadline = Instant::now() + REPLY_WAIT;
        while let Some(msg) = self.recv(deadline.saturating_duration_since(Instant::now()))? {
            if msg["nonce"] == nonce {
                if msg["evt"] == "ERROR" {
                    return Err(Failure(format!("{cmd} refused: {}", msg["data"])));
                }
                return Ok(msg);
            }
        }
        Err(Lost(format!("the client did not answer {cmd}")))
    }

    /// Subscribe to the overlay's state for this game, if not already.
    fn follow(&mut self, pid: u32) -> Result<(), Error> {
        if self.pid == Some(pid) {
            return Ok(());
        }
        if let Some(old) = self.pid
            && let Err(e @ Lost(_)) =
                self.command("UNSUBSCRIBE", json!({"pid": old}), Some("OVERLAY_UPDATE"))
        {
            return Err(e);
        }
        (self.pid, self.locked) = (Some(pid), None);
        match self.command("SUBSCRIBE", json!({"pid": pid}), Some("OVERLAY_UPDATE")) {
            Ok(_) => {}
            Err(Failure(_)) => return Ok(()),
            Err(e) => return Err(e),
        }
        // The client reports the current state right after its reply.
        let deadline = Instant::now() + STATE_WAIT;
        while self.locked.is_none()
            && self
                .recv(deadline.saturating_duration_since(Instant::now()))?
                .is_some()
        {}
        Ok(())
    }

    fn set_locked(&mut self, pid: u32, locked: bool) -> Result<(), Error> {
        self.follow(pid)?;
        self.command(
            "SET_OVERLAY_LOCKED",
            json!({"locked": locked, "pid": pid}),
            None,
        )?;
        self.locked = Some(locked);
        Ok(())
    }
}

/// Carry out lock, unlock or toggle; say what was done.
fn run(rpc: &mut Rpc, action: &str, pid: u32) -> Result<String, Error> {
    let action = match action {
        "toggle" => {
            rpc.follow(pid)?;
            // No state from the client and none set here yet: the overlay starts out locked.
            if rpc.locked == Some(false) {
                "lock"
            } else {
                "unlock"
            }
        }
        "lock" | "unlock" => action,
        _ => return Err(Failure(format!("unknown command {action:?}"))),
    };
    rpc.set_locked(pid, action == "lock")?;
    Ok(format!("overlay {action}ed (game pid {pid})"))
}

/// A command's request from the control socket: one line of JSON. Read it before
/// answering, or closing early could fail the command's write instead.
fn read_request(conn: &UnixStream) -> Option<Value> {
    let _ = conn.set_read_timeout(Some(REPLY_WAIT));
    let _ = conn.set_write_timeout(Some(REPLY_WAIT));
    let mut line = String::new();
    BufReader::new(conn).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

fn send_line(conn: &mut UnixStream, reply: &Value) {
    let _ = writeln!(conn, "{reply}"); // the command may have given up waiting
}

/// Answer commands on the control socket with an error: those queued already,
/// and those that arrive within `period`.
fn refuse(server: &UnixListener, error: &str, period: Duration) {
    let deadline = Instant::now() + period;
    while let Ok(ready) = poll(
        &[server.as_raw_fd()],
        Some(deadline.saturating_duration_since(Instant::now())),
    ) && ready[0]
        && let Ok((mut conn, _)) = server.accept()
    {
        if read_request(&conn).is_some() {
            send_line(&mut conn, &json!({"error": error}));
        }
    }
}

/// Answer one command from the control socket. Errs only when the RPC connection is lost.
fn handle(rpc: &mut Rpc, log: &mut GameLog, mut conn: UnixStream) -> Result<(), Error> {
    let Some(request) = read_request(&conn) else {
        return Ok(());
    };
    let pid = match request["pid"].as_u64() {
        Some(pid) => Ok(pid as u32),
        None => log.game_pid(),
    };
    match pid.and_then(|pid| run(rpc, request["action"].as_str().unwrap_or_default(), pid)) {
        Ok(done) => send_line(&mut conn, &json!({"done": done})),
        Err(Failure(e)) => send_line(&mut conn, &json!({"error": e})),
        Err(Lost(e)) => {
            send_line(
                &mut conn,
                &json!({"error": format!("lost the client connection: {e}")}),
            );
            return Err(Lost(e));
        }
    }
    Ok(())
}

/// Run commands from the control socket until the RPC connection is lost.
fn serve(rpc: &mut Rpc, server: &UnixListener) -> Error {
    let mut log = GameLog::new();
    loop {
        let ready = match poll(&[server.as_raw_fd(), rpc.sock.as_raw_fd()], None) {
            Ok(ready) => ready,
            Err(e) => return lost(e),
        };
        // An event: note it, or notice the client went away.
        if ready[1]
            && let Err(e) = rpc.recv(Duration::ZERO)
        {
            return e;
        }
        if ready[0]
            && let Ok((conn, _)) = server.accept()
            && let Err(e) = handle(rpc, &mut log, conn)
        {
            return e;
        }
    }
}

/// Take the lock and listen on the control socket. If another process holds the
/// lock: wait for it to let go if `wait`, else None.
fn listen(wait: bool) -> Result<Option<(File, UnixListener)>, Error> {
    let lock_path = control_lock();
    let lock = File::create(&lock_path).map_err(in_file(&lock_path))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) if wait => {
            eprintln!("waiting for the background process a command started to exit");
            lock.lock().map_err(in_file(&lock_path))?;
        }
        Err(fs::TryLockError::WouldBlock) => return Ok(None),
        Err(fs::TryLockError::Error(e)) => return Err(in_file(&lock_path)(e)),
    }
    let control = control_socket();
    let _ = fs::remove_file(&control); // left by one that has exited
    let server = UnixListener::bind(&control).map_err(in_file(&control))?;
    Ok(Some((lock, server)))
}

/// The background part in the foreground, for a service manager: connect
/// whenever the client runs, and meanwhile answer commands with an error.
/// Returns only if it cannot listen.
fn serve_forever(client_id: &str) -> Error {
    let (_lock, server) = match listen(true) {
        Ok(listening) => listening.expect("listen waits for the lock"),
        Err(e) => return e,
    };
    let mut last = String::new();
    loop {
        let (error, retry) = match Rpc::open() {
            Err(e) => (e, Duration::from_secs(2)),
            Ok(sock) => match Rpc::handshake(sock, client_id) {
                Ok(mut rpc) => {
                    eprintln!("connected to the client");
                    last.clear();
                    let e = serve(&mut rpc, &server);
                    (
                        Failure(format!("lost the client connection: {e}")),
                        Duration::ZERO,
                    )
                }
                // Each handshake counts against the client's rate limit.
                Err(e) => (e, Duration::from_secs(30)),
            },
        };
        let error = error.to_string();
        if error != last {
            eprintln!("{error}");
        }
        refuse(&server, &error, retry);
        last = error;
    }
}

/// Connect to the client and keep serving commands from a background fork.
/// False if another command is starting one already.
fn start(client_id: &str) -> Result<bool, Error> {
    let Some((_lock, server)) = listen(false)? else {
        return Ok(false);
    };
    let control = control_socket();
    // Commands sent meanwhile wait on the socket until the connection is up.
    let give_up = |e: Error| {
        refuse(&server, &e.to_string(), Duration::ZERO);
        let _ = fs::remove_file(&control);
        e
    };
    let mut rpc = Rpc::connect(client_id).map_err(give_up)?;
    match unsafe { libc::fork() } {
        -1 => return Err(give_up(failure(io::Error::last_os_error()))),
        0 => {}
        _ => return Ok(true), // the fork holds the lock and both sockets now
    }
    unsafe { libc::setsid() };
    // Don't hold the caller's terminal or pipes open.
    if let Ok(null) = File::options().read(true).write(true).open("/dev/null") {
        for fd in 0..3 {
            unsafe { libc::dup2(null.as_raw_fd(), fd) };
        }
    }
    let e = serve(&mut rpc, &server);
    refuse(
        &server,
        &format!("lost the client connection: {e}"),
        Duration::ZERO,
    );
    let _ = fs::remove_file(&control);
    process::exit(0)
}

/// Hand the command to the background process; None if none is listening.
fn ask(action: &str, pid: Option<u32>) -> Result<Option<Value>, Error> {
    let mut conn = match UnixStream::connect(control_socket()) {
        Ok(conn) => conn,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(failure(e)),
    };
    // One that is still starting answers once its handshake is through.
    conn.set_read_timeout(Some(HANDSHAKE_WAIT + REPLY_WAIT))
        .map_err(failure)?;
    writeln!(conn, "{}", json!({"action": action, "pid": pid})).map_err(failure)?;
    let mut line = String::new();
    match BufReader::new(conn).read_line(&mut line) {
        Ok(0) => Err(Failure(
            "the background process closed without answering".into(),
        )),
        Ok(_) => serde_json::from_str(&line).map(Some).map_err(failure),
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => Err(Failure(
            "the background process did not answer in time".into(),
        )),
        Err(e) => Err(failure(e)),
    }
}

/// Lock, unlock or toggle through the background process, starting it if needed.
fn request(action: &str, pid: Option<u32>, client_id: &str) -> Result<String, Error> {
    let give_up = Instant::now() + Duration::from_secs(2);
    let reply = loop {
        if let Some(reply) = ask(action, pid)? {
            break reply;
        }
        // Nothing listening: become the background process, unless another
        // command is starting it right now.
        if start(client_id)? {
            break ask(action, pid)?.ok_or_else(|| {
                Failure("the background process stopped right after starting".into())
            })?;
        }
        if Instant::now() > give_up {
            return Err(Failure(format!(
                "nothing answers on {}",
                control_socket().display()
            )));
        }
        thread::sleep(Duration::from_millis(10));
    };
    match reply["done"].as_str() {
        Some(done) => Ok(done.into()),
        None => Err(Failure(
            reply["error"]
                .as_str()
                .unwrap_or("the background process gave no answer")
                .into(),
        )),
    }
}

fn watch(client_id: &str, pid: Option<u32>) -> Result<(), Error> {
    let pid = match pid {
        Some(pid) => pid,
        None => GameLog::new().game_pid()?,
    };
    let mut rpc = Rpc::connect(client_id)?;
    let reply = rpc.command("SUBSCRIBE", json!({"pid": pid}), Some("OVERLAY_UPDATE"))?;
    let mut out = io::stdout();
    let _ = writeln!(out, "subscribe: {reply}");
    loop {
        if let Some(msg) = rpc.recv(Duration::from_secs(60))?
            && writeln!(out, "{msg}").is_err()
        {
            return Ok(());
        }
    }
}

fn usage() -> ! {
    eprint!("{USAGE}");
    process::exit(1)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (action, pid) = match args.as_slice() {
        [action] => (action.as_str(), None),
        [action, pid] => (
            action.as_str(),
            Some(pid.parse().unwrap_or_else(|_| usage())),
        ),
        _ => usage(),
    };
    let client_id = std::env::var("SUNBIRD_RPC_CLIENT_ID")
        .ok()
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| DEFAULT_CLIENT_ID.into());
    let result = match (action, pid) {
        ("serve", None) => Err(serve_forever(&client_id)),
        ("watch", _) => watch(&client_id, pid).map(|()| None),
        ("lock" | "unlock" | "toggle", _) => request(action, pid, &client_id).map(Some),
        _ => usage(),
    };
    match result {
        Ok(Some(done)) => println!("{done}"),
        Ok(None) => {}
        Err(e) => {
            eprintln!("{e}");
            process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::last_pid;

    fn entry(message: &str, pid: &str) -> String {
        format!(r#"{{"message":"overlay: {message} game pid","fields":{{"game_pid":"{pid}"}}}}"#)
    }

    #[test]
    fn newest_entry_wins() {
        let log = [
            entry("opened for", "100"),
            entry("shown over", "200"),
            entry("opened for", "300"),
        ]
        .join("\n");
        assert_eq!(last_pid(log.as_bytes()), Some(300));
        let log = [entry("opened for", "100"), entry("shown over", "200")].join("\n");
        assert_eq!(last_pid(log.as_bytes()), Some(200));
    }

    #[test]
    fn skips_an_entry_cut_off_mid_write() {
        let log = entry("opened for", "100") + "\n" + &entry("opened for", "2345")[..60];
        assert_eq!(last_pid(log.as_bytes()), Some(100));
    }

    #[test]
    fn ignores_other_overlay_entries() {
        assert_eq!(last_pid(entry("hidden for", "100").as_bytes()), None);
    }
}
