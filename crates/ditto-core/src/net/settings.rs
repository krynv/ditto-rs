//! The options of Ditto's Friends page (OptionFriends.cpp, FriendDetails.cpp, Options.cpp),
//! plus the few network options Ditto keeps among its advanced options.
//!
//! Two defaults differ from Ditto on purpose, because this opens a network port:
//! receiving is off until it is switched on (Ditto: on, except in its portable build), and
//! there is no password until one is entered (Ditto: "LetMeIn" for everybody). Without a
//! password nothing is sent and nothing is received.

use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};

use super::wire::DEFAULT_PORT;
use crate::i18n::{Message, mark};
use crate::settings::wildcard_match;

/// `MAX_SEND_CLIENTS`: the rows of Ditto's friends list.
pub const MAX_FRIENDS: usize = 15;
/// `MaxCustomFriends`: names kept from "Prompt For Name".
pub const MAX_CUSTOM_FRIENDS: usize = 99;
/// The most receive passwords that are tried: each try costs a key derivation, and a
/// sender without any of the passwords makes the receiver try them all.
pub const MAX_RECEIVE_PASSWORDS: usize = 16;

/// One row of the friends list (Ditto: `CSendClients`, "sendclient_ip_N" and so on).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Friend {
    /// "IP/Name": a computer name or an IPv4 address, optionally followed by `:port`.
    pub address: String,
    pub description: String,
    /// "Send All Copies to this friend".
    pub send_all: bool,
}

/// A name remembered by "Prompt For Name" with 'Add to "Send To" menu' ticked
/// (Ditto: `CustomSendToList2`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomFriend {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettings {
    /// At most [`MAX_FRIENDS`].
    pub friends: Vec<Friend>,
    /// At most [`MAX_CUSTOM_FRIENDS`].
    pub custom_friends: Vec<CustomFriend>,
    /// Receive clips from other computers: the opposite of Ditto's "Disable Receiving Clips",
    /// and off by default. While it is off no port is open.
    pub receive: bool,
    /// The port to listen on, and the port of a friend whose address names none
    /// (Ditto `SendRecvPort` = 23443).
    pub port: u16,
    /// The address to listen on; `*` is every address of this computer
    /// (Ditto `NetworkBindIPAddress` = `*`).
    pub bind_address: String,
    /// "Network Password" (Ditto `NetworkStringPassword`). Empty until the user enters one.
    pub password: String,
    /// "Receive Passwords": further passwords accepted from senders, separated by commas
    /// (Ditto `NetworkExtraPassword`).
    pub extra_passwords: String,
    /// "IP/Computer Names separated by commas": clips from these senders are also put on the
    /// clipboard (Ditto `ListToPutOnClipboard`). `*` and `?` are wildcards.
    pub put_on_clipboard: String,
    /// "Log Send Receive Commands" (Ditto `LogSendReceiveErrors`).
    pub log_send_receive: bool,
    /// Add "(COMPUTER)(address)" as a second line to the description of a received clip
    /// (Ditto `AppendRemoveComputerNameAndIPToDescription` = TRUE).
    pub append_sender_to_description: bool,
    /// Say so when a clip arrives that was sent by hand
    /// (Ditto `ShowMsgWhenReceivingManualSentClip` = TRUE).
    pub show_received_message: bool,
    /// "Remote Files": copied files are fetched from the address their clip came from ("Request
    /// using IP Address") and not from the computer by its name ("Request using Host Name",
    /// Ditto `RequestFilesUsingIP` = FALSE).
    pub request_files_using_ip: bool,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            friends: Vec::new(),
            custom_friends: Vec::new(),
            receive: false,
            port: DEFAULT_PORT,
            bind_address: "*".into(),
            password: String::new(),
            extra_passwords: String::new(),
            put_on_clipboard: String::new(),
            log_send_receive: false,
            append_sender_to_description: true,
            show_received_message: true,
            request_files_using_ip: false,
        }
    }
}

impl NetworkSettings {
    /// Bring a loaded or edited value into shape: rows without an address go, the lists are
    /// cut to Ditto's sizes, and a port of 0 becomes the default.
    pub fn normalize(&mut self) {
        for friend in &mut self.friends {
            friend.address = friend.address.trim().to_string();
            friend.description = friend.description.trim().to_string();
        }
        self.friends.retain(|f| !f.address.is_empty());
        self.friends.truncate(MAX_FRIENDS);
        for custom in &mut self.custom_friends {
            custom.name = custom.name.trim().to_string();
            custom.description = custom.description.trim().to_string();
        }
        self.custom_friends.retain(|c| !c.name.is_empty());
        self.custom_friends.truncate(MAX_CUSTOM_FRIENDS);
        if self.port == 0 {
            self.port = DEFAULT_PORT;
        }
        self.bind_address = self.bind_address.trim().to_string();
        if self.bind_address.is_empty() {
            self.bind_address = "*".into();
        }
    }

