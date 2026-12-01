//! `CSendInfo` (ServerDefines.h): the fixed-size record that frames a connection.
//!
//! Ditto writes the C++ object to the socket as it lies in memory, so the layout is the one
//! the Microsoft compiler gives it. It is the same in 32-bit and 64-bit builds (`long` is 32
//! bits in both); the offsets below are those `clang -Xclang -fdump-record-layouts` reports
//! for `x86_64-pc-windows-msvc`, `i686-pc-windows-msvc` and `aarch64-pc-windows-msvc`
//! (`tools/net-reference/layout.sh` prints them from Ditto's own header):
//!
//! ```text
//!   0  int       m_nSize                 always 360
//!   4  eSendType m_Type                  START 0, DATA 1, DATA_START 2, DATA_END 3, END 4, EXIT 5, REQUEST_FILES 6
//!   8  int       m_nVersion              1
//!  12  CHAR      m_cIP[20]               the sender's address as it sees it, UTF-8
//!  32  CHAR      m_cComputerName[16]     MAX_COMPUTERNAME_LENGTH + 1
//!  48  CHAR      m_cDesc[250]            the clip's description, or the name of a format
//! 298  (2 bytes of padding)
//! 300  long      m_lParameter1           -1 unless used: the size of the data that follows a DATA_START
//! 304  long      m_lParameter2           -1 unless used
//! 308  CHAR      m_md5[32]               file transfers only
//! 340  char      m_manualSend            1 when sent with "Send To", 0 for "send all copies"
//! 341  (1 byte of padding)
//! 342  short     m_respondPort           the sender's own port when it is not 23443
//! 344  char      m_cExtra[15]            unused by Ditto (see `files::ENCRYPTED` for what is put here)
//! 359  (1 byte of padding)
//! 360
//! ```
//!
//! All numbers are little-endian. The constructor zeroes the whole object first, so unused
//! bytes and the padding are zero. Text is UTF-8, NUL-terminated and cut to fit.

use super::{NetError, crypto};

/// `sizeof(CSendInfo)`.
pub const SEND_INFO_LEN: usize = 360;
/// `ENCRYPTED_SIZE_CSENDINFO` (RecieveSocket.cpp): what a `CSendInfo` becomes when encrypted.
pub const ENCRYPTED_SEND_INFO_LEN: usize = crypto::encrypted_len(SEND_INFO_LEN);
/// `m_nVersion`.
pub const PROTOCOL_VERSION: i32 = 1;
/// Ditto's `SendRecvPort`.
pub const DEFAULT_PORT: u16 = 23443;

/// Where each member starts, and how long the text members are.
pub mod layout {
    pub const SIZE: usize = 0;
    pub const TYPE: usize = 4;
    pub const VERSION: usize = 8;
    pub const IP: usize = 12;
    pub const IP_LEN: usize = 20;
    pub const COMPUTER_NAME: usize = 32;
    pub const COMPUTER_NAME_LEN: usize = 16;
    pub const DESCRIPTION: usize = 48;
    pub const DESCRIPTION_LEN: usize = 250;
    pub const PARAMETER_1: usize = 300;
    pub const PARAMETER_2: usize = 304;
    pub const MD5: usize = 308;
    pub const MD5_LEN: usize = 32;
    pub const MANUAL_SEND: usize = 340;
    pub const RESPOND_PORT: usize = 342;
    pub const EXTRA: usize = 344;
    pub const EXTRA_LEN: usize = 15;
}

/// `MyEnums::eSendType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendType {
    Start = 0,
    /// Declared by Ditto but never sent; its server treats it as unknown.
    Data = 1,
    DataStart = 2,
    DataEnd = 3,
    End = 4,
    Exit = 5,
    /// Asks the computer a file clip came from to send the files themselves.
    RequestFiles = 6,
}

impl SendType {
    fn from_wire(value: i32) -> Option<SendType> {
        Some(match value {
            0 => SendType::Start,
            1 => SendType::Data,
            2 => SendType::DataStart,
            3 => SendType::DataEnd,
            4 => SendType::End,
            5 => SendType::Exit,
            6 => SendType::RequestFiles,
            _ => return None,
        })
    }
}

