//! Copied files over the network: the exchange in which the files of a clip are fetched from the
//! computer the clip came from (Ditto: `CClient::RequestCopiedFiles` with `CFileRecieve` at the
//! receiving end, `CServer::OnRequestFiles` with `CFileSend` at the other).
//!
//! The computer that pastes connects to the one that has the files and sends it the clip's list
//! back: `START`, the `CF_HDROP` as one format, `END`, then `REQUEST_FILES`. The answer comes over
//! the same connection: `START` with the number of files, for each of them a `DATA_START` with
//! its path and size, its bytes and a `DATA_END` with its time stamp and MD5, then `END`. Folders
//! are left out, and so is a file that cannot be opened. The one that asked ends with `EXIT`.
//!
//! The bytes of a file travel as they are, unencrypted, in pieces of 64 KiB; only the records
//! around them are encrypted. That is how Ditto does it, and how it is done with Ditto. Two
//! Ditto-RS notice each other by a mark in a member of the record Ditto does not use
//! ([`ENCRYPTED`]) and then encrypt the files as well, in pieces of 1 MiB that are each a message
//! like every other ([`super::crypto`]).
//!
//! Nothing in here decides who may have a file; that is up to
//! [`FileKeeper`](super::session::FileKeeper). What arrives is written into a
//! [`Folder`](super::received::Folder) and nowhere else, under names the other side does not
//! choose.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::received::{Folder, names};
use super::remote::{CF_HDROP, last_part, to_hdrop};
use super::wire::{ENCRYPTED_SEND_INFO_LEN, SendInfo, SendType, cut_by_ditto, layout};
use super::{NetError, crypto};
use crate::script::md5::Md5;

/// `CHUNK_WRITE_SIZE` (ServerDefines.h).
const CHUNK: usize = 65_536;
/// The size of a file travels in 32 bits. Ditto sends what is left of a larger size, and the two
/// ends then disagree about where the file ends; here such a file is not sent.
pub const MAX_FILE_BYTES: u64 = u32::MAX as u64;

/// The mark of a Ditto-RS that can send and receive files encrypted, at the beginning of
/// `m_cExtra`: in the `REQUEST_FILES` of the one that asks, and in the `DATA_START` of each file
/// that is then sent that way. Ditto leaves the member zero and does not look at it.
pub const ENCRYPTED: &[u8] = b"RS-enc1";
/// How much of a file goes into one encrypted message.
const ENCRYPTED_CHUNK: usize = 1 << 20;

/// What one fetch may make this computer store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileLimits {
    pub max_file_bytes: u64,
    /// All the files of one clip together.
    pub max_total_bytes: u64,
    /// What has to stay free on the disk.
    pub keep_free: u64,
}

impl Default for FileLimits {
    fn default() -> Self {
        Self { max_file_bytes: MAX_FILE_BYTES, max_total_bytes: 16 << 30, keep_free: 512 << 20 }
    }
}

// ---- records ---------------------------------------------------------------------------------

fn marked(mut info: SendInfo, encrypted: bool) -> SendInfo {
    if encrypted {
        info.extra[..ENCRYPTED.len()].copy_from_slice(ENCRYPTED);
    }
    info
}

/// Whether the one who sent this record asks for the files encrypted, or announces one that is.
pub fn asks_for_encryption(info: &SendInfo) -> bool {
    info.extra.starts_with(ENCRYPTED)
}

/// `CSendSocket::SendCSendData`.
fn write_info<S: Write + ?Sized>(stream: &mut S, info: &SendInfo, password: &str, rounds: u32) -> Result<(), NetError> {
    stream.write_all(&crypto::encrypt(&info.encode(), password, rounds)?)?;
    Ok(())
}

/// The messages of the other side: which of the passwords fits is remembered.
struct Opener<'a> {
    passwords: &'a [String],
    last_good: usize,
}