    /// Whether clips can be sent and received at all: only with a password.
    pub fn has_password(&self) -> bool {
        !self.password.is_empty()
    }

    /// The passwords a sender may use, in the order Ditto tries them: the network password,
    /// then the receive passwords.
    pub fn receive_passwords(&self) -> Vec<String> {
        let mut all = vec![self.password.clone()];
        for extra in self.extra_passwords.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            if all.len() > MAX_RECEIVE_PASSWORDS {
                break;
            }
            if !all.iter().any(|p| p == extra) {
                all.push(extra.to_string());
            }
        }
        all
    }

    /// The friends that get every copy ("Send All Copies").
    pub fn send_all_friends(&self) -> impl Iterator<Item = &Friend> {
        self.friends.iter().take(MAX_FRIENDS).filter(|f| f.send_all && !f.address.trim().is_empty())
    }

    /// The addresses of the computers the user has named: the friends, and the names kept from
    /// "Prompt For Name". Copied files are only exchanged with them.
    pub fn named(&self) -> impl Iterator<Item = &str> {
        let friends = self.friends.iter().take(MAX_FRIENDS).map(|f| f.address.trim());
        let custom = self.custom_friends.iter().take(MAX_CUSTOM_FRIENDS).map(|c| c.name.trim());
        friends.chain(custom).filter(|address| !address.is_empty())
    }

    /// Whether the user has named a computer by this address.
    pub fn names(&self, address: &str) -> bool {
        self.named().any(|named| named.eq_ignore_ascii_case(address.trim()))
    }

    /// Whether a clip from this sender also goes on the clipboard (`CServer::OnStart`): its
    /// address or its computer name matches an entry of the list.
    pub fn puts_on_clipboard(&self, ip: &str, computer_name: &str) -> bool {
        self.put_on_clipboard
            .split(',')
            .map(str::trim)
            .filter(|pattern| !pattern.is_empty())
            .any(|pattern| wildcard_match(pattern, ip) || wildcard_match(pattern, computer_name))
    }

    /// The address to bind the listening socket to.
    pub fn bind_ip(&self) -> Result<Ipv4Addr, Message> {
        match self.bind_address.trim() {
            "" | "*" => Ok(Ipv4Addr::UNSPECIFIED),
            other => other.parse().map_err(|_| Message::new(mark("“{address}” is not an IPv4 address (use * for every address of this computer)")).with("address", other)),
        }
    }

    /// Remember a name for the "Send To" menu (`CCustomFriendsHelper::Add`). A name that is
    /// already there only gets its description updated. Returns false when the list is full.
    pub fn remember_custom_friend(&mut self, name: &str, description: &str) -> bool {
        let (name, description) = (name.trim(), description.trim());
        if name.is_empty() {
            return false;
        }
        if let Some(known) = self.custom_friends.iter_mut().find(|c| c.name.eq_ignore_ascii_case(name)) {
            known.description = description.to_string();
            return true;
        }
        if self.custom_friends.len() >= MAX_CUSTOM_FRIENDS {
            return false;
        }
        self.custom_friends.push(CustomFriend { name: name.to_string(), description: description.to_string() });
        true
    }
}

/// How Ditto shows a friend in the "Send To" menu (`CQPasteWnd::SetSendToMenu`).
pub fn menu_label(address: &str, description: &str) -> String {
    if description.is_empty() { address.to_string() } else { format!("({address}) - {description}") }
}

