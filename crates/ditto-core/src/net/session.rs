//! One connection, from either end (Ditto: `CClient` in Client.cpp, `CServer` in Server.cpp).
//!
//! Both ends work on anything that reads and writes bytes, so the whole conversation can be
//! tested in memory. Time-outs and the limit on connections belong to the socket and are the
//! app's business; everything a peer can make this code count or allocate is limited here
//! ([`Limits`], [`Budget`]).

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::NetError;
use super::crypto::{self, Seeds};
use super::files;
use super::remote::{self, CF_HDROP};
use super::wire::{ENCRYPTED_SEND_INFO_LEN, SendInfo, SendType};

/// One clipboard format under Ditto's name for it, with the bytes Ditto keeps for it.
pub type WireFormat = (String, Vec<u8>);

// ---- sending ----------------------------------------------------------------------------

/// What the sender says about itself in every `START`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// At most 15 bytes; see [`wire::computer_name`](super::wire::computer_name).
    pub computer_name: String,
    /// The sender's own address as text (Ditto receivers show the address they see instead,
    /// unless told otherwise).
    pub ip: String,
    /// See [`wire::respond_port`](super::wire::respond_port).
    pub respond_port: u16,
}

/// A clip on its way out.
#[derive(Debug, Clone, Copy)]
pub struct OutgoingClip<'a> {
    pub description: &'a str,
    /// Sent by hand ("Send To") and not by "send all copies".
    pub manual_send: bool,
    pub formats: &'a [WireFormat],
}

type SeedSource = Box<dyn FnMut() -> Result<Seeds, NetError> + Send>;

/// The sending end of a connection.
pub struct Sender<W: Write> {
    stream: W,
    password: String,
    identity: Identity,
    rounds: u32,
    seeds: SeedSource,
}

impl<W: Write> Sender<W> {
    /// Nothing is written yet. An empty password is refused: there is no default one.
    pub fn new(stream: W, password: &str, identity: Identity) -> Result<Sender<W>, NetError> {
        if password.is_empty() {
            return Err(NetError::NoPassword);
        }
        Ok(Sender { stream, password: password.to_string(), identity, rounds: crypto::STD_KEY_ROUNDS, seeds: Box::new(Seeds::random) })
    }

    /// Use another number of key rounds than Ditto's 100,000 (tests: fewer rounds are quicker).
    pub fn key_rounds(mut self, rounds: u32) -> Sender<W> {
        self.rounds = rounds;
        self
    }

    /// Take the random part of each message from `source` (tests: to repeat a known exchange).
    pub fn seeds_from(mut self, source: impl FnMut() -> Result<Seeds, NetError> + Send + 'static) -> Sender<W> {
        self.seeds = Box::new(source);
        self
    }

    fn encrypt(&mut self, plain: &[u8]) -> Result<Vec<u8>, NetError> {
        let seeds = (self.seeds)()?;
        crypto::encrypt_with(plain, &self.password, self.rounds, &seeds)
    }

    /// `CSendSocket::SendCSendData`.
    fn write_info(&mut self, info: &SendInfo) -> Result<(), NetError> {
        let message = self.encrypt(&info.encode())?;
        self.stream.write_all(&message)?;
        Ok(())
    }

    /// Send one clip (`CClient::SendItem`). Returns how many formats went out: formats
    /// without data are left out, as Ditto leaves them out.
    pub fn send_clip(&mut self, clip: &OutgoingClip<'_>) -> Result<usize, NetError> {
        let mut start = SendInfo::new(SendType::Start);
        start.manual_send = clip.manual_send;
        start.respond_port = self.identity.respond_port;
        start.computer_name = self.identity.computer_name.clone();
        start.ip = self.identity.ip.clone();
        start.description = clip.description.to_string();
        self.write_info(&start)?;

        let mut sent = 0;
        for (name, data) in clip.formats {
            if data.is_empty() {
                continue;
            }
            // `CClient::SendClipFormat`: the data is encrypted first, its size announced, then sent.
            let encrypted = self.encrypt(data)?;
            let mut info = SendInfo::new(SendType::DataStart);
            info.parameter1 = encrypted.len() as i32;
            info.description = name.clone();
            self.write_info(&info)?;
            self.stream.write_all(&encrypted)?;
            info.kind = SendType::DataEnd;
            self.write_info(&info)?;
            sent += 1;
        }

        start.kind = SendType::End;
        self.write_info(&start)?;
        Ok(sent)
    }

