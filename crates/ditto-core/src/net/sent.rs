//! Which clips of copied files were sent to which computers. A computer gets the files of the
//! clips in here that were sent to it, and no others.
//!
//! Ditto has nothing of the kind: it sends whoever has the password any file that a request
//! names. Here a request has to name exactly the files of a clip that was sent to the computer
//! that asks and that is still in the history. Deleting the clip ends it, and so does taking the
//! computer off the Friends list.
//!
//! This is kept in a small file beside the history, so that a clip can still be pasted on the
//! other computer after this one has been restarted. The file names no files: of their list it
//! only holds a hash.

use std::fs;
use std::io::{self, Read};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The name of the file in the app's data folder.
pub const FILE: &str = "sent_files.json";

/// The most entries that are kept; the oldest go first.
pub const MAX_ENTRIES: usize = 500;
/// The largest file that is read.
const MAX_FILE_BYTES: u64 = 1 << 20;

/// A clip of copied files that was sent to a computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentClip {
    /// The clip's id in the history.
    pub clip: i64,
    /// [`list_hash`] of its files.
    pub list: String,
    /// The computer as the user named it: a friend's address, or what was typed into the prompt.
    pub to: String,
    /// The address it was reached at.
    pub address: Ipv4Addr,
    /// Typed into the prompt for this one time: it is on no list the user could take it off.
    #[serde(default)]
    pub once: bool,
}

/// What tells one list of files from another.
pub fn list_hash(files: &[String]) -> String {
    let mut hasher = Sha256::new();
    for file in files {
        hasher.update((file.len() as u64).to_le_bytes());
        hasher.update(file.as_bytes());
    }
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The file as it is written.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    about: String,
    sent: Vec<SentClip>,
}

/// The clips that were sent, the newest last.
#[derive(Debug, Default)]
pub struct SentClips {
    path: Option<PathBuf>,
    clips: Vec<SentClip>,
}

impl SentClips {
    /// Read what was remembered last time. A file that cannot be read is as good as none: then
    /// nobody gets anything until it has been sent to them again.
    pub fn load(path: Option<PathBuf>) -> SentClips {
        let clips = match path.as_deref().map(read) {
            None => Vec::new(),
            Some(Ok(clips)) => clips,
            Some(Err(e)) => {
                if e.kind() != io::ErrorKind::NotFound {
                    log::warn!("which files were sent to whom could not be read: {e}");
                }
                Vec::new()
            }
        };
        SentClips { path, clips }
    }

    pub fn clips(&self) -> &[SentClip] {
        &self.clips
    }

    /// Remember that a clip is sent. The same clip to the same computer is remembered once.
    pub fn add(&mut self, sent: SentClip) {
        self.clips.retain(|known| (known.clip, known.to.as_str()) != (sent.clip, sent.to.as_str()));
        self.clips.push(sent);
        let excess = self.clips.len().saturating_sub(MAX_ENTRIES);
        self.clips.drain(..excess);
        self.save();
    }

    /// Forget the entries that `keep` has no use for.
    pub fn retain(&mut self, keep: impl FnMut(&SentClip) -> bool) {
        let before = self.clips.len();
        self.clips.retain(keep);
        if self.clips.len() != before {
            self.save();
        }
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Err(e) = write(path, &self.clips) {
            log::warn!("which files were sent to whom could not be saved: {e}");
        }
    }
}

fn read(path: &Path) -> io::Result<Vec<SentClip>> {
    let mut text = String::new();
    fs::File::open(path)?.take(MAX_FILE_BYTES + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(io::Error::other("the file is too large"));
    }
    let mut saved: Saved = serde_json::from_str(&text).map_err(io::Error::other)?;
    saved.sent.retain(|sent| !sent.to.trim().is_empty());
    let excess = saved.sent.len().saturating_sub(MAX_ENTRIES);
    saved.sent.drain(..excess);
    Ok(saved.sent)
}