/// One `CSendInfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendInfo {
    pub kind: SendType,
    pub version: i32,
    pub ip: String,
    pub computer_name: String,
    pub description: String,
    pub parameter1: i32,
    pub parameter2: i32,
    pub md5: String,
    pub manual_send: bool,
    pub respond_port: u16,
    /// Zeros in everything Ditto sends, and never looked at by it.
    pub extra: [u8; layout::EXTRA_LEN],
}

impl SendInfo {
    /// A record as the `CSendInfo` constructor leaves it, with its type set.
    pub fn new(kind: SendType) -> SendInfo {
        SendInfo {
            kind,
            version: PROTOCOL_VERSION,
            ip: String::new(),
            computer_name: String::new(),
            description: String::new(),
            parameter1: -1,
            parameter2: -1,
            md5: String::new(),
            manual_send: false,
            respond_port: 0,
            extra: [0; layout::EXTRA_LEN],
        }
    }

    /// The 360 bytes Ditto has in memory for this record.
    pub fn encode(&self) -> [u8; SEND_INFO_LEN] {
        use layout::*;
        let mut out = [0u8; SEND_INFO_LEN];
        out[SIZE..SIZE + 4].copy_from_slice(&(SEND_INFO_LEN as i32).to_le_bytes());
        out[TYPE..TYPE + 4].copy_from_slice(&(self.kind as i32).to_le_bytes());
        out[VERSION..VERSION + 4].copy_from_slice(&self.version.to_le_bytes());
        put_text(&mut out[IP..IP + IP_LEN], &self.ip);
        put_text(&mut out[COMPUTER_NAME..COMPUTER_NAME + COMPUTER_NAME_LEN], &self.computer_name);
        put_text(&mut out[DESCRIPTION..DESCRIPTION + DESCRIPTION_LEN], &self.description);
        out[PARAMETER_1..PARAMETER_1 + 4].copy_from_slice(&self.parameter1.to_le_bytes());
        out[PARAMETER_2..PARAMETER_2 + 4].copy_from_slice(&self.parameter2.to_le_bytes());
        // Ditto copies the 32 hexadecimal digits with strncpy: this one member has no NUL.
        let md5 = self.md5.as_bytes();
        let len = md5.len().min(MD5_LEN);
        out[MD5..MD5 + len].copy_from_slice(&md5[..len]);
        out[MANUAL_SEND] = u8::from(self.manual_send);
        out[RESPOND_PORT..RESPOND_PORT + 2].copy_from_slice(&self.respond_port.to_le_bytes());
        out[EXTRA..EXTRA + EXTRA_LEN].copy_from_slice(&self.extra);
        out
    }

    /// Read a record from what a 508-byte message decrypted to.
    ///
    /// Like `CRecieveSocket::RecieveCSendInfo`, this takes the first 360 bytes, treats missing
    /// ones as zero and then insists that `m_nSize` is 360. Ditto does not look at the version.
    pub fn decode(bytes: &[u8]) -> Result<SendInfo, NetError> {
        use layout::*;
        let mut record = [0u8; SEND_INFO_LEN];
        let len = bytes.len().min(SEND_INFO_LEN);
        record[..len].copy_from_slice(&bytes[..len]);
        let i32_at = |offset: usize| i32::from_le_bytes([record[offset], record[offset + 1], record[offset + 2], record[offset + 3]]);
        let size = i32_at(SIZE);
        if size != SEND_INFO_LEN as i32 {
            return Err(NetError::Protocol(format!("the record says it is {size} bytes long, not {SEND_INFO_LEN}")));
        }
        let kind = i32_at(TYPE);
        let kind = SendType::from_wire(kind).ok_or_else(|| NetError::Protocol(format!("unknown action type {kind}")))?;
        Ok(SendInfo {
            kind,
            version: i32_at(VERSION),
            ip: get_text(&record[IP..IP + IP_LEN]),
            computer_name: get_text(&record[COMPUTER_NAME..COMPUTER_NAME + COMPUTER_NAME_LEN]),
            description: get_text(&record[DESCRIPTION..DESCRIPTION + DESCRIPTION_LEN]),
            parameter1: i32_at(PARAMETER_1),
            parameter2: i32_at(PARAMETER_2),
            md5: get_text(&record[MD5..MD5 + MD5_LEN]),
            manual_send: record[MANUAL_SEND] != 0,
            respond_port: u16::from_le_bytes([record[RESPOND_PORT], record[RESPOND_PORT + 1]]),
            extra: std::array::from_fn(|i| record[EXTRA + i]),
        })
    }
}