    /// Say goodbye (`CClient::CloseConnection`): only now does the receiver keep the clips.
    pub fn finish(mut self) -> Result<W, NetError> {
        self.write_info(&SendInfo::new(SendType::Exit))?;
        self.stream.flush()?;
        Ok(self.stream)
    }
}

// ---- receiving --------------------------------------------------------------------------

/// What one connection may make the receiver do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// The largest encrypted format accepted (`m_lParameter1` of a `DATA_START`).
    pub max_format_bytes: usize,
    /// The most data kept from one connection, all its clips together.
    pub max_session_bytes: usize,
    pub max_formats_per_clip: usize,
    pub max_clips: usize,
    /// Every record costs a key derivation, so their number is limited too.
    pub max_records: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            // An uncompressed 8K screenshot is 133 MB.
            max_format_bytes: 256 << 20,
            max_session_bytes: 512 << 20,
            max_formats_per_clip: 32,
            max_clips: 256,
            max_records: 20_000,
        }
    }
}

/// Memory that all connections of a listener share for the clips they are receiving.
#[derive(Debug)]
pub struct Budget {
    limit: usize,
    used: AtomicUsize,
}

impl Budget {
    pub fn new(limit: usize) -> Arc<Budget> {
        Arc::new(Budget { limit, used: AtomicUsize::new(0) })
    }

    pub fn used(&self) -> usize {
        self.used.load(Ordering::Relaxed)
    }
}

/// A connection's share of a [`Budget`]; given back when dropped.
#[derive(Debug)]
pub struct Hold {
    budget: Arc<Budget>,
    bytes: usize,
}

impl Hold {
    fn new(budget: &Arc<Budget>) -> Hold {
        Hold { budget: Arc::clone(budget), bytes: 0 }
    }

    /// Change this share to `bytes`. Growing fails when the budget is used up.
    fn set(&mut self, bytes: usize) -> bool {
        if bytes <= self.bytes {
            self.budget.used.fetch_sub(self.bytes - bytes, Ordering::Relaxed);
            self.bytes = bytes;
            return true;
        }
        let more = bytes - self.bytes;
        let mut used = self.budget.used.load(Ordering::Relaxed);
        loop {
            let Some(total) = used.checked_add(more).filter(|total| *total <= self.budget.limit) else { return false };
            match self.budget.used.compare_exchange_weak(used, total, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => break,
                Err(now) => used = now,
            }
        }
        self.bytes = bytes;
        true
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.budget.used.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

/// A clip as it arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedClip {
    pub description: String,
    pub computer_name: String,
    /// The address the sender gave for itself. Not to be trusted more than the rest.
    pub claimed_ip: String,
    pub manual_send: bool,
    pub respond_port: u16,
    pub formats: Vec<WireFormat>,
}

impl ReceivedClip {
    fn bytes(&self) -> usize {
        self.formats.iter().map(|(_, data)| data.len()).sum()
    }
}

/// Everything a connection delivered. Holds its share of the memory budget until dropped.
#[derive(Debug)]
pub struct Received {
    pub clips: Vec<ReceivedClip>,
    /// The sender asked for the files of a file clip (`REQUEST_FILES`).
    pub files_requested: bool,
    _hold: Hold,
}

/// How often one connection may ask for files (Ditto's client asks once).
const MAX_FILE_REQUESTS: usize = 8;

/// Who decides which files of this computer another one may have.
pub trait FileKeeper {
    /// The other computer asks for the files of a clip with this list (`REQUEST_FILES`). Returns
    /// the files it gets: all of them, some of them, or none. They are read and sent next.
    fn grant(&mut self, requested: &[String]) -> Vec<String>;
    /// Asked again and again while they are sent: whether that may go on. If not, the connection
    /// ends there.
    fn goes_on(&mut self) -> bool {
        true
    }
    /// What was sent.
    fn sent(&mut self, _sent: files::Sent) {}
}

/// Nobody gets any file.
pub struct NoFiles;

impl FileKeeper for NoFiles {
    fn grant(&mut self, _requested: &[String]) -> Vec<String> {
        Vec::new()
    }
}

struct Reception<'a, S: Read + Write> {
    stream: &'a mut S,
    passwords: &'a [String],
    last_good: &'a AtomicUsize,
    limits: &'a Limits,
    hold: Hold,
    clips: Vec<ReceivedClip>,
    /// `CServer::m_pClip`: started, not yet ended.
    current: Option<ReceivedClip>,
    /// `CServer::m_cf`: received, not yet added to the clip.
    pending: Option<WireFormat>,
    file_requests: usize,
    keeper: &'a mut dyn FileKeeper,
    /// Key rounds of what is answered.
    rounds: u32,
}