impl Opener<'_> {
    fn open(&mut self, message: &[u8]) -> Result<Vec<u8>, NetError> {
        let order: Vec<usize> = std::iter::once(self.last_good).chain((0..self.passwords.len()).filter(|&i| i != self.last_good)).filter(|&i| i < self.passwords.len()).collect();
        let (plain, position) = crypto::decrypt_any(message, order.iter().map(|&i| self.passwords[i].as_str()))?;
        self.last_good = order[position];
        Ok(plain)
    }

    /// `CRecieveSocket::RecieveCSendInfo`.
    fn read_info<S: Read + ?Sized>(&mut self, stream: &mut S) -> Result<SendInfo, NetError> {
        let mut message = [0u8; ENCRYPTED_SEND_INFO_LEN];
        stream.read_exact(&mut message)?;
        SendInfo::decode(&self.open(&message)?)
    }
}

// ---- names on the way ------------------------------------------------------------------------

/// What the sender calls each file of a list in its `DATA_START`.
///
/// Ditto sends the path and the receiver takes the name at its end, under which it stores the
/// file. So the path is sent here too, as long as that works: when it is too long for the record,
/// or ends in a name Windows cannot store, or in one an earlier file of the list has already (a
/// Ditto would overwrite that one), a name that can be stored is sent instead.
fn announced(files: &[String]) -> Vec<String> {
    files
        .iter()
        .zip(names(files))
        .map(|(file, name)| if file.len() < layout::DESCRIPTION_LEN && last_part(file) == name { file.clone() } else { name })
        .collect()
}

/// Which of the files that were asked for a `DATA_START` announces, and the name it gets here:
/// the one in the list. A file nobody asked for is none of them.
fn recognise(description: &str, files: &[String], announced: &[String], names: &[String], had: &[bool]) -> Option<(usize, String)> {
    let mut found = (0..files.len()).filter(|&i| !had[i] && (announced[i] == description || cut_by_ditto(&files[i]) == description));
    let first = found.next()?;
    // Paths so long that Ditto cut them all to the same beginning: there is no telling which one
    // this is, so it does not get the name of any.
    let uncertain = found.any(|i| files[i] != files[first]);
    Some((first, if uncertain { description.to_string() } else { names[first].clone() }))
}

// ---- time stamps -------------------------------------------------------------------------------

/// From 1 January 1601, where Windows counts from, to 1970, in units of 100 ns.
const FILETIME_1970: u64 = 116_444_736_000_000_000;

/// A `FILETIME` as the two halves that travel (`dwLowDateTime`, `dwHighDateTime`). Both are zero
/// when there is no time that can be written down, as in Ditto when it could not be read.
fn to_filetime(time: Option<SystemTime>) -> (i32, i32) {
    let ticks = time.and_then(|time| match time.duration_since(UNIX_EPOCH) {
        Ok(after) => FILETIME_1970.checked_add(u64::try_from(after.as_nanos() / 100).ok()?),
        Err(before) => FILETIME_1970.checked_sub(u64::try_from(before.duration().as_nanos() / 100).ok()?),
    });
    let ticks = ticks.unwrap_or(0);
    (ticks as u32 as i32, (ticks >> 32) as u32 as i32)
}

/// The time a `DATA_END` gives for its file. Ditto wants both halves to say something.
fn from_filetime(low: i32, high: i32) -> Option<SystemTime> {
    if low == 0 || high == 0 || (low, high) == (-1, -1) {
        return None;
    }
    let ticks = u64::from(high as u32) << 32 | u64::from(low as u32);
    let span = |ticks: u64| Duration::new(ticks / 10_000_000, (ticks % 10_000_000) as u32 * 100);
    match ticks.checked_sub(FILETIME_1970) {
        Some(after) => UNIX_EPOCH.checked_add(span(after)),
        None => UNIX_EPOCH.checked_sub(span(FILETIME_1970 - ticks)),
    }
}

// ---- sending -----------------------------------------------------------------------------------

/// What went out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sent {
    pub files: usize,
    pub bytes: u64,
}