/// What is left of a description after Ditto has put it into `m_cDesc` (with `strncpy`, which
/// may cut through a character) and it has been read again.
pub(crate) fn cut_by_ditto(text: &str) -> String {
    let bytes = text.as_bytes();
    get_text(&bytes[..bytes.len().min(layout::DESCRIPTION_LEN - 1)])
}

/// Copy text into a `CHAR[n]` member: at most `n - 1` bytes, then zeros.
///
/// Ditto cuts with `strncpy`, which can split a character in two; this cuts before it.
fn put_text(field: &mut [u8], text: &str) {
    let mut len = text.len().min(field.len() - 1);
    while !text.is_char_boundary(len) {
        len -= 1;
    }
    // Ditto's text never holds a NUL; if ours does, the receiver stops reading there anyway.
    let len = text.as_bytes()[..len].iter().position(|&b| b == 0).unwrap_or(len);
    field[..len].copy_from_slice(&text.as_bytes()[..len]);
}

/// Read the text of a `CHAR[n]` member: up to the first NUL, or all of it.
fn get_text(field: &[u8]) -> String {
    let field = &field[..field.iter().position(|&b| b == 0).unwrap_or(field.len())];
    match std::str::from_utf8(field) {
        Ok(text) => text.to_string(),
        // A character Ditto cut in two at the end of the member is dropped; anything else
        // that is not UTF-8 becomes a replacement character.
        Err(e) if e.error_len().is_none() => String::from_utf8_lossy(&field[..e.valid_up_to()]).into_owned(),
        Err(_) => String::from_utf8_lossy(field).into_owned(),
    }
}

/// The name Ditto would send for this computer: `GetComputerName()` in upper case, which is
/// at most 15 characters. Ours comes from the host name, without its domain.
pub fn computer_name(host_name: &str) -> String {
    let label = host_name.trim().split('.').next().unwrap_or_default();
    let mut name = label.to_uppercase();
    let mut len = name.len().min(layout::COMPUTER_NAME_LEN - 1);
    while !name.is_char_boundary(len) {
        len -= 1;
    }
    name.truncate(len);
    if name.is_empty() { "DITTO-RS".to_string() } else { name }
}

