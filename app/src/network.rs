//! Sending clips to other computers and receiving theirs: Ditto's "Send To" menu and Friends
//! options (Client.cpp, Server.cpp, AutoSendToClientThread.cpp, MainFrmThread.cpp).
//!
//! The protocol, the encryption and the conversion of clipboard formats are in
//! `ditto_core::net`. This file owns the sockets and the threads:
//!
//! * a listener, which exists only while "Receive clips" is on and a password is set;
//! * one thread per incoming connection, a limited number at a time;
//! * one thread that sends every new copy to the friends marked "Send All Copies";
//! * a thread for each "Send To" from the menu.
//!
//! Who gets which copied files, and from whom they are fetched, is in [`files`].
//!
//! Safety rules, all of them deliberate differences from Ditto: nothing listens by default;
//! there is no built-in password and nothing moves without one; every read and write has a
//! time-out and every connection an overall time limit; a sender that fails the password is
//! made to wait before it may try again.
//!
//! A clip that arrived from a friend is never sent on by "Send All Copies". Ditto achieves
//! that in two steps, and so does this: received clips are saved on a path of their own,
//! which sends nothing ([`Node::take_in`], Ditto `OnSaveRemoteClips`); and when such a clip
//! is put on the clipboard it carries the marker that makes the clipboard watcher skip it
//! (`ditto_platform::clipboard::SELF_MARKER`, Ditto's "Clipboard Viewer Ignore"). In case the
//! marker gets lost on the way through the system clipboard, a copy that looks like a clip
//! just put there for a friend is not sent either ([`Echo`]).

use std::cell::Cell;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ditto_core::i18n::{Message, Translator, mark};
use ditto_core::model::{ClipContent, png_dimensions};
use ditto_core::net::files::FileLimits;
use ditto_core::net::formats as wire_formats;
use ditto_core::net::remote::{self, RemoteFiles};
use ditto_core::net::sent::{self, SentClips};
use ditto_core::net::session::{self, Budget, Identity, Limits, OutgoingClip, Received, Sender, WireFormat};
use ditto_core::net::settings::{MAX_CUSTOM_FRIENDS, MAX_FRIENDS, parse_address};
use ditto_core::net::wire::{self, DEFAULT_PORT};
use ditto_core::net::{NetError, NetworkSettings, crypto};
use ditto_core::settings::Settings;
use ditto_core::store::{AddOptions, DuplicatePolicy, Store};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Listener, Manager};

use crate::state::{AppState, EVENT_CLIP_CAPTURED, EVENT_SETTINGS_CHANGED, emit_clips_changed, state};

mod files;
pub use files::{FetchError, Stage, Watch};

/// Something to tell the user: `{ text, error }`. The windows show it as a toast.
pub const EVENT_NETWORK_MESSAGE: &str = "network-message";
/// The listener started, stopped or failed: the Friends page reads the status again.
pub const EVENT_NETWORK_STATUS: &str = "network-status";

/// Translated where it is told.
const NO_PASSWORD: &str = mark("Set a network password in Options - Friends first. Without one, nothing is sent or received.");
/// "Send To" jobs running at once; more are refused until one finishes.
const MAX_MANUAL_SENDS: usize = 4;
/// Copies waiting for "Send All Copies". They are sent in one go, so this only fills up
/// while a friend cannot be reached.
const AUTO_SEND_QUEUE: usize = 256;
/// A friend's name may resolve to several addresses; this many are tried.
const MAX_ADDRESSES_TRIED: usize = 4;
/// And this many are looked at to find out whether an address is the friend's.
const MAX_NAME_ADDRESSES: usize = 64;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ---- what the node needs from the app -------------------------------------------------------

/// A message for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notice {
    pub text: String,
    pub error: bool,
}

/// The rest of the app, as far as the network code is concerned. The app implements it over
/// its own state; the tests over an in-memory history and a pretend clipboard.
pub trait Host: Send + Sync + 'static {
    fn settings(&self) -> Settings;
    fn store(&self) -> MutexGuard<'_, Store>;
    /// Put a clip on the clipboard in such a way that it is not saved as a new copy.
    fn write_clipboard(&self, content: &ClipContent) -> Result<(), String>;
    /// This computer's host name.
    fn host_name(&self) -> String;
    /// Clips were added to the history.
    fn clips_changed(&self);
    fn notify(&self, notice: Notice);
    /// The listener started, stopped or failed.
    fn status_changed(&self);
    /// The folder for what has to be kept: the files that are fetched, and a note of what was sent
    /// to whom. Without one, no files are fetched, and the note is forgotten with the program.
    fn data_dir(&self) -> Option<PathBuf> {
        None
    }
    /// The free space of the disk a folder is on, if it is known.
    fn free_space(&self, _folder: &Path) -> Option<u64> {
        None
    }
    /// The addresses a computer's name leads to. Nothing if nobody answers to it.
    fn resolve(&self, name: &str) -> Vec<Ipv4Addr> {
        let found = (name, 0).to_socket_addrs().map(|all| all.take(MAX_NAME_ADDRESSES).collect()).unwrap_or_else(|_| Vec::new());
        found.iter().filter_map(|address| if let IpAddr::V4(ip) = address.ip() { Some(ip) } else { None }).collect()
    }
}