/// The size of a file that can be sent: an ordinary file, or a link to one, of a size that can
/// be said. Folders, devices and pipes cannot.
pub fn sendable_size(path: &str) -> Option<u64> {
    let path = Path::new(path);
    let meta = path.is_absolute().then(|| std::fs::metadata(path).ok()).flatten()?;
    (meta.is_file() && meta.len() <= MAX_FILE_BYTES).then_some(meta.len())
}

/// Send the files of a clip (`CFileSend::SendClientFiles`). What cannot be sent is left out; when
/// nothing is left, the answer is a lone `END` that says that there are no files.
///
/// `goes_on` is asked before every file and every piece of one: whether what was granted still is.
/// An error, which a "no" is too, means that the two ends no longer agree on where they are: the
/// connection is over.
pub fn send<S: Write + ?Sized>(stream: &mut S, password: &str, rounds: u32, files: &[String], encrypted: bool, goes_on: &mut dyn FnMut() -> bool) -> Result<Sent, NetError> {
    let announced = announced(files);
    let there: Vec<usize> = (0..files.len()).filter(|&i| sendable_size(&files[i]).is_some()).collect();
    let count = there.len() as i32;
    let mut sent = Sent::default();
    if count > 0 {
        write_info(stream, &SendInfo { parameter1: count, ..SendInfo::new(SendType::Start) }, password, rounds)?;
    }
    for i in there {
        if !goes_on() {
            return Err(NetError::Cancelled);
        }
        // Opened only now: it may be gone, or be something else by now.
        let opened = File::open(&files[i]).and_then(|file| file.metadata().map(|meta| (file, meta)));
        let (file, meta) = match opened {
            Ok((file, meta)) if meta.is_file() && meta.len() <= MAX_FILE_BYTES => (file, meta),
            Ok(_) => continue,
            Err(e) => {
                log::warn!("network: {} could not be opened and is not sent: {e}", files[i]);
                continue;
            }
        };
        let info = SendInfo { description: announced[i].clone(), parameter1: meta.len() as u32 as i32, ..SendInfo::new(SendType::DataStart) };
        write_info(stream, &marked(info.clone(), encrypted), password, rounds)?;
        let md5 = send_bytes(stream, file, meta.len(), encrypted.then_some((password, rounds)), goes_on)?;
        let (parameter1, parameter2) = to_filetime(meta.modified().ok());
        write_info(stream, &SendInfo { kind: SendType::DataEnd, parameter1, parameter2, md5, ..info }, password, rounds)?;
        sent.files += 1;
        sent.bytes += meta.len();
    }
    write_info(stream, &SendInfo { parameter1: count, ..SendInfo::new(SendType::End) }, password, rounds)?;
    stream.flush()?;
    Ok(sent)
}

/// Exactly `size` bytes of a file, whatever has become of it since: that many were announced.
/// Returns their MD5 as Ditto writes it.
fn send_bytes<S: Write + ?Sized>(stream: &mut S, mut file: File, size: u64, encrypt: Option<(&str, u32)>, goes_on: &mut dyn FnMut() -> bool) -> Result<String, NetError> {
    let chunk = if encrypt.is_some() { ENCRYPTED_CHUNK } else { CHUNK };
    let mut buffer = vec![0u8; chunk.min(usize::try_from(size).unwrap_or(chunk))];
    let mut md5 = Md5::new();
    let mut left = size;
    while left > 0 {
        if !goes_on() {
            return Err(NetError::Cancelled);
        }
        let piece = &mut buffer[..chunk.min(usize::try_from(left).unwrap_or(chunk))];
        file.read_exact(piece).map_err(|e| NetError::Storage(e.to_string()))?;
        md5.update(piece);
        match encrypt {
            Some((password, rounds)) => stream.write_all(&crypto::encrypt(piece, password, rounds)?)?,
            None => stream.write_all(piece)?,
        }
        left -= piece.len() as u64;
    }
    Ok(md5.hex_upper())
}