/// What goes into `m_respondPort` (`CClient::SendItem`): the sender's own port, but only when
/// it or the port being connected to is not the default.
pub fn respond_port(own_port: u16, connection_port: u16) -> u16 {
    if own_port != DEFAULT_PORT || connection_port != DEFAULT_PORT { own_port } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SendInfo {
        SendInfo {
            ip: "192.168.1.23".into(),
            computer_name: "OFFICE-PC".into(),
            description: "Hello from Ditto".into(),
            manual_send: true,
            ..SendInfo::new(SendType::Start)
        }
    }

    #[test]
    fn the_record_is_laid_out_as_msvc_lays_out_csendinfo() {
        use layout::*;
        // The record layout clang prints for x86_64-pc-windows-msvc and i686-pc-windows-msvc.
        assert_eq!(
            [SIZE, TYPE, VERSION, IP, COMPUTER_NAME, DESCRIPTION, PARAMETER_1, PARAMETER_2, MD5, MANUAL_SEND, RESPOND_PORT, EXTRA],
            [0, 4, 8, 12, 32, 48, 300, 304, 308, 340, 342, 344]
        );
        assert_eq!(SEND_INFO_LEN, 360);
        assert_eq!(ENCRYPTED_SEND_INFO_LEN, 508);
        // Members follow each other without gaps, except where the compiler pads.
        assert_eq!(IP + IP_LEN, COMPUTER_NAME);
        assert_eq!(COMPUTER_NAME + COMPUTER_NAME_LEN, DESCRIPTION);
        assert_eq!(DESCRIPTION + DESCRIPTION_LEN + 2, PARAMETER_1);
        assert_eq!(MD5 + MD5_LEN, MANUAL_SEND);
        assert_eq!(MANUAL_SEND + 1 + 1, RESPOND_PORT);
        assert_eq!(EXTRA + EXTRA_LEN + 1, SEND_INFO_LEN);

        let info = SendInfo {
            parameter1: 0x0102_0304,
            parameter2: -2,
            md5: "0123456789abcdef0123456789abcdef".into(),
            respond_port: 23444,
            ..sample()
        };
        let bytes = info.encode();
        assert_eq!(&bytes[0..4], &[0x68, 0x01, 0, 0], "m_nSize = 360, little-endian");
        assert_eq!(&bytes[4..8], &[0, 0, 0, 0], "START");
        assert_eq!(&bytes[8..12], &[1, 0, 0, 0], "m_nVersion");
        assert_eq!(&bytes[12..24], b"192.168.1.23");
        assert_eq!(&bytes[24..32], &[0; 8]);
        assert_eq!(&bytes[32..41], b"OFFICE-PC");
        assert_eq!(&bytes[41..48], &[0; 7]);
        assert_eq!(&bytes[48..64], b"Hello from Ditto");
        assert!(bytes[64..300].iter().all(|&b| b == 0), "the rest of m_cDesc and its padding");
        assert_eq!(&bytes[300..304], &[4, 3, 2, 1]);
        assert_eq!(&bytes[304..308], &[0xfe, 0xff, 0xff, 0xff]);
        assert_eq!(&bytes[308..340], b"0123456789abcdef0123456789abcdef");
        assert_eq!(bytes[340], 1);
        assert_eq!(bytes[341], 0, "padding");
        assert_eq!(&bytes[342..344], &23444u16.to_le_bytes());
        assert!(bytes[344..360].iter().all(|&b| b == 0), "m_cExtra and the last padding byte");
        assert_eq!(SendInfo::decode(&bytes).unwrap(), info);
    }

    #[test]
    fn a_new_record_is_what_the_constructor_makes() {
        let bytes = SendInfo::new(SendType::Exit).encode();
        let mut expected = [0u8; SEND_INFO_LEN];
        expected[0..4].copy_from_slice(&360i32.to_le_bytes());
        expected[4..8].copy_from_slice(&5i32.to_le_bytes());
        expected[8..12].copy_from_slice(&1i32.to_le_bytes());
        expected[300..308].copy_from_slice(&[0xff; 8]);
        assert_eq!(bytes, expected);
    }

    #[test]
    fn every_type_survives_the_round_trip() {
        for (kind, value) in [
            (SendType::Start, 0),
            (SendType::Data, 1),
            (SendType::DataStart, 2),
            (SendType::DataEnd, 3),
            (SendType::End, 4),
            (SendType::Exit, 5),
            (SendType::RequestFiles, 6),
        ] {
            let bytes = SendInfo::new(kind).encode();
            assert_eq!(bytes[4..8], i32::to_le_bytes(value));
            assert_eq!(SendInfo::decode(&bytes).unwrap().kind, kind);
        }
    }

    #[test]
    fn text_is_cut_to_fit_without_splitting_a_character() {
        let long = format!("{}é and more", "x".repeat(248));
        let info = SendInfo { description: long, computer_name: "ÄÄÄÄÄÄÄÄÄ".into(), ip: "1".repeat(40), ..SendInfo::new(SendType::Start) };
        let bytes = info.encode();
        // 248 bytes fit, the two-byte é would end at byte 250, where the NUL has to be.
        assert_eq!(&bytes[48..296], "x".repeat(248).as_bytes());
        assert_eq!(&bytes[296..300], &[0, 0, 0, 0]);
        // Nine two-byte letters are 18 bytes: seven fit in the 15 that are allowed.
        assert_eq!(&bytes[32..46], "ÄÄÄÄÄÄÄ".as_bytes());
        assert_eq!(&bytes[46..48], &[0, 0]);
        assert_eq!(&bytes[12..31], "1".repeat(19).as_bytes());
        assert_eq!(bytes[31], 0);
        let back = SendInfo::decode(&bytes).unwrap();
        assert_eq!(back.description, "x".repeat(248));
        assert_eq!(back.computer_name, "ÄÄÄÄÄÄÄ");
        assert_eq!(back.ip, "1".repeat(19));
    }

    #[test]
    fn text_cut_in_the_middle_of_a_character_by_ditto_is_read_cleanly() {
        let mut bytes = sample().encode();
        // Ditto's strncpy puts the first byte of é at 248 and the NUL at 249.
        let cut = format!("{}é", "y".repeat(248));
        bytes[48..297].copy_from_slice(&cut.as_bytes()[..249]);
        bytes[297] = 0;
        assert_eq!(SendInfo::decode(&bytes).unwrap().description, "y".repeat(248));
        // Text that is not UTF-8 at all does not stop the record from being read.
        bytes[48..52].copy_from_slice(&[0xff, 0xfe, b'a', 0]);
        assert_eq!(SendInfo::decode(&bytes).unwrap().description, "\u{fffd}\u{fffd}a");
        // A member without a NUL ends at its last byte, not in the next member.
        bytes[12..32].copy_from_slice(&[b'9'; 20]);
        assert_eq!(SendInfo::decode(&bytes).unwrap().ip, "9".repeat(20));
    }

    #[test]
    fn a_nul_in_our_text_ends_it() {
        let info = SendInfo { description: "ab\0cd".into(), ..SendInfo::new(SendType::Start) };
        let bytes = info.encode();
        assert_eq!(&bytes[48..54], &[b'a', b'b', 0, 0, 0, 0]);
    }

    #[test]
    fn records_that_are_not_csendinfo_are_refused() {
        let good = sample().encode();
        let mut wrong_size = good;
        wrong_size[0] = 0x67;
        assert!(SendInfo::decode(&wrong_size).is_err());
        for kind in [7i32, -1, 100, i32::MAX, i32::MIN] {
            let mut unknown = good;
            unknown[4..8].copy_from_slice(&kind.to_le_bytes());
            assert!(SendInfo::decode(&unknown).is_err(), "type {kind}");
        }
        assert!(SendInfo::decode(&[]).is_err());
        assert!(SendInfo::decode(&[0u8; 360]).is_err());
        assert!(SendInfo::decode(&[0xffu8; 360]).is_err());
        // The version is not checked by Ditto, so it is not checked here.
        let mut other_version = good;
        other_version[8] = 9;
        assert_eq!(SendInfo::decode(&other_version).unwrap().version, 9);
    }

    #[test]
    fn short_and_long_records_are_read_as_ditto_reads_them() {
        let good = sample().encode();
        // A 508-byte message decrypts to 352..=367 bytes; Ditto copies 360 out of a zeroed buffer.
        assert_eq!(SendInfo::decode(&good[..352]).unwrap(), sample());
        let mut longer = good.to_vec();
        longer.extend_from_slice(&[0xaa; 7]);
        assert_eq!(SendInfo::decode(&longer).unwrap(), sample());
        // Cut inside a member, its tail reads as empty.
        let cut = SendInfo::decode(&good[..50]).unwrap();
        assert_eq!(cut.description, "He");
        assert_eq!(cut.parameter1, 0);
        assert!(!cut.manual_send);
    }

    #[test]
    fn the_computer_name_is_made_the_way_ditto_expects_it() {
        assert_eq!(computer_name("kryns-mbp.local"), "KRYNS-MBP");
        assert_eq!(computer_name("DESKTOP-ABC1234"), "DESKTOP-ABC1234");
        assert_eq!(computer_name("a-very-long-host-name.example.org"), "A-VERY-LONG-HOS");
        assert_eq!(computer_name("büro-rechner-zwei"), "BÜRO-RECHNER-Z");
        assert_eq!(computer_name("  "), "DITTO-RS");
        assert_eq!(computer_name(".local"), "DITTO-RS");
        assert!(computer_name(&"ß".repeat(40)).len() <= 15);
    }

    #[test]
    fn the_respond_port_is_only_sent_when_a_port_is_not_the_default() {
        assert_eq!(respond_port(23443, 23443), 0);
        assert_eq!(respond_port(23444, 23443), 23444);
        assert_eq!(respond_port(23443, 5000), 23443);
        assert_eq!(respond_port(5000, 5000), 5000);
    }
}
