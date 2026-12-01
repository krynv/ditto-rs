//! Copied files over the network (Ditto: "Remote Files"). What travels is in
//! `ditto_core::net::files`; this is who may have what from whom.
//!
//! Like the rest of the network side, none of it works unless receiving is switched on and a
//! network password is set, and then only with the computers the user has named: the friends,
//! the names kept from "Prompt For Name", and for the files of one clip the computer it was sent
//! to from the prompt. A computer is told by the address its connection comes from or goes to,
//! never by what it calls itself.
//!
//! * A computer gets the files of a clip if this clip was sent to it and is still in the history
//!   ([`Node::may_have`]). What it asks for is compared with the clip's list, and that is all
//!   that ever happens with it. (Ditto opens whichever files a request names.) When the clip is
//!   deleted or the computer taken off the list, that ends also what is just being sent.
//! * A clip that arrives with a list of files is only a list. The files are fetched when the user
//!   pastes or copies the clip ([`Node::fetch_files`]), from the computer it came from.

use ditto_core::net::files::{self, Progress, Request};
use ditto_core::net::received::{self, Folder};
use ditto_core::net::remote::{self, MAX_FILES, RemoteFiles};
use ditto_core::net::sent::{SentClip, list_hash};

use super::*;

/// Names that are looked up to find out whose address this is, and how long that may take in
/// all: a name nobody answers to takes its time.
const MAX_LOOKUPS: usize = 32;
const LOOKUP_TIME: Duration = Duration::from_secs(20);

/// How often it is looked whether a transfer may go on, in either direction.
const LOOK_EVERY: Duration = Duration::from_millis(250);

/// How long the files that were fetched last are kept, instead of an hour.
const KEEP_LAST_FOR: Duration = Duration::from_secs(24 * 3600);

const NOT_RECEIVING: &str = mark("Copied files are only exchanged while receiving clips is switched on in Options - Friends.");

/// How far a fetch has got, in Ditto's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage<'a> {
    /// "Opening Connection to OFFICE-PC (192.168.1.23)"
    Connecting,
    /// "Requesting Files from OFFICE-PC (192.168.1.23)"
    Requesting,
    /// "Copying File 1 of 3"
    Copying(Progress<'a>),
}

/// Whoever waits for a fetch: the window that shows it, or a test.
pub trait Watch {
    fn stage(&self, stage: Stage<'_>);
    /// The connection: closing it ends a fetch that waits for the other computer.
    fn connected(&self, stream: &TcpStream);
    fn cancelled(&self) -> bool;
}

/// Why a fetch brought nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// The user knows.
    Cancelled,
    /// What to tell the user, in the language of the interface.
    Failed(String),
}

/// The files that a fetch brought.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// Where they are on this computer.
    pub files: Vec<String>,
    /// How many of the clip's files did not come: folders, and what is no longer there.
    pub missing: usize,
}

/// An address the user typed, without its port.
fn host_part(address: &str) -> Option<String> {
    parse_address(address, DEFAULT_PORT).ok().map(|(host, _)| host)
}

/// The names in `addresses`, each host once, and the first that is found to have the address
/// `ip`. An address written as numbers is compared; only a name has to be looked up.
fn find_by_ip<'a>(addresses: impl Iterator<Item = &'a str>, ip: Ipv4Addr, resolve: impl Fn(&str) -> Vec<Ipv4Addr>) -> Option<&'a str> {
    let started = Instant::now();
    let mut names: Vec<(&str, String)> = Vec::new();
    for address in addresses {
        let Some(host) = host_part(address) else { continue };
        match host.parse::<Ipv4Addr>() {
            Ok(number) if number == ip => return Some(address),
            Ok(_) => {}
            Err(_) if names.iter().any(|(_, known)| known.eq_ignore_ascii_case(&host)) => {}
            Err(_) => names.push((address, host)),
        }
    }
    names.iter().take(MAX_LOOKUPS).take_while(|_| started.elapsed() < LOOKUP_TIME).find(|(_, host)| resolve(host).contains(&ip)).map(|(address, _)| *address)
}

fn not_a_friend(remote: &RemoteFiles) -> Message {
    let text = mark("{name} ({address}) is not one of your friends. Add it in Options - Friends to copy files from it.");
    Message::new(text).with("name", &remote.computer).with("address", remote.address)
}

/// What a clip of files is called when it is sent: in Ditto's words, unless the user gave it a
/// title (its description is then not simply the list).
pub(super) fn outgoing_description(description: String, files: &[String]) -> String {
    if !files.is_empty() && files.join("\n").starts_with(&description) { remote::ditto_description(files) } else { description }
}

