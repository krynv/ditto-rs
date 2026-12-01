//! Sending clips to other computers and receiving them ("Send To" / Friends), in Ditto's own
//! network protocol, so that Ditto-RS and Ditto understand each other.
//!
//! Nothing in here opens a socket: the app does that (`app/src/network.rs`) and hands this
//! module anything that reads and writes bytes.
//!
//! * [`crypto`]: the encryption of every message (`CEncryption`).
//! * [`wire`]: `CSendInfo`, the fixed-size record that frames the conversation.
//! * [`session`]: one connection, from either end (`CClient` and `CServer`).
//! * [`formats`]: Ditto's clipboard formats to and from a [`ClipContent`](crate::ClipContent).
//! * [`remote`]: a clip of files that are still on the computer it came from.
//! * [`files`]: fetching those files, and sending ours to somebody who pastes a clip from here.
//! * [`received`]: the folder fetched files are put in.
//! * [`sent`]: which clips of copied files were sent to whom.
//! * [`settings`]: the options of the Friends page.
//!
//! The protocol, as Ditto speaks it (Client.cpp, Server.cpp, SendSocket.cpp, RecieveSocket.cpp):
//! the sender connects by TCP (port 23443 unless changed) and writes, for every clip,
//! `START`, then for every clipboard format `DATA_START`, the format's data and `DATA_END`,
//! then `END`; after the last clip it writes `EXIT` and closes. Each of those markers is a
//! `CSendInfo` encrypted on its own into exactly 508 bytes; the data of a format is encrypted
//! as one message whose size the `DATA_START` announces. The receiver answers nothing. It
//! keeps the clips only once `EXIT` has arrived.
//!
//! A clip of copied files travels as its list of paths. When it is pasted, the receiver connects
//! back to the sender and fetches the files in an exchange of its own (see [`files`]).

pub mod crypto;
pub mod files;
pub mod received;
pub mod remote;
pub mod sent;
pub mod session;
pub mod settings;
pub mod wire;

// Uses the Ditto database importer's conversions, which come with the history store.
#[cfg(feature = "store")]
pub mod formats;

pub use settings::{CustomFriend, Friend, NetworkSettings};

use crate::i18n::Translator;

/// What can go wrong on the network side. The messages are shown to the user.
#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("no network password is set")]
    NoPassword,
    #[error("the network password does not match or the data was damaged on the way")]
    WrongPassword,
    #[error("this is not a Ditto network message: {0}")]
    NotDitto(&'static str),
    #[error("the sender asks for {0} key rounds; at most {max} are accepted", max = crypto::MAX_KEY_ROUNDS)]
    TooManyRounds(u32),
    #[error("{what} is too large: {size} bytes, the limit is {limit}")]
    TooLarge { what: &'static str, size: u64, limit: u64 },
    #[error("too much is being received at once")]
    Busy,
    #[error("the connection was closed before the transfer was complete")]
    Closed,
    #[error("the other computer did not answer in time")]
    TimedOut,
    #[error("{0}")]
    Protocol(String),
    #[error("the fetch was cancelled")]
    Cancelled,
    #[error("the other computer sent no files: they are folders or no longer there")]
    NoFiles,
    /// Ditto: "MD5 Match Error."
    #[error("a file was damaged on the way")]
    Damaged,
    #[error("the files are too large to be copied over the network")]
    FilesTooLarge,
    #[error("there is not enough free space for the files")]
    NoSpace,
    /// Something went wrong with a file of this computer.
    #[error("{0}")]
    Storage(String),
    #[error("could not get random numbers from the system: {0}")]
    Random(String),
    #[error("{0}")]
    Io(std::io::Error),
}

impl NetError {
    /// What to tell the user, in the language of `t` as far as there are words for it: the
    /// faults a person can do something about. The rest are a matter for the log.
    pub fn translated(&self, t: &Translator) -> String {
        match self {
            NetError::NoPassword => t.t("no network password is set").into(),
            NetError::WrongPassword => t.t("the network password does not match or the data was damaged on the way").into(),
            NetError::Busy => t.t("too much is being received at once").into(),
            NetError::Closed => t.t("the connection was closed before the transfer was complete").into(),
            NetError::TimedOut => t.t("the other computer did not answer in time").into(),
            NetError::TooLarge { .. } => t.t("the clip is too large to send").into(),
            NetError::NoFiles => t.t("the other computer sent no files: they are folders or no longer there").into(),
            NetError::Damaged => t.t("a file was damaged on the way").into(),
            NetError::FilesTooLarge => t.t("the files are too large to be copied over the network").into(),
            NetError::NoSpace => t.t("there is not enough free space for the files").into(),
            other => other.to_string(),
        }
    }
}

impl From<std::io::Error> for NetError {
    fn from(e: std::io::Error) -> Self {
        use std::io::ErrorKind::*;
        match e.kind() {
            UnexpectedEof | ConnectionReset | ConnectionAborted | BrokenPipe | NotConnected => NetError::Closed,
            // A socket read that ran into its time-out reports one or the other, depending on the system.
            TimedOut | WouldBlock => NetError::TimedOut,
            _ => NetError::Io(e),
        }
    }
}

impl NetError {
    /// The sender is not one of ours: it does not have a password we accept, or it does not
    /// speak the protocol at all.
    pub fn is_rejection(&self) -> bool {
        matches!(self, NetError::WrongPassword | NetError::NotDitto(_) | NetError::TooManyRounds(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_errors_are_told_apart() {
        use std::io::{Error, ErrorKind};
        assert!(matches!(NetError::from(Error::from(ErrorKind::UnexpectedEof)), NetError::Closed));
        assert!(matches!(NetError::from(Error::from(ErrorKind::ConnectionReset)), NetError::Closed));
        assert!(matches!(NetError::from(Error::from(ErrorKind::BrokenPipe)), NetError::Closed));
        assert!(matches!(NetError::from(Error::from(ErrorKind::TimedOut)), NetError::TimedOut));
        assert!(matches!(NetError::from(Error::from(ErrorKind::WouldBlock)), NetError::TimedOut));
        assert!(matches!(NetError::from(Error::from(ErrorKind::PermissionDenied)), NetError::Io(_)));
        assert!(NetError::WrongPassword.is_rejection());
        assert!(NetError::NotDitto("x").is_rejection());
        assert!(NetError::TooManyRounds(1).is_rejection());
        assert!(!NetError::Closed.is_rejection());
        assert!(!NetError::TimedOut.is_rejection());
    }
}