/// Time-outs and limits. The defaults are what the app uses; tests shorten them.
#[derive(Debug, Clone)]
pub struct Tuning {
    /// For each address tried when connecting to a friend.
    pub connect_timeout: Duration,
    /// For every single read and write (Ditto `NetworkReadTimeoutMS` = 30 s).
    pub io_timeout: Duration,
    /// For a whole connection, however slowly its bytes trickle in.
    pub session_timeout: Duration,
    /// After the last byte is sent: how long to wait for the receiver to close its end.
    pub goodbye_timeout: Duration,
    /// Incoming connections served at once; further ones are closed straight away.
    pub max_connections: usize,
    pub limits: Limits,
    /// Memory for the clips being received, all connections together.
    pub receive_budget: usize,
    /// Key rounds of what is sent (Ditto: always 100,000).
    pub key_rounds: u32,
    /// How often the listener looks for a new connection and for the order to stop.
    pub accept_poll: Duration,
    /// Make senders that fail the password wait before the next try.
    pub throttle: bool,
    /// How long a clip put on the clipboard for a friend is remembered (see [`Echo`]).
    pub echo_window: Duration,
    /// For a connection that files are copied over, in either direction, however many there are.
    pub file_timeout: Duration,
    /// Connections that are sent files at once; further requests are answered with none.
    pub max_serving: usize,
    pub file_limits: FileLimits,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(10),
            io_timeout: Duration::from_secs(30),
            session_timeout: Duration::from_secs(600),
            goodbye_timeout: Duration::from_secs(3),
            max_connections: 8,
            limits: Limits::default(),
            receive_budget: 768 << 20,
            key_rounds: crypto::STD_KEY_ROUNDS,
            accept_poll: Duration::from_millis(200),
            throttle: true,
            echo_window: Duration::from_secs(30),
            file_timeout: Duration::from_secs(3600),
            max_serving: 4,
            file_limits: FileLimits::default(),
        }
    }
}

// ---- a socket with time limits --------------------------------------------------------------

/// A connection on which no read or write waits longer than the time-out, and which as a
/// whole ends at a deadline: a peer that sends one byte every few seconds does not get to
/// keep a thread for ever.
struct Link<'a> {
    stream: &'a TcpStream,
    /// Can be moved while the connection is in use: files take longer than clips.
    deadline: Rc<Cell<Instant>>,
    io_timeout: Duration,
}

impl<'a> Link<'a> {
    fn new(stream: &'a TcpStream, tuning: &Tuning) -> Link<'a> {
        Link { stream, deadline: Rc::new(Cell::new(Instant::now() + tuning.session_timeout)), io_timeout: tuning.io_timeout }
    }

    fn time_left(&self) -> io::Result<Duration> {
        let left = self.deadline.get().saturating_duration_since(Instant::now()).min(self.io_timeout);
        if left.is_zero() { Err(io::ErrorKind::TimedOut.into()) } else { Ok(left) }
    }
}

/// The outcome of setting a time-out. On macOS a socket that is closed at both ends takes no
/// options any more ("Invalid argument"). Nothing waits on such a socket: reading or writing
/// says at once how it ended.
fn time_out_set(outcome: io::Result<()>) -> io::Result<()> {
    outcome.or_else(|e| if e.kind() == io::ErrorKind::InvalidInput { Ok(()) } else { Err(e) })
}

impl Read for Link<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        time_out_set(self.stream.set_read_timeout(Some(self.time_left()?)))?;
        let mut stream = self.stream;
        stream.read(buf)
    }
}

impl Write for Link<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        time_out_set(self.stream.set_write_timeout(Some(self.time_left()?)))?;
        let mut stream = self.stream;
        stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut stream = self.stream;
        stream.flush()
    }
}

// ---- senders that fail the password ---------------------------------------------------------

const THROTTLE_FIRST_WAIT: Duration = Duration::from_secs(1);
const THROTTLE_LONGEST_WAIT: Duration = Duration::from_secs(60);
const THROTTLE_FORGET_AFTER: Duration = Duration::from_secs(600);
const THROTTLE_MAX_ADDRESSES: usize = 64;

/// Addresses whose connections were turned away, and until when new ones from them are not
/// looked at: 1 s after the first failure, twice as long after each further one, up to a
/// minute. Every look costs a key derivation per password, and every failure is also a guess
/// at the password, so both are made slow. Ditto has nothing of the kind.
#[derive(Debug, Default)]
struct Throttle {
    entries: Vec<Turned>,
}

#[derive(Debug)]
struct Turned {
    ip: IpAddr,
    failures: u32,
    last_failure: Instant,
    blocked_until: Instant,
}

impl Throttle {
    fn is_blocked(&mut self, ip: IpAddr, now: Instant) -> bool {
        self.entries.retain(|e| now.saturating_duration_since(e.last_failure) < THROTTLE_FORGET_AFTER);
        self.entries.iter().any(|e| e.ip == ip && now < e.blocked_until)
    }

    fn failed(&mut self, ip: IpAddr, now: Instant) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.ip == ip) {
            entry.failures = entry.failures.saturating_add(1);
            entry.last_failure = now;
            entry.blocked_until = now + Self::wait_after(entry.failures);
            return;
        }
        if self.entries.len() >= THROTTLE_MAX_ADDRESSES {
            // Forget whoever failed longest ago.
            if let Some(oldest) = (0..self.entries.len()).min_by_key(|&i| self.entries[i].last_failure) {
                self.entries.swap_remove(oldest);
            }
        }
        self.entries.push(Turned { ip, failures: 1, last_failure: now, blocked_until: now + Self::wait_after(1) });
    }

    fn succeeded(&mut self, ip: IpAddr) {
        self.entries.retain(|e| e.ip != ip);
    }

    fn wait_after(failures: u32) -> Duration {
        let doubled = THROTTLE_FIRST_WAIT.saturating_mul(1u32.checked_shl(failures.saturating_sub(1)).unwrap_or(u32::MAX));
        doubled.min(THROTTLE_LONGEST_WAIT)
    }
}

// ---- clips put on the clipboard for a friend --------------------------------------------------