/// Split a friend's address into host and port (`CClient::OpenConnection`): `host` uses
/// `default_port`, `host:port` its own. Ditto connects over IPv4 only, and so does this.
pub fn parse_address(address: &str, default_port: u16) -> Result<(String, u16), Message> {
    let address = address.trim();
    if address.is_empty() {
        return Err(Message::new(mark("Enter the name or the address of the other computer.")));
    }
    let mut parts = address.split(':');
    let host = parts.next().unwrap_or_default().trim();
    let port = parts.next();
    if parts.next().is_some() {
        return Err(Message::new(mark("“{address}” is not a name or an IPv4 address (IPv6 addresses are not supported).")).with("address", address));
    }
    if host.is_empty() || host.len() > 253 || host.chars().any(|c| c.is_whitespace() || c.is_control() || c == '/') {
        return Err(Message::new(mark("“{address}” is not the name or the address of a computer.")).with("address", address));
    }
    let port = match port.map(str::trim) {
        None => default_port,
        Some(text) => match text.parse::<u16>() {
            Ok(port) if port != 0 => port,
            _ => return Err(Message::new(mark("“{text}” is not a port number (1 to 65535).")).with("text", text)),
        },
    };
    Ok((host.to_string(), port))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn friend(address: &str, send_all: bool) -> Friend {
        Friend { address: address.into(), description: String::new(), send_all }
    }

    #[test]
    fn the_defaults_are_safe() {
        let s = NetworkSettings::default();
        assert!(!s.receive, "receiving has to be switched on");
        assert_eq!(s.password, "", "there is no built-in password");
        assert!(!s.has_password());
        assert!(s.friends.is_empty() && s.custom_friends.is_empty());
        assert_eq!(s.send_all_friends().count(), 0);
        assert!(!s.puts_on_clipboard("192.168.1.2", "PC"));
        // The rest is as in Ditto.
        assert_eq!(s.port, 23443);
        assert_eq!(s.bind_address, "*");
        assert!(!s.log_send_receive);
        assert!(s.append_sender_to_description);
        assert!(s.show_received_message);
        assert!(!s.request_files_using_ip, "\"Request using Host Name\"");
    }

    #[test]
    fn the_computers_the_user_has_named() {
        let mut s = NetworkSettings::default();
        assert_eq!(s.named().count(), 0);
        assert!(!s.names("") && !s.names("office-pc"));
        s.friends = vec![friend(" office-pc ", true), friend("", true), friend("10.0.0.7:5000", false)];
        s.custom_friends = vec![CustomFriend { name: "laptop.local".into(), description: String::new() }, CustomFriend::default()];
        assert_eq!(s.named().collect::<Vec<_>>(), vec!["office-pc", "10.0.0.7:5000", "laptop.local"]);
        assert!(s.names("OFFICE-PC") && s.names(" 10.0.0.7:5000 ") && s.names("laptop.local"));
        assert!(!s.names("10.0.0.7") && !s.names("office") && !s.names(""));
        // A sixteenth row of the friends list names nobody.
        s.friends = (0..40).map(|i| friend(&format!("pc-{i}"), true)).collect();
        assert!(s.names("pc-14") && !s.names("pc-15"));
    }

    #[test]
    fn the_friends_list_holds_fifteen_like_in_ditto() {
        let mut s = NetworkSettings { friends: (0..40).map(|i| friend(&format!("pc-{i}"), i % 2 == 0)).collect(), ..Default::default() };
        // Even before it is tidied, only the first fifteen can be sent to.
        assert!(s.send_all_friends().all(|f| f.address.trim_start_matches("pc-").parse::<u32>().unwrap() < 15));
        s.normalize();
        assert_eq!(s.friends.len(), MAX_FRIENDS);
        assert_eq!(s.friends[14].address, "pc-14");
        assert_eq!(s.send_all_friends().count(), 8);
    }

    #[test]
    fn rows_without_an_address_are_dropped() {
        let mut s = NetworkSettings {
            friends: vec![friend("  ", true), friend(" office-pc ", true), friend("", false)],
            custom_friends: vec![CustomFriend { name: " ".into(), description: "x".into() }, CustomFriend { name: " mac ".into(), description: " d ".into() }],
            port: 0,
            bind_address: "  ".into(),
            ..Default::default()
        };
        assert_eq!(s.send_all_friends().count(), 1);
        s.normalize();
        assert_eq!(s.friends, vec![friend("office-pc", true)]);
        assert_eq!(s.custom_friends, vec![CustomFriend { name: "mac".into(), description: "d".into() }]);
        assert_eq!(s.port, 23443);
        assert_eq!(s.bind_address, "*");
    }

    #[test]
    fn the_password_is_never_touched() {
        let mut s = NetworkSettings { password: "  spaces count  ".into(), ..Default::default() };
        s.normalize();
        assert_eq!(s.password, "  spaces count  ");
    }

    #[test]
    fn receive_passwords_follow_the_network_password() {
        let s = NetworkSettings { password: "main".into(), extra_passwords: " one, two ,,main, one ,three".into(), ..Default::default() };
        assert_eq!(s.receive_passwords(), vec!["main", "one", "two", "three"]);
        let none = NetworkSettings::default();
        assert_eq!(none.receive_passwords(), vec![""]);
        // However many are entered, the number that is tried stays small.
        let many = NetworkSettings { password: "main".into(), extra_passwords: (0..500).map(|i| format!("p{i}")).collect::<Vec<_>>().join(","), ..Default::default() };
        assert_eq!(many.receive_passwords().len(), 1 + MAX_RECEIVE_PASSWORDS);
    }

    #[test]
    fn senders_on_the_clipboard_list_are_matched_by_address_or_name() {
        let s = NetworkSettings { put_on_clipboard: "192.168.1.*, office-pc ,,LAPTOP?".into(), ..Default::default() };
        assert!(s.puts_on_clipboard("192.168.1.77", "WHOEVER"));
        assert!(s.puts_on_clipboard("10.0.0.1", "OFFICE-PC"), "names are compared without regard to case");
        assert!(s.puts_on_clipboard("10.0.0.1", "LAPTOP2"));
        assert!(!s.puts_on_clipboard("10.0.0.1", "LAPTOP"));
        assert!(!s.puts_on_clipboard("192.168.2.77", "OTHER"));
        assert!(!s.puts_on_clipboard("", ""));
        assert!(NetworkSettings { put_on_clipboard: "*".into(), ..Default::default() }.puts_on_clipboard("1.2.3.4", ""));
    }

    #[test]
    fn the_address_to_listen_on() {
        let mut s = NetworkSettings::default();
        assert_eq!(s.bind_ip(), Ok(Ipv4Addr::UNSPECIFIED));
        s.bind_address = "192.168.1.20".into();
        assert_eq!(s.bind_ip(), Ok(Ipv4Addr::new(192, 168, 1, 20)));
        s.bind_address = "127.0.0.1".into();
        assert_eq!(s.bind_ip(), Ok(Ipv4Addr::LOCALHOST));
        for bad in ["localhost", "::1", "300.1.1.1", "1.2.3"] {
            s.bind_address = bad.into();
            assert!(s.bind_ip().is_err(), "{bad}");
        }
    }

    #[test]
    fn custom_friends_are_remembered_up_to_ninety_nine() {
        let mut s = NetworkSettings::default();
        assert!(s.remember_custom_friend(" build-server ", "the build machine"));
        assert!(s.remember_custom_friend("BUILD-SERVER", "renamed"), "the same name again");
        assert_eq!(s.custom_friends, vec![CustomFriend { name: "build-server".into(), description: "renamed".into() }]);
        assert!(!s.remember_custom_friend("  ", "nothing"));
        for i in 0..200 {
            s.remember_custom_friend(&format!("pc-{i}"), "");
        }
        assert_eq!(s.custom_friends.len(), MAX_CUSTOM_FRIENDS);
        assert!(!s.remember_custom_friend("one-too-many", ""));
        assert!(s.remember_custom_friend("pc-3", "known names can still be updated"));
    }

    #[test]
    fn labels_are_those_of_dittos_send_to_menu() {
        assert_eq!(menu_label("192.168.1.5", ""), "192.168.1.5");
        assert_eq!(menu_label("192.168.1.5", "Office PC"), "(192.168.1.5) - Office PC");
    }

    #[test]
    fn addresses_are_a_host_with_an_optional_port() {
        assert_eq!(parse_address("192.168.1.5", 23443), Ok(("192.168.1.5".to_string(), 23443)));
        assert_eq!(parse_address(" office-pc.local ", 5000), Ok(("office-pc.local".to_string(), 5000)));
        assert_eq!(parse_address("office-pc:23444", 23443), Ok(("office-pc".to_string(), 23444)));
        assert_eq!(parse_address("10.0.0.7 : 80", 23443), Ok(("10.0.0.7".to_string(), 80)));
        for bad in ["", "   ", ":80", "pc:", "pc:0", "pc:port", "pc:70000", "pc:-1", "::1", "fe80::1:23443", "two words", "a/b", "tab\there"] {
            assert!(parse_address(bad, 23443).is_err(), "{bad:?} was accepted");
        }
        assert!(parse_address(&"x".repeat(254), 23443).is_err());
    }

    #[test]
    fn old_settings_files_load_with_the_defaults() {
        let s: NetworkSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, NetworkSettings::default());
        let partial: NetworkSettings = serde_json::from_str(r#"{"receive": true, "friends": [{"address": "pc"}], "something_new": 1}"#).unwrap();
        assert!(partial.receive);
        assert_eq!(partial.friends, vec![friend("pc", false)]);
        assert_eq!(partial.port, 23443);
        let back: NetworkSettings = serde_json::from_str(&serde_json::to_string(&partial).unwrap()).unwrap();
        assert_eq!(back, partial);
    }
}