// ---- fetching ------------------------------------------------------------------------------------

/// What is asked for, and how.
#[derive(Debug)]
pub struct Request<'a> {
    /// The clip's list as the other computer sent it.
    pub files: &'a [String],
    /// The network password, which the request is encrypted with.
    pub password: &'a str,
    /// The passwords the answer may be encrypted with.
    pub passwords: &'a [String],
    /// Key rounds of the request.
    pub rounds: u32,
    pub limits: &'a FileLimits,
}

/// How far a fetch has got (Ditto: "Copying File 2 of 3", "Copying report.pdf" and two bars).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress<'a> {
    /// The file that is arriving, counted from 1, and how many there are.
    pub number: usize,
    pub count: usize,
    pub name: &'a str,
    /// How much of it is here.
    pub done: u64,
    pub size: u64,
}

/// Fetch the files of a clip into `folder` (`CClient::RequestCopiedFiles` and
/// `CFileRecieve::RecieveFiles`). Returns how many have come; none at all is an error.
///
/// `free_space` is asked before every file. `watch` is told how far it has got, after every
/// piece; when it answers `false` the fetch ends with [`NetError::Cancelled`]. After an error
/// the folder holds files that are not complete, and is to be dropped.
pub fn fetch<S: Read + Write>(
    stream: &mut S,
    request: &Request<'_>,
    folder: &mut Folder,
    free_space: &dyn Fn() -> Option<u64>,
    watch: &mut dyn FnMut(&Progress<'_>) -> bool,
) -> Result<usize, NetError> {
    let outcome = ask(stream, request).and_then(|()| receive(stream, request, folder, free_space, watch));
    if outcome.is_ok() {
        // `CClient::CloseConnection`. The files are here: nothing depends on it.
        let _ = write_info(stream, &SendInfo::new(SendType::Exit), request.password, request.rounds).and_then(|()| Ok(stream.flush()?));
    }
    outcome
}

/// The request, record for record as a Ditto client writes it.
fn ask<S: Write>(stream: &mut S, request: &Request<'_>) -> Result<(), NetError> {
    if request.password.is_empty() {
        return Err(NetError::NoPassword);
    }
    let mut write = |info: &SendInfo| write_info(stream, info, request.password, request.rounds);
    write(&SendInfo::new(SendType::Start))?;
    let list = crypto::encrypt(&to_hdrop(request.files), request.password, request.rounds)?;
    let mut info = SendInfo { description: CF_HDROP.into(), parameter1: list.len() as i32, ..SendInfo::new(SendType::DataStart) };
    write(&info)?;
    stream.write_all(&list)?;
    let mut write = |info: &SendInfo| write_info(stream, info, request.password, request.rounds);
    info.kind = SendType::DataEnd;
    write(&info)?;
    write(&SendInfo::new(SendType::End))?;
    write(&marked(SendInfo::new(SendType::RequestFiles), true))?;
    stream.flush()?;
    Ok(())
}

/// A file on its way in.
struct Arriving {
    file: File,
    md5: String,
    size: u64,
}

fn receive<S: Read>(
    stream: &mut S,
    request: &Request<'_>,
    folder: &mut Folder,
    free_space: &dyn Fn() -> Option<u64>,
    watch: &mut dyn FnMut(&Progress<'_>) -> bool,
) -> Result<usize, NetError> {
    let (files, limits) = (request.files, request.limits);
    let (announced, names) = (announced(files), names(files));
    let mut opener = Opener { passwords: request.passwords, last_good: 0 };
    let mut had = vec![false; files.len()];
    let mut count = files.len();
    let mut total = 0u64;
    let mut complete = 0;
    let mut arriving: Option<Arriving> = None;

    // Two records for each file, and those at either end.
    for _ in 0..files.len() * 2 + 2 {
        let info = opener.read_info(stream)?;
        match info.kind {
            SendType::Start => count = usize::try_from(info.parameter1).unwrap_or(0).clamp(1, files.len().max(1)),
            SendType::DataStart if arriving.is_none() => {
                let Some((index, name)) = recognise(&info.description, files, &announced, &names, &had) else {
                    return Err(NetError::Protocol("the other computer sent a file that was not asked for".into()));
                };
                had[index] = true;
                let size = u64::from(info.parameter1 as u32);
                total = total.saturating_add(size);
                if size > limits.max_file_bytes || total > limits.max_total_bytes {
                    return Err(NetError::FilesTooLarge);
                }
                if free_space().is_some_and(|free| free < size.saturating_add(limits.keep_free)) {
                    return Err(NetError::NoSpace);
                }
                let file = folder.create_file(&name).map_err(storage)?;
                let shown = folder.files().last().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                let number = had.iter().filter(|had| **had).count();
                let mut arrived = |done: u64| watch(&Progress { number, count: count.max(number), name: &shown, done, size });
                arriving = Some(receive_bytes(stream, file, size, asks_for_encryption(&info).then_some(&mut opener), &mut arrived)?);
            }
            SendType::DataEnd if arriving.is_some() => {
                let Some(Arriving { file, md5, size }) = arriving.take() else { continue };
                // Ditto sends the MD5 of nothing when its option to check it is off.
                let unchecked = info.md5.is_empty() || (size > 0 && info.md5.eq_ignore_ascii_case(&Md5::new().hex_upper()));
                if !unchecked && !info.md5.eq_ignore_ascii_case(&md5) {
                    return Err(NetError::Damaged);
                }
                if let Some(time) = from_filetime(info.parameter1, info.parameter2) {
                    // A time this file system cannot keep is no reason to do without the file.
                    let _ = file.set_modified(time);
                }
                complete += 1;
            }
            SendType::End if arriving.is_none() => return if complete == 0 { Err(NetError::NoFiles) } else { Ok(complete) },
            // "::ERROR unknown action type exiting"
            other => return Err(NetError::Protocol(format!("{other:?} was not expected while files are sent"))),
        }
    }
    Err(NetError::Protocol("more records than files were asked for".into()))
}

/// `CFileRecieve::RecieveFileData`: the bytes of one file, straight into the file.
fn receive_bytes<S: Read>(
    stream: &mut S,
    mut file: File,
    size: u64,
    mut encrypted: Option<&mut Opener<'_>>,
    arrived: &mut dyn FnMut(u64) -> bool,
) -> Result<Arriving, NetError> {
    let chunk = if encrypted.is_some() { ENCRYPTED_CHUNK } else { CHUNK };
    let mut md5 = Md5::new();
    let mut done = 0u64;
    // Grows with what arrives, never beyond one piece.
    let mut buffer = Vec::new();
    loop {
        if !arrived(done) {
            return Err(NetError::Cancelled);
        }
        if done >= size {
            break;
        }
        let wanted = chunk.min(usize::try_from(size - done).unwrap_or(chunk));
        let on_the_way = if encrypted.is_some() { crypto::encrypted_len(wanted) } else { wanted };
        buffer.clear();
        (&mut *stream).take(on_the_way as u64).read_to_end(&mut buffer)?;
        if buffer.len() != on_the_way {
            return Err(NetError::Closed);
        }
        if let Some(opener) = encrypted.as_deref_mut() {
            buffer = opener.open(&buffer)?;
            if buffer.len() != wanted {
                return Err(NetError::Protocol("a piece of a file is not as long as it should be".into()));
            }
        }
        md5.update(&buffer);
        file.write_all(&buffer).map_err(storage)?;
        done += buffer.len() as u64;
    }
    Ok(Arriving { file, md5: md5.hex_upper(), size })
}

/// What the disk says, kept apart from what the network says.
fn storage(e: io::Error) -> NetError {
    if matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded) { NetError::NoSpace } else { NetError::Storage(e.to_string()) }
}

#[cfg(test)]
mod tests;