/// What a clip looked like that was just put on the clipboard for a friend. The clipboard
/// write is marked as our own, so normally the copy it causes is not even saved. Should the
/// mark be lost (another clipboard tool taking over the clipboard, say), the copy comes back
/// as a new one, and "Send All Copies" must not send it on: two computers that send each
/// other everything would then pass it back and forth for ever. The clipboard may hand a
/// clip back re-encoded, so it is recognised by its text, or for a picture by its size. A clip
/// with neither is recognised by its custom formats, which no clipboard changes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Echo {
    text: Option<String>,
    image: Option<(u32, u32)>,
    custom: Option<u64>,
}

impl Echo {
    fn of(content: &ClipContent) -> Echo {
        let text = content.plain_text().map(|t| t.replace("\r\n", "\n").trim().to_string()).filter(|t| !t.is_empty());
        let image = if text.is_none() { content.png().and_then(png_dimensions) } else { None };
        let custom = if text.is_none() && image.is_none() { ditto_core::custom_formats::fingerprint(content) } else { None };
        Echo { text, image, custom }
    }

    fn is_recognisable(&self) -> bool {
        self.text.is_some() || self.image.is_some() || self.custom.is_some()
    }
}

// ---- the listener -----------------------------------------------------------------------------

/// The connections being served, so that their number can be limited and they can be closed
/// when the listener stops.
#[derive(Default)]
struct Connections {
    open: Mutex<Vec<(u64, Option<TcpStream>)>>,
    next_id: AtomicU64,
}

impl Connections {
    fn enter(self: &Arc<Self>, stream: &TcpStream, max: usize) -> Option<Slot> {
        let mut open = lock(&self.open);
        if open.len() >= max {
            return None;
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        open.push((id, stream.try_clone().ok()));
        Some(Slot { id, connections: Arc::clone(self) })
    }

    fn close_all(&self) {
        for (_, stream) in lock(&self.open).iter() {
            if let Some(stream) = stream {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }
}

/// One connection's place among the [`Connections`]; freed when dropped.
struct Slot {
    id: u64,
    connections: Arc<Connections>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        lock(&self.connections.open).retain(|(id, _)| *id != self.id);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ListenConfig {
    ip: Ipv4Addr,
    port: u16,
}

struct Listening {
    config: ListenConfig,
    local: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    connections: Arc<Connections>,
}

impl Listening {
    /// Stop accepting and close the port. Returns once the port is closed.
    fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            // The last reference to the node can be dropped by the listener thread itself.
            if thread.thread().id() != std::thread::current().id() {
                let _ = thread.join();
            }
        }
        self.connections.close_all();
    }
}

/// Whether this computer is listening, and if not, why not.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Listen {
    Off,
    NoPassword,
    BadAddress(Message),
    Failed { port: u16, error: String },
    On(SocketAddr),
}

/// What the Friends page shows about this computer.
#[derive(Debug, Clone, Serialize)]
pub struct NetworkStatus {
    /// The name other computers see: the host name as Ditto would send it.
    pub computer_name: String,
    pub host_name: String,
    /// Filled in by the command; the node itself never needs them.
    pub addresses: Vec<String>,
    pub listening: bool,
    /// The port in use while listening.
    pub port: Option<u16>,
    /// One line: "Listening on port 23443", or why not.
    pub status: String,
    /// The status is a problem to fix, not a choice.
    pub problem: bool,
    pub clips_sent: u64,
    pub clips_received: u64,
    pub max_friends: usize,
    pub max_custom_friends: usize,
    pub default_port: u16,
}

// ---- the node ---------------------------------------------------------------------------------

/// A clip read from the history and made ready to send.
struct Prepared {
    id: i64,
    description: String,
    formats: Vec<WireFormat>,
    /// The copied files it stands for, which the other computer comes and asks for.
    files: Vec<String>,
    /// Why its copied files are not among them.
    left_out: Option<Message>,
}

/// Why no connection could be opened: something to say, or what the system said.
enum Trouble {
    Said(Message),
    System(String),
}

impl Trouble {
    fn explain(&self, tr: &Translator) -> String {
        match self {
            Trouble::Said(message) => message.translated(tr),
            Trouble::System(text) => text.clone(),
        }
    }
}

enum SendFailure {
    /// Ditto: "Error opening connection to ..."
    Connect(Trouble),
    /// Ditto: "Error sending clip to ..."
    Transfer(NetError),
}

impl SendFailure {
    /// For the user, in the language of `tr`; for the log with an English one.
    fn explain(&self, tr: &Translator) -> String {
        match self {
            SendFailure::Connect(why) => tr.t_with("could not open a connection ({why})", &[("why", &why.explain(tr))]),
            // The receiver says nothing when it turns a sender away; it just hangs up.
            SendFailure::Transfer(NetError::Closed) => tr.t("the other computer closed the connection without taking the clip. Check that both use the same network password").into(),
            SendFailure::Transfer(e) => e.translated(tr),
        }
    }
}

/// This computer's end of the clip network.
pub struct Node {
    host: Arc<dyn Host>,
    tuning: Tuning,
    me: Weak<Node>,
    listening: Mutex<Option<Listening>>,
    listen: Mutex<Listen>,
    budget: Arc<Budget>,
    /// Which of the receive passwords worked last (Ditto: `m_lLastGoodIndexForNextworkPassword`).
    last_good_password: AtomicUsize,
    throttle: Mutex<Throttle>,
    echoes: Mutex<Vec<(Echo, Instant)>>,
    auto_queue: SyncSender<i64>,
    /// "Send All Copies" friends that could not be reached, and how many times in a row.
    /// Only the first failure is shown (Ditto: `bShownFirstError`).
    unreachable: Mutex<Vec<(String, u32)>>,
    manual_sends: AtomicUsize,
    clips_sent: AtomicU64,
    clips_received: AtomicU64,
    /// Which clips of copied files were sent to whom.
    sent: Mutex<SentClips>,
    /// Connections that are being sent files.
    serving: AtomicUsize,
    /// The folders of the files that were fetched last.
    last_fetched: Mutex<Vec<(PathBuf, Instant)>>,
}

impl Node {
    pub fn new(host: Arc<dyn Host>, tuning: Tuning) -> Arc<Node> {
        let (auto_queue, waiting) = mpsc::sync_channel(AUTO_SEND_QUEUE);
        let sent = SentClips::load(host.data_dir().map(|dir| dir.join(sent::FILE)));
        let node = Arc::new_cyclic(|me| Node {
            host,
            budget: Budget::new(tuning.receive_budget),
            tuning,
            me: me.clone(),
            listening: Mutex::new(None),
            listen: Mutex::new(Listen::Off),
            last_good_password: AtomicUsize::new(0),
            throttle: Mutex::new(Throttle::default()),
            echoes: Mutex::new(Vec::new()),
            auto_queue,
            unreachable: Mutex::new(Vec::new()),
            manual_sends: AtomicUsize::new(0),
            clips_sent: AtomicU64::new(0),
            clips_received: AtomicU64::new(0),
            sent: Mutex::new(sent),
            serving: AtomicUsize::new(0),
            last_fetched: Mutex::new(Vec::new()),
        });
        let me = Arc::downgrade(&node);
        let spawned = std::thread::Builder::new().name("net-send-all".into()).spawn(move || send_all_loop(&me, &waiting));
        if let Err(e) = spawned {
            log::error!("\"Send All Copies\" is unavailable: {e}");
        }
        node
    }