impl Node {
    /// Which of the computers the user has named is the one at `ip`, as the user typed it.
    pub(super) fn named_at(&self, net: &NetworkSettings, ip: Ipv4Addr) -> Option<String> {
        find_by_ip(net.named(), ip, |host| self.host.resolve(host)).map(str::to_string)
    }

    // ---- files of this computer ---------------------------------------------------------------

    /// Why the copied files of a clip are not sent along, if it has any and they are not.
    /// `left_out`: they do not fit into what is sent.
    pub(super) fn files_stay_here(&self, content: &ClipContent, left_out: bool) -> Option<Message> {
        let files = content.files();
        if content.remote_files().is_some() {
            return Some(Message::new(mark("These files are on another computer. They can only be sent from there.")));
        }
        if files.is_empty() {
            return None;
        }
        if left_out {
            return Some(Message::new(mark("At most {count} copied files can be sent at once.")).with("count", MAX_FILES));
        }
        // The other computer comes and asks for them.
        if !matches!(*lock(&self.listen), Listen::On(_)) {
            return Some(Message::new(NOT_RECEIVING));
        }
        if !files.iter().any(|file| files::sendable_size(file).is_some()) {
            return Some(Message::new(mark("Folders and files that are no longer there cannot be sent.")));
        }
        None
    }

    /// Clips of copied files are about to be handed to `to`, which is at `address`: from now on it
    /// may have the files of these clips.
    pub(super) fn remember_sent(&self, to: &str, address: IpAddr, clips: &[Prepared], net: &NetworkSettings) {
        let IpAddr::V4(address) = address else { return };
        let once = !net.names(to);
        let mut sent = lock(&self.sent);
        for clip in clips.iter().filter(|clip| !clip.files.is_empty()) {
            sent.add(SentClip { clip: clip.id, list: list_hash(&clip.files), to: to.trim().to_string(), address, once });
        }
        // What cannot be had any more need not be remembered.
        let store = self.host.store();
        sent.retain(|sent| (sent.once || net.names(&sent.to)) && store.summary(sent.clip).is_ok());
    }