/// Write a new file, readable by this user only, and put it in the place of the old one.
fn write(path: &Path, clips: &[SentClip]) -> io::Result<()> {
    let saved = Saved { about: "Which clips of copied files Ditto-RS has sent to which computers. They may fetch those files and no others.".into(), sent: clips.to_vec() };
    let json = serde_json::to_vec_pretty(&saved).map_err(io::Error::other)?;
    let temporary = path.with_extension("json.tmp");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    io::Write::write_all(&mut options.open(&temporary)?, &json)?;
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn sent(clip: i64, to: &str) -> SentClip {
        SentClip { clip, list: list_hash(&files(&["/Users/alex/secret plan.pdf"])), to: to.into(), address: Ipv4Addr::new(192, 168, 1, 23), once: false }
    }

    #[test]
    fn what_was_sent_is_remembered_over_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let mut clips = SentClips::load(Some(path.clone()));
        assert!(clips.clips().is_empty() && !path.exists());
        clips.add(sent(1, "office-pc"));
        clips.add(SentClip { once: true, ..sent(2, "10.0.0.7:5000") });
        let again = SentClips::load(Some(path.clone()));
        assert_eq!(again.clips(), [sent(1, "office-pc"), SentClip { once: true, ..sent(2, "10.0.0.7:5000") }]);

        // It says which clip went where, and not what is in it.
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("secret plan") && !text.contains("/Users"), "{text}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "nothing else is left lying about");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }

        clips.retain(|sent| sent.clip != 1);
        assert_eq!(SentClips::load(Some(path)).clips().len(), 1);
    }

    #[test]
    fn a_clip_is_remembered_once_for_each_computer() {
        let mut clips = SentClips::load(None);
        for to in ["office-pc", "laptop", "office-pc"] {
            clips.add(sent(1, to));
        }
        clips.add(sent(2, "office-pc"));
        let known: Vec<(i64, &str)> = clips.clips().iter().map(|sent| (sent.clip, sent.to.as_str())).collect();
        assert_eq!(known, vec![(1, "laptop"), (1, "office-pc"), (2, "office-pc")]);
        // Sent again, the address is the newer one.
        clips.add(SentClip { address: Ipv4Addr::new(192, 168, 1, 99), ..sent(1, "laptop") });
        assert_eq!(clips.clips().last().unwrap().address, Ipv4Addr::new(192, 168, 1, 99));
        assert_eq!(clips.clips().len(), 3);
    }

    #[test]
    fn it_does_not_grow_without_bound() {
        let mut clips = SentClips::load(None);
        for clip in 0..MAX_ENTRIES as i64 + 50 {
            clips.add(sent(clip, "office-pc"));
        }
        assert_eq!(clips.clips().len(), MAX_ENTRIES);
        assert_eq!(clips.clips()[0].clip, 50, "the oldest are forgotten");
        // The largest file it can become is one that is read again.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let full: Vec<SentClip> = (0..MAX_ENTRIES as i64).map(|clip| sent(clip, &"x".repeat(253))).collect();
        write(&path, &full).unwrap();
        assert_eq!(SentClips::load(Some(path.clone())).clips().len(), MAX_ENTRIES);
        let more: Vec<SentClip> = (0..MAX_ENTRIES as i64 + 7).map(|clip| sent(clip, "pc")).collect();
        write(&path, &more).unwrap();
        assert_eq!(SentClips::load(Some(path)).clips()[0].clip, 7);
    }

    #[test]
    fn a_file_that_is_damaged_gives_nobody_anything() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        for broken in [
            "".as_bytes(),
            b"not json",
            b"[]",
            b"null",
            br#"{"sent": 5}"#,
            br#"{"sent": [{"clip": "1"}]}"#,
            br#"{"sent": [{"clip": 1, "list": "x", "to": "pc", "address": "not an address"}]}"#,
            br#"{"sent": [{"clip": 1, "list": "x", "to": "  ", "address": "10.0.0.7"}]}"#,
            &[0xff, 0xfe, 0x00],
        ] {
            fs::write(&path, broken).unwrap();
            assert!(SentClips::load(Some(path.clone())).clips().is_empty(), "{:?}", String::from_utf8_lossy(broken));
        }
        fs::write(&path, vec![b' '; MAX_FILE_BYTES as usize + 2]).unwrap();
        assert!(SentClips::load(Some(path.clone())).clips().is_empty());
        assert!(SentClips::load(Some(dir.path().to_path_buf())).clips().is_empty(), "a folder");
        assert!(SentClips::load(Some(dir.path().join("no/such/file.json"))).clips().is_empty());
        // Nothing comes of saving where that is not possible, not even a panic.
        SentClips::load(Some(dir.path().join("no/such/file.json"))).add(sent(1, "pc"));
        // What a later version adds is no problem.
        fs::write(&path, br#"{"sent": [{"clip": 1, "list": "x", "to": "pc", "address": "10.0.0.7", "new": 1}], "new": 2}"#).unwrap();
        assert_eq!(SentClips::load(Some(path)).clips().len(), 1);
    }

    #[test]
    fn lists_are_told_apart_by_their_hash() {
        let hash = |list: &[&str]| list_hash(&files(list));
        assert_eq!(hash(&["a", "b"]), hash(&["a", "b"]));
        for other in [&["a"][..], &["b", "a"], &["ab"], &["a", "b", ""], &["A", "b"], &[]] {
            assert_ne!(hash(&["a", "b"]), hash(other), "{other:?}");
        }
        assert_eq!(hash(&[]).len(), 64);
    }
}