    /// For what the user is told (a [`Notice`], the status on the Friends page, a refusal): the
    /// language of the interface. The log (`trace`) and the details of a failure stay English.
    fn translator(&self) -> Translator {
        Translator::new(&self.host.settings().language)
    }

    fn trace(&self, net: &NetworkSettings, message: impl FnOnce() -> String) {
        // "Log Send Receive Commands"
        if net.log_send_receive {
            log::info!("network: {}", message());
        } else if log::log_enabled!(log::Level::Debug) {
            log::debug!("network: {}", message());
        }
    }

    // ---- listening ----------------------------------------------------------------------------

    /// Start, stop or move the listener so that it matches the settings. Called at start-up
    /// and whenever the settings change. When it returns, a listener that had to go is gone.
    pub fn apply_settings(&self) {
        let net = self.host.settings().network;
        let (wanted, mut listen) = if !net.receive {
            (None, Listen::Off)
        } else if !net.has_password() {
            (None, Listen::NoPassword)
        } else {
            match net.bind_ip() {
                Ok(ip) => (Some(ListenConfig { ip, port: net.port }), Listen::Off),
                Err(e) => (None, Listen::BadAddress(e)),
            }
        };

        let mut listening = lock(&self.listening);
        let unchanged = match (listening.as_ref(), wanted) {
            (Some(current), Some(wanted)) => current.config == wanted && current.thread.as_ref().is_some_and(|t| !t.is_finished()),
            (None, None) => true,
            _ => false,
        };
        if !unchanged {
            if let Some(old) = listening.take() {
                self.trace(&net, || format!("no longer listening on {}", old.local));
                old.stop();
            }
        }
        if let Some(wanted) = wanted {
            if listening.is_none() {
                match self.start_listening(wanted) {
                    Ok(started) => {
                        log::info!("receiving clips on {}", started.local);
                        *listening = Some(started);
                    }
                    Err(e) => {
                        log::warn!("cannot listen on port {}: {e}", wanted.port);
                        listen = Listen::Failed { port: wanted.port, error: e.to_string() };
                    }
                }
            }
            if let Some(current) = listening.as_ref() {
                listen = Listen::On(current.local);
            }
        }
        drop(listening);

        let changed = std::mem::replace(&mut *lock(&self.listen), listen.clone()) != listen;
        if changed {
            self.host.status_changed();
        }
    }