    /// Whether the computer at `peer` may have the files with this list: they are, all of them and
    /// no others, the files of a clip that was sent to it and that is still in the history, and
    /// the computer is still one the user has named. Returns what says so.
    pub(super) fn may_have(&self, peer: Ipv4Addr, requested: &[String], net: &NetworkSettings) -> Result<Vec<SentClip>, &'static str> {
        if !net.receive || !net.has_password() {
            return Err("receiving is off");
        }
        let list = list_hash(requested);
        let mut sent: Vec<SentClip> = lock(&self.sent).clips().iter().filter(|sent| sent.list == list).cloned().collect();
        if sent.is_empty() {
            return Err("no clip with these files was sent to anybody");
        }
        sent.retain(|sent| sent.once || net.names(&sent.to));
        if sent.is_empty() {
            return Err("the computer they were sent to has been taken off the list");
        }
        // Where it was when the clip was sent, or where its name leads now.
        let to_it: Vec<SentClip> = sent.iter().filter(|sent| sent.address == peer).cloned().collect();
        let to_it = if to_it.is_empty() {
            let found = find_by_ip(sent.iter().map(|sent| sent.to.as_str()), peer, |host| self.host.resolve(host)).and_then(host_part);
            sent.retain(|sent| found.is_some() && host_part(&sent.to) == found);
            sent
        } else {
            to_it
        };
        if to_it.is_empty() {
            return Err("they were sent to another computer");
        }
        self.still_may(&to_it, requested, net).map(|()| to_it)
    }

    /// Whether what [`Node::may_have`] found still goes.
    fn still_may(&self, sent: &[SentClip], requested: &[String], net: &NetworkSettings) -> Result<(), &'static str> {
        if !net.receive || !net.has_password() {
            return Err("receiving is off");
        }
        let mut named = sent.iter().filter(|sent| sent.once || net.names(&sent.to)).peekable();
        if named.peek().is_none() {
            return Err("the computer they were sent to has been taken off the list");
        }
        let store = self.host.store();
        if named.any(|sent| store.content(sent.clip).is_ok_and(|content| content.files() == requested)) { Ok(()) } else { Err("the clip is no longer in the history") }
    }

    /// Who answers the requests that come over a connection.
    pub(super) fn keeper<'n>(&'n self, peer: IpAddr, deadline: &Rc<Cell<Instant>>) -> Keeper<'n> {
        Keeper { node: self, peer, deadline: Rc::clone(deadline), place: None, granted: None, looked: Instant::now() }
    }

    // ---- files of other computers ---------------------------------------------------------------

    /// What stands in the way of fetching files, in the user's language: the settings.
    pub fn fetch_refusal(&self) -> Option<String> {
        let net = self.host.settings().network;
        let tr = self.translator();
        if !net.has_password() {
            Some(tr.t(NO_PASSWORD).into())
        } else if !net.receive {
            Some(tr.t(NOT_RECEIVING).into())
        } else {
            None
        }
    }

    /// Which computer to ask for the files of a clip: the one the clip came from, if that is one
    /// the user has named. Returns how it is named, and the host and port to connect to.
    pub(super) fn whom_to_ask(&self, net: &NetworkSettings, remote: &RemoteFiles) -> Result<(String, String, u16), Message> {
        // Found out when the clip came, or now: the user may have added it since.
        let known = Some(remote.friend.clone()).filter(|friend| net.names(friend));
        let named = known.or_else(|| self.named_at(net, remote.address)).ok_or_else(|| not_a_friend(remote))?;
        // The port the clip came with, or the one in the friend's address, or our own (Ditto: our own).
        let (host, port) = parse_address(&named, net.port)?;
        let port = if remote.port == 0 { port } else { remote.port };
        if !net.request_files_using_ip {
            return Ok((named, host, port));
        }
        // "Request using IP Address": as long as that is still the address of the same computer.
        if find_by_ip(std::iter::once(named.as_str()), remote.address, |host| self.host.resolve(host)).is_none() {
            let text = mark("{name} is no longer at the address {address}. “Request using Host Name” in Options - Friends finds it by its name.");
            return Err(Message::new(text).with("name", &remote.computer).with("address", remote.address));
        }
        Ok((named, remote.address.to_string(), port))
    }

    /// Fetch the files of a clip that came from another computer (Ditto:
    /// `CClient::RequestCopiedFiles`). Takes as long as it takes: never on the main thread.
    pub fn fetch_files(&self, remote: &RemoteFiles, watch: &dyn Watch) -> Result<Fetched, FetchError> {
        let settings = self.host.settings();
        let net = &settings.network;
        let tr = Translator::new(&settings.language);
        if let Some(refusal) = self.fetch_refusal() {
            return Err(FetchError::Failed(refusal));
        }
        watch.stage(Stage::Connecting);
        let (named, host, port) = self.whom_to_ask(net, remote).map_err(|why| FetchError::Failed(why.translated(&tr)))?;
        if watch.cancelled() {
            return Err(FetchError::Cancelled);
        }
        self.trace(net, || format!("asking {host}:{port} for {} file(s) of a clip", remote.files.len()));
        let opened = self.connect(&host, port);
        if watch.cancelled() {
            return Err(FetchError::Cancelled);
        }
        let stream = opened.map_err(|why| {
            FetchError::Failed(tr.t_with("Error Opening Connection to {name} ({address}) - {error}", &[("name", &remote.computer), ("address", &remote.address), ("error", &why.explain(&tr))]))
        })?;
        watch.connected(&stream);
        // Cancelled before the connection was there to be closed.
        if watch.cancelled() {
            return Err(FetchError::Cancelled);
        }
        watch.stage(Stage::Requesting);
        let outcome = self.fetch_over(&stream, &named, net, remote, watch);
        let _ = stream.shutdown(Shutdown::Both);
        match outcome {
            Ok(fetched) => {
                self.trace(net, || format!("fetched {} file(s) from {host}:{port}, {} left out", fetched.files.len(), fetched.missing));
                Ok(fetched)
            }
            Err(_) if watch.cancelled() => Err(FetchError::Cancelled),
            // The settings have put an end to it.
            Err(NetError::Cancelled) => Err(FetchError::Failed(self.fetch_refusal().unwrap_or_else(|| not_a_friend(remote).translated(&tr)))),
            Err(e) => {
                log::warn!("network: fetching files from {host}:{port} failed: {e}");
                let why = match e {
                    NetError::Closed => tr.t("the other computer closed the connection. Check that both use the same network password").to_string(),
                    e => e.translated(&tr),
                };
                // Ditto: "Error receiving files.", followed by "MD5 Match Error." if that is it.
                Err(FetchError::Failed(tr.t_with("Error receiving files - {error}", &[("error", &why)])))
            }
        }
    }

    fn fetch_over(&self, stream: &TcpStream, named: &str, net: &NetworkSettings, remote: &RemoteFiles, watch: &dyn Watch) -> Result<Fetched, NetError> {
        let storage = |e: io::Error| NetError::Storage(e.to_string());
        let root = self.host.data_dir().ok_or_else(|| NetError::Storage("there is no data folder".into()))?.join(received::FOLDER);
        self.sweep_received(Some(received::KEEP_FOR));
        let mut folder = Folder::create(&root).map_err(storage)?;
        // From here on it is not to be cleared away.
        lock(&self.last_fetched).push((folder.path().to_path_buf(), Instant::now()));
        let passwords = net.receive_passwords();
        let request = Request { files: &remote.files, password: &net.password, passwords: &passwords, rounds: self.tuning.key_rounds, limits: &self.tuning.file_limits };
        let mut link = Link::new(stream, &self.tuning);
        link.deadline.set(Instant::now() + self.tuning.file_timeout);
        let mut asked = Instant::now();
        let mut allowed = true;
        let mut progress = |progress: &Progress<'_>| {
            // Switched off, the password or the friend taken away: that is the end of it.
            if asked.elapsed() >= LOOK_EVERY {
                asked = Instant::now();
                allowed = self.fetch_refusal().is_none() && self.host.settings().network.names(named);
            }
            watch.stage(Stage::Copying(*progress));
            allowed && !watch.cancelled()
        };
        let complete = files::fetch(&mut link, &request, &mut folder, &|| self.host.free_space(&root), &mut progress)?;
        // The paths go on the clipboard as text: one that is none cannot be used.
        let files: Vec<String> = folder.files().iter().filter_map(|path| path.to_str().map(str::to_string)).collect();
        if files.len() != complete {
            return Err(NetError::Storage(format!("{} cannot be put on the clipboard", root.display())));
        }
        folder.keep();
        Ok(Fetched { missing: remote.files.len().saturating_sub(files.len()), files })
    }

    /// Files are about to be fetched for another paste: those of the last one are no longer the
    /// ones that may still be on the clipboard.
    pub fn new_fetch(&self) {
        lock(&self.last_fetched).clear();
    }

    /// The fetched files are about to go on the clipboard.
    pub fn fetched_for_clipboard(&self, content: &ClipContent) {
        self.remember_echo(content);
    }

    /// Delete received files: those older than `older_than` but for the last that were fetched,
    /// which may still be on the clipboard and stay for a day, or all of them.
    pub fn sweep_received(&self, older_than: Option<Duration>) {
        let Some(root) = self.host.data_dir().map(|dir| dir.join(received::FOLDER)) else { return };
        let keep: Vec<PathBuf> = match older_than {
            Some(_) => lock(&self.last_fetched).iter().filter(|(_, at)| at.elapsed() < KEEP_LAST_FOR).map(|(path, _)| path.clone()).collect(),
            None => Vec::new(),
        };
        let removed = received::sweep(&root, older_than, &keep);
        if removed > 0 {
            log::info!("removed the files of {removed} earlier fetch(es)");
        }
    }
}