impl<S: Read + Write> Reception<'_, S> {
    /// The passwords in the order to try them: the one that worked last, then the others
    /// (`CRecieveSocket::ReceiveEncryptedData`).
    fn decrypt(&self, message: &[u8]) -> Result<Vec<u8>, NetError> {
        let first = self.last_good.load(Ordering::Relaxed);
        let order: Vec<usize> = (first < self.passwords.len()).then_some(first).into_iter().chain((0..self.passwords.len()).filter(|i| *i != first)).collect();
        let (plain, position) = crypto::decrypt_any(message, order.iter().map(|&i| self.passwords[i].as_str()))?;
        self.last_good.store(order[position], Ordering::Relaxed);
        Ok(plain)
    }

    /// `CRecieveSocket::RecieveCSendInfo`.
    fn read_info(&mut self) -> Result<SendInfo, NetError> {
        let mut message = [0u8; ENCRYPTED_SEND_INFO_LEN];
        self.stream.read_exact(&mut message)?;
        SendInfo::decode(&self.decrypt(&message)?)
    }

    fn kept_bytes(&self) -> usize {
        self.clips.iter().map(ReceivedClip::bytes).sum::<usize>()
            + self.current.as_ref().map_or(0, ReceivedClip::bytes)
            + self.pending.as_ref().map_or(0, |(_, data)| data.len())
    }

    /// `CServer::OnDataStart`: read and decrypt the data of one format.
    fn data_start(&mut self, info: &SendInfo) -> Result<(), NetError> {
        // Whatever was pending and never ended is gone, as in Ditto.
        self.pending = None;
        let size = info.parameter1;
        if size < 0 || size as usize > self.limits.max_format_bytes {
            // The stream cannot be followed past data of unknown or unacceptable size.
            return Err(NetError::TooLarge { what: "a clipboard format", size: size as u32 as u64, limit: self.limits.max_format_bytes as u64 });
        }
        let size = size as usize;
        if self.current.as_ref().is_some_and(|clip| clip.formats.len() >= self.limits.max_formats_per_clip) {
            return Err(NetError::Protocol(format!("a clip with more than {} formats", self.limits.max_formats_per_clip)));
        }
        // Room for the encrypted data and for what it decrypts to.
        let kept = self.kept_bytes();
        if !self.hold.set(kept.saturating_add(size.saturating_mul(2))) {
            return Err(NetError::Busy);
        }
        // Grows as the data arrives: a sender cannot make this allocate what it does not send.
        let mut encrypted = Vec::new();
        (&mut *self.stream).take(size as u64).read_to_end(&mut encrypted)?;
        if encrypted.len() != size {
            return Err(NetError::Closed);
        }
        // Data that cannot be decrypted is skipped and the connection goes on (Ditto does the
        // same): the stream is still in step, because the size was known.
        let plain = self.decrypt(&encrypted).ok().filter(|plain| !plain.is_empty());
        drop(encrypted);
        if let Some(plain) = plain {
            if kept + plain.len() > self.limits.max_session_bytes {
                return Err(NetError::TooLarge { what: "the clips of one connection", size: (kept + plain.len()) as u64, limit: self.limits.max_session_bytes as u64 });
            }
            self.pending = Some((info.description.clone(), plain));
        }
        let kept = self.kept_bytes();
        self.hold.set(kept);
        Ok(())
    }

    fn run(mut self) -> Result<Received, NetError> {
        // `CServer::RunThread`
        for _ in 0..self.limits.max_records {
            let info = self.read_info()?;
            match info.kind {
                // `OnStart`: a clip that was started and never ended is dropped.
                SendType::Start => {
                    self.pending = None;
                    self.current = Some(ReceivedClip {
                        description: info.description,
                        computer_name: info.computer_name,
                        claimed_ip: info.ip,
                        manual_send: info.manual_send,
                        respond_port: info.respond_port,
                        formats: Vec::new(),
                    });
                }
                SendType::DataStart => self.data_start(&info)?,
                // `OnDataEnd`: "if(m_pClip && m_cf.m_hgData)"
                SendType::DataEnd => {
                    if let (Some(clip), Some(format)) = (self.current.as_mut(), self.pending.take()) {
                        clip.formats.push(format);
                    }
                }
                // `OnEnd`
                SendType::End => {
                    self.pending = None;
                    if let Some(clip) = self.current.take() {
                        if self.clips.len() >= self.limits.max_clips {
                            return Err(NetError::Protocol(format!("more than {} clips over one connection", self.limits.max_clips)));
                        }
                        self.clips.push(clip);
                    }
                }
                // `OnExit`: only now are the clips handed over.
                SendType::Exit => {
                    let kept = self.clips.iter().map(ReceivedClip::bytes).sum();
                    self.hold.set(kept);
                    return Ok(Received { clips: self.clips, files_requested: self.file_requests > 0, _hold: self.hold });
                }
                // `OnRequestFiles`: Ditto now sends the files that the clip it was just given
                // lists, whichever they are, and forgets the clip. Here somebody is asked first;
                // what the peer lists is only ever compared, never opened.
                SendType::RequestFiles => {
                    self.file_requests += 1;
                    if self.file_requests > MAX_FILE_REQUESTS {
                        return Err(NetError::Protocol(format!("more than {MAX_FILE_REQUESTS} requests for files over one connection")));
                    }
                    let requested = self.requested_files();
                    self.clips.clear();
                    self.current = None;
                    self.pending = None;
                    let kept = self.kept_bytes();
                    self.hold.set(kept);
                    self.send_files(&requested, files::asks_for_encryption(&info))?;
                }
                // Ditto's server has no case for DATA: "unknown action type exiting".
                SendType::Data => return Err(NetError::Protocol("unknown action type 1".into())),
            }
        }
        Err(NetError::Protocol(format!("more than {} records over one connection", self.limits.max_records)))
    }

    /// The list of the first clip that has one (`CFileSend::GetCF_HDROP_Data`).
    fn requested_files(&self) -> Vec<String> {
        let hdrop = self.clips.iter().flat_map(|clip| &clip.formats).find(|(name, _)| name == CF_HDROP);
        hdrop.and_then(|(_, data)| remote::from_hdrop(data)).unwrap_or_default()
    }

    /// `CFileSend::SendClientFiles`. Without any file to send, the answer is a lone `END`.
    fn send_files(&mut self, requested: &[String], encrypted: bool) -> Result<(), NetError> {
        // Ditto encrypts what it sends with its own password, whichever one the request used.
        let Some(password) = self.passwords.iter().find(|p| !p.is_empty()) else { return Ok(()) };
        let granted = if requested.is_empty() { Vec::new() } else { self.keeper.grant(requested) };
        let sent = files::send(self.stream, password, self.rounds, &granted, encrypted, &mut || self.keeper.goes_on())?;
        self.keeper.sent(sent);
        Ok(())
    }
}