    fn start_listening(&self, config: ListenConfig) -> io::Result<Listening> {
        let listener = TcpListener::bind(SocketAddrV4::new(config.ip, config.port))?;
        listener.set_nonblocking(true)?;
        let local = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let connections = Arc::new(Connections::default());
        let (me, stopping, open, poll) = (self.me.clone(), Arc::clone(&stop), Arc::clone(&connections), self.tuning.accept_poll);
        let thread = std::thread::Builder::new().name("net-listen".into()).spawn(move || {
            // Looks for the order to stop between connections: std has no accept with a
            // time-out, and a listener that only stops when somebody connects keeps its port.
            while !stopping.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, peer)) => {
                        let Some(node) = me.upgrade() else { break };
                        node.accepted(stream, peer, &open);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(poll),
                    Err(e) => {
                        log::debug!("network: accept failed: {e}");
                        std::thread::sleep(poll);
                    }
                }
            }
        })?;
        Ok(Listening { config, local, stop, thread: Some(thread), connections })
    }

    fn accepted(self: &Arc<Self>, stream: TcpStream, peer: SocketAddr, connections: &Arc<Connections>) {
        let net = self.host.settings().network;
        if self.tuning.throttle && lock(&self.throttle).is_blocked(peer.ip(), Instant::now()) {
            self.trace(&net, || format!("{} has to wait before it may try again", peer.ip()));
            return;
        }
        let Some(slot) = connections.enter(&stream, self.tuning.max_connections) else {
            self.trace(&net, || format!("too many connections at once: {peer} is turned away"));
            return;
        };
        let node = Arc::clone(self);
        let spawned = std::thread::Builder::new().name("net-receive".into()).spawn(move || {
            node.serve(&stream, peer);
            drop(slot);
        });
        if let Err(e) = spawned {
            log::warn!("network: could not serve {peer}: {e}");
        }
    }

    /// One incoming connection, from the first byte to the clips in the history
    /// (Ditto: `ClientThread` / `CServer::RunThread`).
    fn serve(&self, stream: &TcpStream, peer: SocketAddr) {
        // A socket accepted from a non-blocking listener is itself non-blocking on some systems.
        if stream.set_nonblocking(false).is_err() {
            return;
        }
        let settings = self.host.settings();
        let net = &settings.network;
        if !net.receive || !net.has_password() {
            return;
        }
        self.trace(net, || format!("connection from {peer}"));
        let passwords = net.receive_passwords();
        let mut link = Link::new(stream, &self.tuning);
        let mut keeper = self.keeper(peer.ip(), &link.deadline);
        match session::receive_with(&mut link, &passwords, &self.last_good_password, &self.tuning.limits, &self.budget, &mut keeper, self.tuning.key_rounds) {
            Ok(received) => {
                // The sender is told nothing more: let it go before the clips are worked on.
                let _ = stream.shutdown(Shutdown::Both);
                lock(&self.throttle).succeeded(peer.ip());
                self.take_in(received, peer.ip(), &settings);
            }
            Err(e) => {
                if e.is_rejection() {
                    lock(&self.throttle).failed(peer.ip(), Instant::now());
                }
                self.trace(net, || format!("connection from {peer} ended: {e}"));
            }
        }
    }

    /// Save the clips of one connection (Ditto: `OnAddToDatabaseFromSocket` and
    /// `CMainFrmThread::OnSaveRemoteClips`). Nothing on this path sends anything.
    fn take_in(&self, received: Received, sender: IpAddr, settings: &Settings) {
        let net = &settings.network;
        let tr = Translator::new(&settings.language);
        let ip = sender.to_string();

        // Converting (a bitmap to PNG, say) happens before the history is locked.
        let mut ready = Vec::new();
        for clip in received.clips {
            let names: Vec<String> = clip.formats.iter().map(|(name, _)| name.clone()).collect();
            let mut incoming = wire_formats::from_wire(clip.formats);
            for problem in &incoming.problems {
                self.trace(net, || format!("from {ip}: {problem}"));
            }
            if let (false, IpAddr::V4(address)) = (incoming.files.is_empty(), sender) {
                // Where the files are is noted from the connection (Ditto: `AddRemoteCF_HDROPFormat`).
                let friend = self.named_at(net, address).unwrap_or_default();
                let computer = remote::shown(&clip.computer_name);
                incoming.content.set_remote_files(&RemoteFiles { computer, address, port: clip.respond_port, friend, files: incoming.files });
            }
            if incoming.content.is_empty() {
                self.trace(net, || format!("from {ip}: a clip without a format that can be used here ({})", names.join(", ")));
                continue;
            }
            let from = net.append_sender_to_description.then_some((clip.computer_name.as_str(), ip.as_str()));
            let description = wire_formats::received_description(&clip.description, &names, &incoming.content, from, settings.description_chars as usize);
            ready.push((incoming.content, description, clip.computer_name, clip.manual_send));
        }

        let mut saved = 0u64;
        let mut last_saved = false;
        if !ready.is_empty() {
            let mut store = self.host.store();
            for (content, description, _, _) in &ready {
                let opts = AddOptions {
                    duplicates: if settings.allow_duplicates { DuplicatePolicy::Allow } else { DuplicatePolicy::MoveToTop },
                    description_chars: settings.description_chars as usize,
                    description: Some(description.clone()),
                    // Not a copy made on this computer.
                    count_as_copy: false,
                    ..Default::default()
                };
                last_saved = match store.add_clip(content, &opts) {
                    Ok(_) => {
                        saved += 1;
                        true
                    }
                    Err(e) => {
                        log::warn!("could not save a clip from {ip}: {e}");
                        false
                    }
                };
            }
            if saved > 0 {
                crate::capture::apply_retention(&mut store, settings);
            }
        }
        if saved > 0 {
            self.clips_received.fetch_add(saved, Ordering::Relaxed);
            self.trace(net, || format!("saved {saved} clip(s) from {ip}"));
            self.host.clips_changed();
        }

        // As in Ditto, what the last clip of the connection says goes for the connection.
        if let Some((content, description, computer_name, manual_send)) = ready.last().filter(|_| last_saved) {
            if net.puts_on_clipboard(&ip, computer_name) && content.remote_files().is_some() {
                // Ditto puts a promise of the files on the clipboard and fetches them when somebody
                // takes it up. There is no such promise here, and nothing is fetched unasked.
                let name = remote::shown(computer_name);
                self.host.notify(Notice { text: tr.t_with("{name} has sent copied files. They are fetched when you paste the clip.", &[("name", &name)]), error: false });
            } else if net.puts_on_clipboard(&ip, computer_name) {
                self.remember_echo(content);
                match self.host.write_clipboard(content) {
                    Ok(()) => self.trace(net, || format!("put the clip from {ip} on the clipboard")),
                    Err(e) => self.host.notify(Notice { text: tr.t_with("A clip from {name} could not be put on the clipboard - {error}", &[("name", &computer_name), ("error", &e)]), error: true }),
                }
            }
            if *manual_send && net.show_received_message {
                // Ditto: a balloon saying "Received remote clip" and the description.
                let shown: String = description.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(225).collect();
                self.host.notify(Notice { text: tr.t_with("Received remote clip - {clip}", &[("clip", &shown)]), error: false });
            }
        }
    }

    fn remember_echo(&self, content: &ClipContent) {
        let echo = Echo::of(content);
        if !echo.is_recognisable() {
            return;
        }
        let now = Instant::now();
        let mut echoes = lock(&self.echoes);
        echoes.retain(|(_, at)| now.saturating_duration_since(*at) < self.tuning.echo_window);
        if echoes.len() >= 32 {
            echoes.remove(0);
        }
        echoes.push((echo, now));
    }

    fn is_echo(&self, content: &ClipContent) -> bool {
        let now = Instant::now();
        let mut echoes = lock(&self.echoes);
        echoes.retain(|(_, at)| now.saturating_duration_since(*at) < self.tuning.echo_window);
        if echoes.is_empty() {
            return false;
        }
        let copied = Echo::of(content);
        echoes.iter().any(|(echo, _)| *echo == copied)
    }

    // ---- sending ------------------------------------------------------------------------------

    /// A copy was saved to the history (the clipboard watcher, or "Save Current Clipboard"):
    /// queue it for the friends that get every copy (Ditto: `FireSendToClient`). Returns at
    /// once, saying whether it was queued; the sending happens on a thread of its own.
    pub fn clip_captured(&self, id: i64) -> bool {
        let net = self.host.settings().network;
        if net.send_all_friends().next().is_none() || !net.has_password() {
            return false;
        }
        let content = self.host.store().content(id);
        match content {
            Ok(content) if self.is_echo(&content) => {
                self.trace(&net, || format!("clip {id} came from a friend and is not sent on"));
                return false;
            }
            Ok(_) => {}
            Err(_) => return false,
        }
        match self.auto_queue.try_send(id) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                log::warn!("network: too many copies are waiting to be sent, clip {id} is left out");
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    /// Send every waiting copy to every "Send All Copies" friend
    /// (Ditto: `CAutoSendToClientThread::SendToClient`).
    fn send_all(&self, ids: &[i64]) {
        let settings = self.host.settings();
        let net = &settings.network;
        let tr = Translator::new(&settings.language);
        if !net.has_password() {
            return;
        }
        let clips: Vec<Prepared> = ids.iter().filter_map(|&id| self.prepare(id)).filter(|clip| !clip.formats.is_empty()).collect();
        if clips.is_empty() {
            return;
        }
        // Friends that are no longer friends are forgotten.
        lock(&self.unreachable).retain(|(address, _)| net.send_all_friends().any(|f| f.address.trim() == address));
        for friend in net.send_all_friends() {
            let to = friend.address.trim();
            self.trace(net, || format!("sending {} clip(s) to {to}", clips.len()));
            match self.deliver(to, &clips, false, net) {
                Ok(count) => {
                    // "We were connected successfully show an error next time we can't connect"
                    lock(&self.unreachable).retain(|(address, _)| address != to);
                    self.clips_sent.fetch_add(count as u64, Ordering::Relaxed);
                }
                Err(failure @ SendFailure::Connect(_)) => {
                    let failures = {
                        let mut unreachable = lock(&self.unreachable);
                        match unreachable.iter_mut().find(|(address, _)| address == to) {
                            Some((_, failures)) => {
                                *failures = failures.saturating_add(1);
                                *failures
                            }
                            None => {
                                unreachable.push((to.to_string(), 1));
                                1
                            }
                        }
                    };
                    self.trace(net, || format!("no connection to {to}, {failures} time(s) in a row: {}", failure.explain(&Translator::new("en"))));
                    if failures == 1 {
                        self.host.notify(Notice { text: tr.t_with("Error opening connection to {to} - {error}", &[("to", &to), ("error", &failure.explain(&tr))]), error: true });
                    }
                }
                Err(failure) => {
                    self.host.notify(Notice { text: tr.t_with("Error sending clip to {to} - {error}", &[("to", &to), ("error", &failure.explain(&tr))]), error: true });
                }
            }
        }
    }

    /// "Send To": send these clips to one computer, off the calling thread. Refused straight
    /// away when it cannot work; otherwise the outcome arrives as a [`Notice`].
    pub fn send_to(&self, ids: Vec<i64>, address: &str) -> Result<(), String> {
        let net = self.host.settings().network;
        let tr = self.translator();
        if ids.is_empty() {
            return Err(tr.t("No clip is selected.").into());
        }
        if !net.has_password() {
            return Err(tr.t(NO_PASSWORD).into());
        }
        parse_address(address, net.port).map_err(|why| why.translated(&tr))?;
        let Some(node) = self.me.upgrade() else { return Err(tr.t("Ditto-RS is closing.").into()) };
        if self.manual_sends.fetch_add(1, Ordering::SeqCst) >= MAX_MANUAL_SENDS {
            self.manual_sends.fetch_sub(1, Ordering::SeqCst);
            return Err(tr.t("Earlier clips are still being sent. Try again in a moment.").into());
        }
        let to = address.trim().to_string();
        let spawned = std::thread::Builder::new().name("net-send".into()).spawn(move || {
            node.send_now(&ids, &to);
            node.manual_sends.fetch_sub(1, Ordering::SeqCst);
        });
        if let Err(e) = spawned {
            self.manual_sends.fetch_sub(1, Ordering::SeqCst);
            return Err(tr.t_with("Could not start sending: {error}", &[("error", &e)]));
        }
        Ok(())
    }

    /// Ditto: `CQPasteWnd::SendToFriendbyPos` and `SendToFriend`.
    fn send_now(&self, ids: &[i64], to: &str) {
        let net = self.host.settings().network;
        let tr = self.translator();
        let prepared: Vec<Prepared> = ids.iter().filter_map(|&id| self.prepare(id)).collect();
        let left_out = prepared.iter().find_map(|clip| clip.left_out.as_ref()).map(|why| why.translated(&tr));
        let clips: Vec<Prepared> = prepared.into_iter().filter(|clip| !clip.formats.is_empty()).collect();
        if clips.is_empty() {
            let text = left_out.unwrap_or_else(|| tr.t("The clip is no longer in the history.").into());
            self.host.notify(Notice { text, error: true });
            return;
        }
        self.trace(&net, || format!("sending {} clip(s) to {to}", clips.len()));
        match self.deliver(to, &clips, true, &net) {
            Ok(count) => {
                self.clips_sent.fetch_add(count as u64, Ordering::Relaxed);
                let mut text = tr.tn("Sent to {to}", "Sent {count} clips to {to}", count as u64, &[("to", &to)]);
                if let Some(why) = left_out {
                    text.push_str(" - ");
                    text.push_str(&why);
                }
                self.host.notify(Notice { text, error: false });
            }
            // Ditto: "Error Sending data to ..."
            Err(failure) => self.host.notify(Notice { text: tr.t_with("Error sending data to {to} - {error}", &[("to", &to), ("error", &failure.explain(&tr))]), error: true }),
        }
    }

    fn prepare(&self, id: i64) -> Option<Prepared> {
        let (description, content) = {
            let store = self.host.store();
            (store.summary(id).ok()?.description, store.content(id).ok()?)
        };
        let outgoing = wire_formats::to_wire(&content);
        let left_out = self.files_stay_here(&content, outgoing.files_left_out);
        let (mut formats, mut files) = (outgoing.formats, content.files());
        if left_out.is_some() {
            formats.retain(|(name, _)| name != wire_formats::CF_HDROP);
            files.clear();
        }
        let description = files::outgoing_description(description, &files);
        Some(Prepared { id, description, formats, files, left_out })
    }

    /// One connection to one computer: every clip, then goodbye (Ditto: `CClient`).
    fn deliver(&self, to: &str, clips: &[Prepared], manual_send: bool, net: &NetworkSettings) -> Result<usize, SendFailure> {
        let (host, port) = parse_address(to, net.port).map_err(|why| SendFailure::Connect(Trouble::Said(why)))?;
        let stream = self.connect(&host, port).map_err(SendFailure::Connect)?;
        let identity = Identity {
            computer_name: wire::computer_name(&self.host.host_name()),
            // The address this computer has on the way to that one.
            ip: stream.local_addr().map(|a| a.ip().to_string()).unwrap_or_default(),
            respond_port: wire::respond_port(self.own_port(net), port),
        };
        let peer = stream.peer_addr().map(|a| a.ip());
        let mut link = Link::new(&stream, &self.tuning);
        let mut sender = Sender::new(&mut link, &net.password, identity).map_err(SendFailure::Transfer)?.key_rounds(self.tuning.key_rounds);
        let mut count = 0;
        for clip in clips {
            sender.send_clip(&OutgoingClip { description: &clip.description, manual_send, formats: &clip.formats }).map_err(SendFailure::Transfer)?;
            count += 1;
        }
        // Before the goodbye: from then on the clips are theirs, and they may come and ask.
        if let Ok(peer) = peer {
            self.remember_sent(to, peer, clips, net);
        }
        sender.finish().map_err(SendFailure::Transfer)?;
        self.wait_for_goodbye(&stream).map_err(SendFailure::Transfer)?;
        Ok(count)
    }

    /// The port other computers reach this one on.
    fn own_port(&self, net: &NetworkSettings) -> u16 {
        match *lock(&self.listen) {
            Listen::On(local) => local.port(),
            _ => net.port,
        }
    }

    /// Ditto connects over IPv4 only: an address is used as it is, a name is looked up
    /// (`CClient::OpenConnection`).
    fn connect(&self, host: &str, port: u16) -> Result<TcpStream, Trouble> {
        let addresses: Vec<SocketAddr> = match host.parse::<Ipv4Addr>() {
            Ok(ip) => vec![SocketAddr::from((ip, port))],
            Err(_) => (host, port).to_socket_addrs().map_err(|e| Trouble::Said(Message::new(mark("{host} was not found: {error}")).with("host", host).with("error", e)))?.filter(SocketAddr::is_ipv4).take(MAX_ADDRESSES_TRIED).collect(),
        };
        let mut last_error = Trouble::Said(Message::new(mark("{host} has no IPv4 address")).with("host", host));
        for address in addresses {
            match TcpStream::connect_timeout(&address, self.tuning.connect_timeout) {
                Ok(stream) => return Ok(stream),
                Err(e) => last_error = Trouble::System(e.to_string()),
            }
        }
        Err(last_error)
    }

    /// The protocol has no answer from the receiver, so a sender cannot know that its clips
    /// were taken. But it can tell a receiver that read everything and then hung up from one
    /// that hung up without reading, which is what a receiver with another password does:
    /// then the connection is reset instead of closed. Ditto does not look; it reports success.
    fn wait_for_goodbye(&self, stream: &TcpStream) -> Result<(), NetError> {
        stream.shutdown(Shutdown::Write)?;
        let deadline = Instant::now() + self.tuning.goodbye_timeout;
        let mut buf = [0u8; 256];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            time_out_set(stream.set_read_timeout(Some(left)))?;
            let mut reader = stream;
            match reader.read(&mut buf) {
                Ok(0) => return Ok(()),
                Ok(_) => {}
                Err(e) => {
                    return match NetError::from(e) {
                        NetError::Closed => Err(NetError::Closed),
                        // It is taking its time; nothing says it did not take the clips.
                        _ => Ok(()),
                    };
                }
            }
        }
    }

    // ---- for the Friends page -------------------------------------------------------------------

    pub fn status(&self) -> NetworkStatus {
        let host_name = self.host.host_name();
        let listen = lock(&self.listen).clone();
        let tr = self.translator();
        let (status, problem) = match &listen {
            Listen::Off => (tr.t("Not receiving clips. This computer is not listening on the network.").to_string(), false),
            Listen::NoPassword => (tr.t("Not listening: enter a network password first.").to_string(), true),
            Listen::BadAddress(why) => (tr.t_with("Not listening: {why}", &[("why", &why.translated(&tr))]), true),
            Listen::Failed { port, error } => (tr.t_with("Cannot listen on port {port}: {error}", &[("port", &port), ("error", &error)]), true),
            Listen::On(local) if local.ip().is_unspecified() => (tr.t_with("Listening on port {port}", &[("port", &local.port())]), false),
            Listen::On(local) => (tr.t_with("Listening on port {port} at {address}", &[("port", &local.port()), ("address", &local.ip())]), false),
        };
        let port = match listen {
            Listen::On(local) => Some(local.port()),
            _ => None,
        };
        NetworkStatus {
            computer_name: wire::computer_name(&host_name),
            host_name,
            addresses: Vec::new(),
            listening: port.is_some(),
            port,
            status,
            problem,
            clips_sent: self.clips_sent.load(Ordering::Relaxed),
            clips_received: self.clips_received.load(Ordering::Relaxed),
            max_friends: MAX_FRIENDS,
            max_custom_friends: MAX_CUSTOM_FRIENDS,
            default_port: DEFAULT_PORT,
        }
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        if let Some(listening) = lock(&self.listening).take() {
            listening.stop();
        }
    }
}