// ---- answering requests -----------------------------------------------------------------------------

/// One of the places for connections that are sent files; given back when dropped.
pub(super) struct Place<'n>(&'n AtomicUsize);

impl<'n> Place<'n> {
    fn take(taken: &'n AtomicUsize, max: usize) -> Option<Place<'n>> {
        // Taken first and looked at afterwards: what is too much is given back at once.
        let place = Place(taken);
        (taken.fetch_add(1, Ordering::SeqCst) < max).then_some(place)
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Answers the requests of one connection.
pub(super) struct Keeper<'n> {
    node: &'n Node,
    peer: IpAddr,
    /// When the connection ends at the latest. A transfer takes longer than a clip.
    deadline: Rc<Cell<Instant>>,
    place: Option<Place<'n>>,
    /// What is being sent, and what says that it may be.
    granted: Option<(Vec<String>, Vec<SentClip>)>,
    looked: Instant,
}

impl session::FileKeeper for Keeper<'_> {
    fn grant(&mut self, requested: &[String]) -> Vec<String> {
        let (node, peer) = (self.node, self.peer);
        let net = node.host.settings().network;
        let IpAddr::V4(address) = peer else { return Vec::new() };
        let granted = node.may_have(address, requested, &net).and_then(|sent| {
            self.place = Place::take(&node.serving, node.tuning.max_serving);
            if self.place.is_some() { Ok(sent) } else { Err("too many are being sent at once") }
        });
        match granted {
            Ok(sent) => {
                self.granted = Some((requested.to_vec(), sent));
                self.looked = Instant::now();
                self.deadline.set(Instant::now() + node.tuning.file_timeout);
                node.trace(&net, || format!("{peer} gets the {} file(s) of a clip", requested.len()));
                requested.to_vec()
            }
            Err(why) => {
                log::warn!("network: {peer} asked for copied files and gets none: {why}");
                Vec::new()
            }
        }
    }

    fn goes_on(&mut self) -> bool {
        // Not at every piece: this looks into the settings and the history.
        let Some((requested, sent)) = self.granted.as_ref().filter(|_| self.looked.elapsed() >= LOOK_EVERY) else { return true };
        self.looked = Instant::now();
        match self.node.still_may(sent, requested, &self.node.host.settings().network) {
            Ok(()) => true,
            Err(why) => {
                log::warn!("network: {} gets no more of the copied files it asked for: {why}", self.peer);
                false
            }
        }
    }

    fn sent(&mut self, sent: files::Sent) {
        (self.place, self.granted) = (None, None);
        // What comes now is a goodbye, which does not take an hour.
        self.deadline.set(self.deadline.get().min(Instant::now() + self.node.tuning.session_timeout));
        if sent.files > 0 {
            log::info!("network: sent {} copied file(s) of {} bytes to {}", sent.files, sent.bytes, self.peer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_is_found_by_its_address_and_not_by_what_it_says() {
        let ip = Ipv4Addr::new(192, 168, 1, 23);
        let names = |host: &str| match host {
            "office-pc" => vec![Ipv4Addr::new(10, 0, 0, 1), ip],
            "laptop" => vec![Ipv4Addr::new(192, 168, 1, 40)],
            "192.168.1.23" | "192.168.1.2" => panic!("an address is not looked up"),
            _ => Vec::new(),
        };
        let find = |list: &[&'static str]| find_by_ip(list.iter().copied(), ip, names);
        assert_eq!(find(&["laptop", "192.168.1.2", "office-pc:5000", "192.168.1.23"]), Some("192.168.1.23"), "a name is only looked up when no address fits");
        assert_eq!(find(&["laptop", "office-pc:5000"]), Some("office-pc:5000"));
        assert_eq!(find(&["192.168.1.23:5000"]), Some("192.168.1.23:5000"), "which port it listens on does not matter");
        for list in [&[][..], &["laptop"], &["192.168.1.2", "unknown"], &["", "two words", "::1", "192.168.1.23:port"]] {
            assert_eq!(find(list), None, "{list:?}");
        }
    }

    #[test]
    fn looking_names_up_is_limited() {
        let ip = Ipv4Addr::new(192, 168, 1, 23);
        let all: Vec<String> = (0..114).map(|n| format!("pc-{n}")).collect();
        let asked = Cell::new(0);
        assert_eq!(find_by_ip(all.iter().map(String::as_str), ip, |_| { asked.set(asked.get() + 1); Vec::new() }), None);
        assert_eq!(asked.get(), MAX_LOOKUPS);
        // The same computer under several ports, or in other letters, is asked for once.
        asked.set(0);
        assert_eq!(find_by_ip(["pc", "PC", "pc:1", "pc:2"].into_iter(), ip, |_| { asked.set(asked.get() + 1); Vec::new() }), None);
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn a_clip_of_files_is_described_in_dittos_words_unless_it_has_a_title() {
        let files = vec!["/Users/alex/report.pdf".to_string(), "/Users/alex/b.txt".to_string()];
        let dittos = "Copied Files - report.pdf - /Users/alex/report.pdf\nb.txt - /Users/alex/b.txt\n";
        assert_eq!(outgoing_description("/Users/alex/report.pdf\n/Users/alex/b.txt".into(), &files), dittos);
        assert_eq!(outgoing_description("/Users/alex/rep".into(), &files), dittos, "a list that was cut short");
        assert_eq!(outgoing_description("The quarterly report".into(), &files), "The quarterly report");
        assert_eq!(outgoing_description("report.pdf".into(), &files), "report.pdf");
        // A clip of something else keeps what it has, also nothing.
        for description in ["", "Hello"] {
            assert_eq!(outgoing_description(description.into(), &[]), description);
        }
    }

    #[test]
    fn places_are_given_back() {
        let taken = AtomicUsize::new(0);
        let first = Place::take(&taken, 2);
        let second = Place::take(&taken, 2);
        assert!(first.is_some() && second.is_some() && Place::take(&taken, 2).is_none());
        drop(first);
        assert!(Place::take(&taken, 2).is_some());
        drop(second);
        assert_eq!(taken.load(Ordering::SeqCst), 0);
        assert!(Place::take(&taken, 0).is_none());
    }
}
