//! Opening a file in another program of this computer (Ditto: `ShellExecuteEx` with "open").
//!
//! The program is started directly with the path as its one argument. No shell is involved.

use std::io;
use std::path::Path;

/// Open a file in a program, or in the one the system has for such files if `program` is empty. The
/// program is not waited for.
pub fn open(program: &str, file: &Path) -> io::Result<()> {
    imp::open(program.trim(), file)
}

/// Open a web page in the browser of the system (Ditto: `CHyperLink::GotoURL`, which hands it to
/// `ShellExecute` as a file is). Only a link to a web page is opened: nothing else is started this way.
pub fn open_link(url: &str) -> io::Result<()> {
    if !is_web_page(url) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("not a link to a web page: {url}")));
    }
    imp::open("", Path::new(url))
}

fn is_web_page(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://")) && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

#[cfg(not(windows))]
fn start(command: &[&std::ffi::OsStr]) -> io::Result<()> {
    use std::process::{Command, Stdio};
    let mut child = Command::new(command[0]).args(&command[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    // Waited for in the background, or it stays behind as a defunct process when it ends.
    std::thread::Builder::new().name("other-program".into()).spawn(move || {
        let _ = child.wait();
    })?;
    Ok(())
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::OsStr;
    use std::io;
    use std::path::Path;

    /// An application is a folder, which cannot be run: the system's `open` opens the file in it.
    pub(super) fn command<'a>(program: &'a str, file: &'a Path) -> Vec<&'a OsStr> {
        let open = OsStr::new("/usr/bin/open");
        if program.is_empty() {
            vec![open, file.as_os_str()]
        } else if program.trim_end_matches('/').to_lowercase().ends_with(".app") && Path::new(program).is_dir() {
            vec![open, OsStr::new("-a"), OsStr::new(program), file.as_os_str()]
        } else {
            vec![OsStr::new(program), file.as_os_str()]
        }
    }

    pub fn open(program: &str, file: &Path) -> io::Result<()> {
        super::start(&command(program, file))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use std::ffi::OsStr;
    use std::io;
    use std::path::Path;

    pub(super) fn command<'a>(program: &'a str, file: &'a Path) -> Vec<&'a OsStr> {
        vec![OsStr::new(if program.is_empty() { "xdg-open" } else { program }), file.as_os_str()]
    }

    pub fn open(program: &str, file: &Path) -> io::Result<()> {
        super::start(&command(program, file))
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::null;

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(window: *const core::ffi::c_void, verb: *const u16, file: *const u16, parameters: *const u16, folder: *const u16, show: i32) -> isize;
    }
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *const core::ffi::c_void, model: u32) -> i32;
        fn CoUninitialize();
    }

    const SW_SHOWNORMAL: i32 = 1;
    /// `COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE`, as Microsoft asks for it here.
    const APARTMENT: u32 = 0x2 | 0x4;

    /// As a parameter a path is in quotation marks, which no path has in it: it may have spaces.
    pub(super) fn quoted(file: &Path) -> Vec<u16> {
        let mark = std::iter::once(u16::from(b'"'));
        mark.clone().chain(file.as_os_str().encode_wide()).chain(mark).chain(std::iter::once(0)).collect()
    }

    pub fn open(program: &str, file: &Path) -> io::Result<()> {
        let wide = |text: &str| text.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let path: Vec<u16> = file.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let (verb, program, parameter) = (wide("open"), (!program.is_empty()).then(|| wide(program)), quoted(file));
        let (what, with) = match &program {
            Some(program) => (program.as_ptr(), parameter.as_ptr()),
            None => (path.as_ptr(), null()),
        };
        // What opens a file can be an extension of the Explorer, which needs COM.
        // SAFETY: every text ends in a NUL and lives until the call is over, and COM is let go of as
        // often as it was taken.
        let result = unsafe {
            let com = CoInitializeEx(null(), APARTMENT) >= 0;
            let result = ShellExecuteW(null(), verb.as_ptr(), what, with, null(), SW_SHOWNORMAL);
            if com {
                CoUninitialize();
            }
            result
        };
        // "If the function succeeds, it returns a value greater than 32."
        if result > 32 { Ok(()) } else { Err(io::Error::from_raw_os_error(result as i32)) }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(not(windows))]
    use super::*;

    #[cfg(not(windows))]
    fn words(program: &str, file: &str) -> Vec<String> {
        imp::command(program, Path::new(file)).into_iter().map(|w| w.to_string_lossy().into_owned()).collect()
    }

    /// Only what is refused is tried here: a link that is opened would open a browser.
    #[test]
    fn only_a_link_to_a_web_page_is_opened() {
        for page in ["https://github.com/krynv/ditto-rs#readme", "HTTP://example.org/a?b=c"] {
            assert!(super::is_web_page(page), "{page}");
        }
        for other in ["file:///etc/passwd", "/usr/bin/vim", "C:\\Windows\\notepad.exe", "javascript:alert(1)", "https://a b", "https://a\nb", "", "https:"] {
            assert!(!super::is_web_page(other), "{other}");
            assert_eq!(super::open_link(other).unwrap_err().kind(), std::io::ErrorKind::InvalidInput, "{other}");
        }
        // It is handed to the system as a file would be, and the system's own program opens it.
        #[cfg(target_os = "macos")]
        assert_eq!(words("", "https://github.com/krynv/ditto-rs#readme"), ["/usr/bin/open", "https://github.com/krynv/ditto-rs#readme"]);
        #[cfg(all(unix, not(target_os = "macos")))]
        assert_eq!(words("", "https://github.com/krynv/ditto-rs#readme"), ["xdg-open", "https://github.com/krynv/ditto-rs#readme"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_application_is_opened_and_a_program_is_run() {
        let file = "/tmp/Edit Clips/EditClip_1.txt";
        assert_eq!(words("", file), ["/usr/bin/open", file]);
        assert_eq!(words("/usr/bin/vim", file), ["/usr/bin/vim", file]);
        for app in ["/System/Applications/TextEdit.app", "/System/Applications/TextEdit.app/"] {
            assert_eq!(words(app, file), ["/usr/bin/open", "-a", app, file]);
        }
        // What only has such a name is run as it is.
        assert_eq!(words("/no/such/Thing.app", file), ["/no/such/Thing.app", file]);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn a_program_is_run_and_the_system_is_asked_without_one() {
        let file = "/tmp/Edit Clips/EditClip_1.txt";
        assert_eq!(words("", file), ["xdg-open", file]);
        assert_eq!(words("/usr/bin/gimp", file), ["/usr/bin/gimp", file]);
    }

    #[cfg(windows)]
    #[test]
    fn a_path_with_spaces_is_one_parameter() {
        let text = String::from_utf16(&super::imp::quoted(std::path::Path::new("C:\\Edit Clips\\EditClip_1.txt"))).unwrap();
        assert_eq!(text, "\"C:\\Edit Clips\\EditClip_1.txt\"\0");
    }

    /// A program that is there is started with the file; one that is not is no success.
    #[cfg(unix)]
    #[test]
    fn a_program_gets_the_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ditto rs programs {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (script, file, told) = (dir.join("editor of mine"), dir.join("EditClip_1.txt"), dir.join("told"));
        std::fs::write(&script, "#!/bin/sh\nprintf '%s|' \"$#\" \"$1\" > \"$(dirname \"$0\")/told.part\"\nmv \"$(dirname \"$0\")/told.part\" \"$(dirname \"$0\")/told\"\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(&file, "$(touch oops); text").unwrap();
        open(&format!(" {} ", script.display()), &file).unwrap();
        for _ in 0..100 {
            if told.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let heard = std::fs::read_to_string(&told).unwrap_or_default();
        assert!(open("/no/such/program", &file).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(heard, format!("1|{}|", file.display()));
    }
}