/// The "Send All Copies" thread: everything that queued up while it was busy goes over one
/// connection per friend (Ditto: `CAutoSendToClientThread::OnSendToClient`).
fn send_all_loop(node: &Weak<Node>, waiting: &Receiver<i64>) {
    while let Ok(first) = waiting.recv() {
        let mut ids = vec![first];
        while let Ok(next) = waiting.try_recv() {
            ids.push(next);
        }
        let Some(node) = node.upgrade() else { return };
        node.send_all(&ids);
    }
}

// ---- the app's side ---------------------------------------------------------------------------

struct AppHost {
    app: AppHandle,
}

impl Host for AppHost {
    fn settings(&self) -> Settings {
        state(&self.app).settings()
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        self.app.state::<AppState>().inner().store()
    }

    fn write_clipboard(&self, content: &ClipContent) -> Result<(), String> {
        ditto_platform::clipboard::write(content).map_err(|e| e.to_string())
    }

    fn host_name(&self) -> String {
        ditto_platform::netinfo::host_name()
    }

    fn clips_changed(&self) {
        emit_clips_changed(&self.app);
        // A received picture is read in the background like a copied one.
        crate::image_text::wake(&self.app);
    }

    fn notify(&self, notice: Notice) {
        if notice.error {
            log::warn!("network: {}", notice.text);
        } else {
            log::info!("network: {}", notice.text);
        }
        let _ = self.app.emit(EVENT_NETWORK_MESSAGE, &notice);
    }

