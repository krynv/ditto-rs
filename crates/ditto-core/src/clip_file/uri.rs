//! File names for SQLite in the form of a URI, which is how it is told to leave everything beside
//! the file alone (https://www.sqlite.org/uri.html).

use std::fmt::Write;
use std::path::Path;

/// `path` as a URI with `parameters` ("mode=ro&immutable=1").
pub(super) fn sqlite_uri(path: &Path, parameters: &str) -> std::io::Result<String> {
    let path = std::path::absolute(path)?;
    #[cfg(unix)]
    let uri = {
        use std::os::unix::ffi::OsStrExt;
        uri(path.as_os_str().as_bytes(), parameters)
    };
    #[cfg(not(unix))]
    let uri = uri(windows_path(&path.to_string_lossy()).as_bytes(), parameters);
    Ok(uri)
}

/// Every byte that could mean something in a URI is escaped; SQLite turns it back.
fn uri(path: &[u8], parameters: &str) -> String {
    let mut out = String::from("file://");
    if !path.starts_with(b"/") {
        out.push('/');
    }
    for &byte in path {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b':' | b'.' | b'-' | b'_' | b'~' => out.push(char::from(byte)),
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out.push('?');
    out.push_str(parameters);
    out
}

/// A Windows path as SQLite takes it in a URI: with slashes, and without the prefix that stands
/// for "as it is" (`\\?\C:\clips.dto`, `\\?\UNC\server\share\clips.dto`).
#[cfg(any(not(unix), test))]
fn windows_path(path: &str) -> String {
    let path = match (path.strip_prefix(r"\\?\UNC\"), path.strip_prefix(r"\\?\")) {
        (Some(share), _) => format!(r"\\{share}"),
        (None, Some(plain)) => plain.to_string(),
        (None, None) => path.to_string(),
    };
    path.replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_becomes_a_uri_that_means_the_same_file() {
        assert_eq!(uri(b"/home/alex/clips.dto", "mode=ro&immutable=1"), "file:///home/alex/clips.dto?mode=ro&immutable=1");
        // What would end the path, start a parameter or be taken for an escape.
        assert_eq!(uri(b"/a b/100%?mode=rwc&x#y.dto", "mode=ro"), "file:///a%20b/100%25%3Fmode%3Drwc%26x%23y.dto?mode=ro");
        assert_eq!(uri("/Überlegungen/✓.dto".as_bytes(), "mode=ro"), "file:///%C3%9Cberlegungen/%E2%9C%93.dto?mode=ro");
        assert_eq!(uri(&[b'/', 0xff, b'\\'], "mode=ro"), "file:///%FF%5C?mode=ro");
    }

    #[test]
    fn windows_paths_become_uris_too() {
        let of = |path: &str| uri(windows_path(path).as_bytes(), "mode=ro");
        assert_eq!(of(r"C:\Users\alex\My Clips\a.dto"), "file:///C:/Users/alex/My%20Clips/a.dto?mode=ro");
        assert_eq!(of(r"\\server\share\a.dto"), "file:////server/share/a.dto?mode=ro");
        assert_eq!(of(r"\\?\C:\clips.dto"), "file:///C:/clips.dto?mode=ro");
        assert_eq!(of(r"\\?\UNC\server\share\a.dto"), "file:////server/share/a.dto?mode=ro");
        assert_eq!(of("D:/forward/a.dto"), "file:///D:/forward/a.dto?mode=ro");
    }

    #[test]
    fn a_relative_path_is_made_absolute() {
        let here = std::env::current_dir().unwrap();
        let expected = sqlite_uri(&here.join("clips.dto"), "mode=ro").unwrap();
        assert_eq!(sqlite_uri(Path::new("clips.dto"), "mode=ro").unwrap(), expected);
        assert!(sqlite_uri(Path::new(""), "mode=ro").is_err());
    }
}