/// Receive what one connection sends, until its `EXIT` (`CServer::RunThread`).
///
/// `passwords` are the network password and then the extra receive passwords; `last_good`
/// remembers between connections which one worked (Ditto does too). If the connection ends
/// in any other way than with `EXIT`, nothing is kept: that is an error.
pub fn receive<S: Read + Write>(
    stream: &mut S,
    passwords: &[String],
    last_good: &AtomicUsize,
    limits: &Limits,
    budget: &Arc<Budget>,
) -> Result<Received, NetError> {
    receive_with(stream, passwords, last_good, limits, budget, &mut NoFiles, crypto::STD_KEY_ROUNDS)
}

/// The same, with somebody to ask when the other computer wants the files of a clip. What is
/// sent to it is encrypted with the network password and this many key rounds.
pub fn receive_with<S: Read + Write>(
    stream: &mut S,
    passwords: &[String],
    last_good: &AtomicUsize,
    limits: &Limits,
    budget: &Arc<Budget>,
    keeper: &mut dyn FileKeeper,
    rounds: u32,
) -> Result<Received, NetError> {
    if passwords.iter().all(String::is_empty) {
        return Err(NetError::NoPassword);
    }
    let reception = Reception {
        stream,
        passwords,
        last_good,
        limits,
        hold: Hold::new(budget),
        clips: Vec::new(),
        current: None,
        pending: None,
        file_requests: 0,
        keeper,
        rounds,
    };
    reception.run()
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    const ROUNDS: u32 = 2;
    const PASSWORD: &str = "open sesame";

    /// A connection in memory: what the peer wrote is read, what is written is collected.
    struct Pipe {
        input: Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl Pipe {
        fn new(input: Vec<u8>) -> Pipe {
            Pipe { input: Cursor::new(input), output: Vec::new() }
        }
    }

    impl Read for Pipe {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buf)
        }
    }

    impl Write for Pipe {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.output.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn identity() -> Identity {
        Identity { computer_name: "MAC-MINI".into(), ip: "192.168.1.9".into(), respond_port: 0 }
    }

    fn sender(password: &str) -> Sender<Vec<u8>> {
        Sender::new(Vec::new(), password, identity()).unwrap().key_rounds(ROUNDS)
    }

    fn passwords(list: &[&str]) -> Vec<String> {
        list.iter().map(|p| p.to_string()).collect()
    }

    fn receive_all(bytes: Vec<u8>, pass: &[&str]) -> Result<Received, NetError> {
        receive(&mut Pipe::new(bytes), &passwords(pass), &AtomicUsize::new(0), &Limits::default(), &Budget::new(usize::MAX))
    }

    fn record(info: &SendInfo) -> Vec<u8> {
        crypto::encrypt(&info.encode(), PASSWORD, ROUNDS).unwrap()
    }

    fn start() -> Vec<u8> {
        record(&SendInfo { description: "a clip".into(), computer_name: "PC".into(), ..SendInfo::new(SendType::Start) })
    }

    fn format(name: &str, data: &[u8]) -> Vec<u8> {
        let encrypted = crypto::encrypt(data, PASSWORD, ROUNDS).unwrap();
        let mut info = SendInfo { description: name.into(), parameter1: encrypted.len() as i32, ..SendInfo::new(SendType::DataStart) };
        let mut out = record(&info);
        out.extend_from_slice(&encrypted);
        info.kind = SendType::DataEnd;
        out.extend_from_slice(&record(&info));
        out
    }

    fn mark(kind: SendType) -> Vec<u8> {
        record(&SendInfo::new(kind))
    }

    #[test]
    fn clips_cross_a_connection_unchanged() {
        let text: Vec<WireFormat> = vec![("CF_UNICODETEXT".into(), vec![b'h', 0, b'i', 0, 0, 0])];
        let rich: Vec<WireFormat> = vec![
            ("CF_UNICODETEXT".into(), vec![b'B', 0, 0, 0]),
            ("HTML Format".into(), b"<b>B</b>".to_vec()),
            ("Rich Text Format".into(), b"{\\rtf1 \\b B}".to_vec()),
        ];
        let image: Vec<WireFormat> = vec![("PNG".into(), (0..5000u32).map(|i| (i % 251) as u8).collect())];
        let mut s = sender(PASSWORD);
        assert_eq!(s.send_clip(&OutgoingClip { description: "hi", manual_send: true, formats: &text }).unwrap(), 1);
        assert_eq!(s.send_clip(&OutgoingClip { description: "B", manual_send: false, formats: &rich }).unwrap(), 3);
        assert_eq!(s.send_clip(&OutgoingClip { description: "Image 4 × 4", manual_send: false, formats: &image }).unwrap(), 1);
        let bytes = s.finish().unwrap();

        let got = receive_all(bytes, &[PASSWORD]).unwrap();
        assert!(!got.files_requested);
        assert_eq!(got.clips.len(), 3);
        assert_eq!(
            got.clips[0],
            ReceivedClip {
                description: "hi".into(),
                computer_name: "MAC-MINI".into(),
                claimed_ip: "192.168.1.9".into(),
                manual_send: true,
                respond_port: 0,
                formats: text
            }
        );
        assert_eq!(got.clips[1].formats, rich);
        assert!(!got.clips[1].manual_send);
        assert_eq!(got.clips[2].formats, image);
        assert_eq!(got.clips[2].description, "Image 4 × 4");
    }

    #[test]
    fn the_stream_has_the_shape_ditto_expects() {
        let formats: Vec<WireFormat> = vec![("CF_UNICODETEXT".into(), vec![1; 20]), ("Empty".into(), Vec::new()), ("PNG".into(), vec![2; 100])];
        let mut s = sender(PASSWORD);
        assert_eq!(s.send_clip(&OutgoingClip { description: "d", manual_send: true, formats: &formats }).unwrap(), 2, "the empty format is left out");
        let bytes = s.finish().unwrap();
        // START, (DATA_START, data, DATA_END) twice, END, EXIT.
        let data = [crypto::encrypted_len(20), crypto::encrypted_len(100)];
        assert_eq!(bytes.len(), 7 * 508 + data[0] + data[1]);
        let info_at = |offset: usize| SendInfo::decode(&crypto::decrypt(&bytes[offset..offset + 508], PASSWORD).unwrap()).unwrap();
        let first = info_at(0);
        assert_eq!((first.kind, first.manual_send, first.description.as_str()), (SendType::Start, true, "d"));
        let announce = info_at(508);
        assert_eq!((announce.kind, announce.description.as_str(), announce.parameter1), (SendType::DataStart, "CF_UNICODETEXT", data[0] as i32));
        assert_eq!(crypto::decrypt(&bytes[1016..1016 + data[0]], PASSWORD).unwrap(), vec![1; 20]);
        let after = 1016 + data[0];
        assert_eq!(info_at(after).kind, SendType::DataEnd);
        assert_eq!(info_at(after).description, "CF_UNICODETEXT");
        assert_eq!(info_at(after + 508).description, "PNG");
        let end = after + 508 + 508 + data[1] + 508;
        assert_eq!(info_at(end).kind, SendType::End);
        assert_eq!(info_at(end).description, "d", "END repeats the START record");
        assert_eq!(info_at(end + 508), SendInfo::new(SendType::Exit));
    }

    #[test]
    fn sending_without_a_password_is_refused() {
        assert!(matches!(Sender::new(Vec::new(), "", identity()), Err(NetError::NoPassword)));
        assert!(matches!(receive_all(Vec::new(), &[]), Err(NetError::NoPassword)));
        assert!(matches!(receive_all(Vec::new(), &["", ""]), Err(NetError::NoPassword)));
    }

    #[test]
    fn a_sender_with_another_password_is_turned_away() {
        let formats: Vec<WireFormat> = vec![("CF_UNICODETEXT".into(), vec![1; 8])];
        let mut s = sender("the wrong one");
        s.send_clip(&OutgoingClip { description: "d", manual_send: true, formats: &formats }).unwrap();
        let bytes = s.finish().unwrap();
        assert!(matches!(receive_all(bytes, &[PASSWORD]), Err(NetError::WrongPassword)));
    }

    #[test]
    fn an_extra_receive_password_lets_a_sender_in_and_is_remembered() {
        let formats: Vec<WireFormat> = vec![("CF_UNICODETEXT".into(), vec![1; 8])];
        let mut s = sender("the neighbours' password");
        s.send_clip(&OutgoingClip { description: "d", manual_send: true, formats: &formats }).unwrap();
        let bytes = s.finish().unwrap();
        let known = passwords(&[PASSWORD, "another", "the neighbours' password"]);
        let last_good = AtomicUsize::new(0);
        let got = receive(&mut Pipe::new(bytes.clone()), &known, &last_good, &Limits::default(), &Budget::new(usize::MAX)).unwrap();
        assert_eq!(got.clips.len(), 1);
        assert_eq!(last_good.load(Ordering::Relaxed), 2, "tried first on the next message");
        // A remembered position that no longer exists is not a problem.
        last_good.store(99, Ordering::Relaxed);
        assert_eq!(receive(&mut Pipe::new(bytes), &known, &last_good, &Limits::default(), &Budget::new(usize::MAX)).unwrap().clips.len(), 1);
    }

    #[test]
    fn nothing_is_kept_unless_the_connection_ends_with_exit() {
        let formats: Vec<WireFormat> = vec![("CF_UNICODETEXT".into(), vec![1; 8])];
        let mut s = sender(PASSWORD);
        s.send_clip(&OutgoingClip { description: "d", manual_send: true, formats: &formats }).unwrap();
        let bytes = s.finish().unwrap();
        // Cut anywhere, the connection is an error: on record boundaries and inside records.
        for len in [0, 1, 507, 508, 509, 1016, 1100, bytes.len() - 508, bytes.len() - 1] {
            assert!(matches!(receive_all(bytes[..len].to_vec(), &[PASSWORD]), Err(NetError::Closed)), "{len} bytes were accepted");
        }
        assert_eq!(receive_all(bytes, &[PASSWORD]).unwrap().clips.len(), 1);
    }

    #[test]
    fn an_exit_alone_delivers_nothing() {
        assert!(receive_all(mark(SendType::Exit), &[PASSWORD]).unwrap().clips.is_empty());
    }

    #[test]
    fn records_out_of_order_do_no_harm() {
        // Data without a clip, an end without a start, a clip started twice, a format announced twice.
        let mut bytes = Vec::new();
        bytes.extend(format("CF_UNICODETEXT", b"orphan"));
        bytes.extend(mark(SendType::DataEnd));
        bytes.extend(mark(SendType::End));
        bytes.extend(start());
        bytes.extend(format("CF_UNICODETEXT", b"dropped with its clip"));
        bytes.extend(start());
        let twice = crypto::encrypt(b"announced, never ended", PASSWORD, ROUNDS).unwrap();
        bytes.extend(record(&SendInfo { description: "PNG".into(), parameter1: twice.len() as i32, ..SendInfo::new(SendType::DataStart) }));
        bytes.extend(twice);
        bytes.extend(format("CF_UNICODETEXT", b"kept"));
        bytes.extend(mark(SendType::DataEnd));
        bytes.extend(mark(SendType::End));
        bytes.extend(mark(SendType::End));
        bytes.extend(mark(SendType::Exit));
        let got = receive_all(bytes, &[PASSWORD]).unwrap();
        assert_eq!(got.clips.len(), 1);
        assert_eq!(got.clips[0].formats, vec![("CF_UNICODETEXT".to_string(), b"kept".to_vec())]);
    }

    #[test]
    fn data_that_does_not_decrypt_is_skipped_like_in_ditto() {
        let mut bytes = start();
        // Announced with the right size, encrypted with another password.
        let foreign = crypto::encrypt(b"not for us", "another password", ROUNDS).unwrap();
        bytes.extend(record(&SendInfo { description: "PNG".into(), parameter1: foreign.len() as i32, ..SendInfo::new(SendType::DataStart) }));
        bytes.extend(foreign);
        bytes.extend(mark(SendType::DataEnd));
        // Too short to be a message at all, and nothing at all.
        bytes.extend(record(&SendInfo { description: "X".into(), parameter1: 5, ..SendInfo::new(SendType::DataStart) }));
        bytes.extend([1, 2, 3, 4, 5]);
        bytes.extend(mark(SendType::DataEnd));
        bytes.extend(record(&SendInfo { description: "Y".into(), parameter1: 0, ..SendInfo::new(SendType::DataStart) }));
        bytes.extend(mark(SendType::DataEnd));
        bytes.extend(format("CF_UNICODETEXT", b"good"));
        bytes.extend(mark(SendType::End));
        bytes.extend(mark(SendType::Exit));
        let got = receive_all(bytes, &[PASSWORD]).unwrap();
        assert_eq!(got.clips[0].formats, vec![("CF_UNICODETEXT".to_string(), b"good".to_vec())]);
    }

    #[test]
    fn sizes_from_the_network_are_checked_before_they_are_used() {
        for size in [-1, -2, i32::MIN, i32::MAX, (256 << 20) + 1] {
            let mut bytes = start();
            bytes.extend(record(&SendInfo { description: "PNG".into(), parameter1: size, ..SendInfo::new(SendType::DataStart) }));
            bytes.extend(vec![0u8; 4096]);
            let before = std::time::Instant::now();
            assert!(matches!(receive_all(bytes, &[PASSWORD]), Err(NetError::TooLarge { .. })), "size {size}");
            assert!(before.elapsed() < std::time::Duration::from_secs(5));
        }
        // A size within the limit that the sender never fills: the connection just ends.
        let mut bytes = start();
        bytes.extend(record(&SendInfo { description: "PNG".into(), parameter1: 200 << 20, ..SendInfo::new(SendType::DataStart) }));
        bytes.extend(vec![0u8; 1000]);
        assert!(matches!(receive_all(bytes, &[PASSWORD]), Err(NetError::Closed)));
    }

    #[test]
    fn counts_from_the_network_are_limited() {
        let limits = Limits { max_formats_per_clip: 3, max_clips: 2, max_records: 40, max_format_bytes: 1000, max_session_bytes: 300 };
        let run = |bytes: Vec<u8>| receive(&mut Pipe::new(bytes), &passwords(&[PASSWORD]), &AtomicUsize::new(0), &limits, &Budget::new(usize::MAX));

        let mut too_many_formats = start();
        for _ in 0..4 {
            too_many_formats.extend(format("F", b"x"));
        }
        assert!(matches!(run(too_many_formats), Err(NetError::Protocol(_))));

        let mut too_many_clips = Vec::new();
        for _ in 0..3 {
            too_many_clips.extend(start());
            too_many_clips.extend(mark(SendType::End));
        }
        assert!(matches!(run(too_many_clips), Err(NetError::Protocol(_))));

        let mut endless = Vec::new();
        for _ in 0..41 {
            endless.extend(start());
        }
        assert!(matches!(run(endless), Err(NetError::Protocol(_))));

        let mut too_much_data = start();
        too_much_data.extend(format("A", &[0; 200]));
        too_much_data.extend(format("B", &[0; 200]));
        assert!(matches!(run(too_much_data), Err(NetError::TooLarge { .. })));

        let mut too_large_format = start();
        too_large_format.extend(format("A", &[0; 1000]));
        assert!(matches!(run(too_large_format), Err(NetError::TooLarge { .. })));

        // Within every limit.
        let mut fine = Vec::new();
        for _ in 0..2 {
            fine.extend(start());
            fine.extend(format("A", &[0; 100]));
            fine.extend(mark(SendType::End));
        }
        fine.extend(mark(SendType::Exit));
        assert_eq!(run(fine).unwrap().clips.len(), 2);
    }

    #[test]
    fn the_memory_budget_is_shared_and_given_back() {
        let budget = Budget::new(10_000);
        let mut bytes = start();
        bytes.extend(format("A", &[7; 1000]));
        bytes.extend(mark(SendType::End));
        bytes.extend(mark(SendType::Exit));
        let run = |budget: &Arc<Budget>| receive(&mut Pipe::new(bytes.clone()), &passwords(&[PASSWORD]), &AtomicUsize::new(0), &Limits::default(), budget);

        let first = run(&budget).unwrap();
        assert_eq!(budget.used(), 1000, "only the data that was kept is still counted");
        let second = run(&budget).unwrap();
        assert_eq!(budget.used(), 2000);
        drop(first);
        assert_eq!(budget.used(), 1000);
        drop(second);
        assert_eq!(budget.used(), 0);

        // Too small for the data in flight (encrypted and decrypted at once): refused, and
        // nothing stays taken.
        let small = Budget::new(2000);
        assert!(matches!(run(&small), Err(NetError::Busy)));
        assert_eq!(small.used(), 0);
        // A failed connection gives everything back too.
        let mut cut = bytes.clone();
        cut.truncate(bytes.len() - 600);
        assert!(receive(&mut Pipe::new(cut), &passwords(&[PASSWORD]), &AtomicUsize::new(0), &Limits::default(), &budget).is_err());
        assert_eq!(budget.used(), 0);
    }

    #[test]
    fn a_request_for_files_is_answered_with_a_lone_end() {
        let mut bytes = start();
        bytes.extend(format("CF_HDROP", &[1; 40]));
        bytes.extend(mark(SendType::End));
        bytes.extend(mark(SendType::RequestFiles));
        bytes.extend(mark(SendType::Exit));
        let mut pipe = Pipe::new(bytes);
        let got = receive(&mut pipe, &passwords(&["", PASSWORD]), &AtomicUsize::new(0), &Limits::default(), &Budget::new(usize::MAX)).unwrap();
        assert!(got.files_requested);
        assert!(got.clips.is_empty(), "Ditto forgets the clip that named the files");
        assert_eq!(pipe.output.len(), 508);
        let answer = SendInfo::decode(&crypto::decrypt(&pipe.output, PASSWORD).unwrap()).unwrap();
        assert_eq!(answer.kind, SendType::End);
        assert_eq!(answer.parameter1, 0, "no files follow");
    }

    #[test]
    fn the_unused_data_type_ends_the_connection() {
        let mut bytes = start();
        bytes.extend(mark(SendType::Data));
        bytes.extend(mark(SendType::Exit));
        assert!(matches!(receive_all(bytes, &[PASSWORD]), Err(NetError::Protocol(_))));
    }

    #[test]
    fn noise_never_panics_or_gets_through() {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        // Pure noise of every length up to a few records.
        for round in 0..300 {
            let len = (next() % 1600) as usize;
            let noise: Vec<u8> = (0..len).map(|_| next() as u8).collect();
            assert!(receive_all(noise, &[PASSWORD]).is_err(), "noise {round} was accepted");
        }
        // A good connection with one byte changed anywhere: never a panic, and never a clip
        // that differs from what was sent.
        let formats: Vec<WireFormat> = vec![("CF_UNICODETEXT".into(), b"some text".to_vec())];
        let mut s = sender(PASSWORD);
        s.send_clip(&OutgoingClip { description: "d", manual_send: true, formats: &formats }).unwrap();
        let good = s.finish().unwrap();
        for position in (0..good.len()).step_by(7) {
            let mut damaged = good.clone();
            damaged[position] ^= 0x20;
            if let Ok(got) = receive_all(damaged, &[PASSWORD]) {
                // Only the data block can be damaged without ending the connection: its format is dropped.
                assert!((1016..1016 + crypto::encrypted_len(9)).contains(&position), "damage at {position} went unnoticed");
                assert!(got.clips[0].formats.is_empty());
            }
        }
    }
}