    fn status_changed(&self) {
        let _ = self.app.emit(EVENT_NETWORK_STATUS, ());
    }

    fn data_dir(&self) -> Option<PathBuf> {
        Some(state(&self.app).paths.data_dir.clone())
    }

    fn free_space(&self, folder: &Path) -> Option<u64> {
        ditto_platform::disk::free_space(folder)
    }
}

/// The node, as app state.
pub struct Network(Arc<Node>);

/// Start the network side: listen if the settings say so, and follow the settings and the
/// clipboard from now on. Does nothing visible with the default settings.
pub fn init(app: &AppHandle) {
    let node = Node::new(Arc::new(AppHost { app: app.clone() }), Tuning::default());
    app.manage(Network(Arc::clone(&node)));
    node.apply_settings();

    // Both events are emitted by the app for its windows. Their handlers run on whichever
    // thread emits, so neither waits for the network here.
    let on_settings = Arc::clone(&node);
    app.listen(EVENT_SETTINGS_CHANGED, move |_| {
        let node = Arc::clone(&on_settings);
        if let Err(e) = std::thread::Builder::new().name("net-settings".into()).spawn(move || node.apply_settings()) {
            log::warn!("network: could not apply the new settings: {e}");
        }
    });
    app.listen(EVENT_CLIP_CAPTURED, move |event| {
        if let Ok(id) = serde_json::from_str::<i64>(event.payload()) {
            node.clip_captured(id);
        }
    });
}

pub fn node(app: &AppHandle) -> Result<Arc<Node>, String> {
    app.try_state::<Network>().map(|n| Arc::clone(&n.0)).ok_or_else(|| crate::i18n::translator(app).t("The network side of Ditto-RS is not running.").to_string())
}

/// For the Friends page: this computer's name and addresses, and whether it is listening.
/// Async so that it stays off the main thread.
#[tauri::command(rename_all = "snake_case")]
pub async fn network_status(app: AppHandle) -> Result<NetworkStatus, String> {
    let mut status = node(&app)?.status();
    status.addresses = ditto_platform::netinfo::ipv4_addresses().iter().map(Ipv4Addr::to_string).collect();
    Ok(status)
}

/// "Send To": send clips to a friend, or to a name typed into "Prompt For Name". With
/// `remember`, the name is added to the "Send To" menu first, as in Ditto. Returns as soon
/// as the sending has started; how it went arrives as a `network-message` event.
#[tauri::command(rename_all = "snake_case")]
pub fn network_send(app: AppHandle, ids: Vec<i64>, to: String, description: Option<String>, remember: bool) -> Result<(), String> {
    let st = state(&app);
    let net = st.settings().network;
    if !net.has_password() {
        return Err(crate::i18n::translator(&app).t(NO_PASSWORD).into());
    }
    parse_address(&to, net.port).map_err(|why| why.translated(&crate::i18n::translator(&app)))?;
    if remember {
        st.update_settings(|s| {
            s.network.remember_custom_friend(&to, description.as_deref().unwrap_or_default());
        });
        let _ = app.emit(EVENT_SETTINGS_CHANGED, st.settings());
    }
    node(&app)?.send_to(ids, &to)
}

/// "Clear Custom Send List" in the "Send to Friend" dialog.
#[tauri::command(rename_all = "snake_case")]
pub fn network_clear_send_to_list(app: AppHandle) {
    let st = state(&app);
    st.update_settings(|s| s.network.custom_friends.clear());
    let _ = app.emit(EVENT_SETTINGS_CHANGED, st.settings());
}

#[cfg(test)]
mod tests;
