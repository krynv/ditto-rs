//! Custom formats on macOS: types of the general pasteboard.

use ditto_core::model::ClipFormat;
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::NSPasteboard;
use objc2_foundation::NSString;

use super::{FormatSource, Found, clipboard_text};
use crate::Result;

pub struct Native {
    pasteboard: Retained<NSPasteboard>,
}

impl Native {
    pub fn open() -> Result<Native> {
        Ok(Native { pasteboard: NSPasteboard::generalPasteboard() })
    }
}

impl FormatSource for Native {
    fn stamp(&mut self) -> Result<u64> {
        Ok(self.pasteboard.changeCount() as u64)
    }

    fn names(&mut self) -> Result<Vec<String>> {
        Ok(autoreleasepool(|_| self.pasteboard.types().map(|types| types.iter().map(|name| name.to_string()).collect()).unwrap_or_default()))
    }

    fn read(&mut self, name: &str, limit: usize) -> Result<Found> {
        Ok(autoreleasepool(|_| match self.pasteboard.dataForType(&NSString::from_str(name)) {
            None => Found::Nothing,
            // Looked at before it is copied.
            Some(data) if data.length() > limit => Found::TooLarge(data.length() as u64),
            Some(data) => Found::Data(data.to_vec()),
        }))
    }

    fn text(&mut self) -> Option<String> {
        clipboard_text()
    }
}

/// The formats go on the pasteboard with everything else: there is nothing to add to it.
pub fn add(_: &[ClipFormat]) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use objc2_foundation::{NSArray, NSData};

    use super::*;

    /// Not the clipboard: a pasteboard of this test's own, with a unique name, that is gone
    /// when the test ends. Run by hand: cargo test -p ditto-platform private_pasteboard -- --ignored
    #[test]
    #[ignore = "asks the system for a pasteboard (one of its own, never the clipboard)"]
    fn a_private_pasteboard_is_listed_and_read() {
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        assert_ne!(pasteboard.name().to_string(), "Apple CFPasteboard general");
        let mut native = Native { pasteboard: pasteboard.clone() };
        assert!(native.names().unwrap().is_empty());
        assert_eq!(native.read("com.example.one", 10).unwrap(), Found::Nothing);

        let put = |types: &[(&str, &[u8])]| {
            let names: Vec<Retained<NSString>> = types.iter().map(|(name, _)| NSString::from_str(name)).collect();
            // SAFETY: no owner is given, so there is none to be of the wrong type.
            unsafe { pasteboard.declareTypes_owner(&NSArray::from_retained_slice(&names), None) };
            for (name, (_, data)) in names.iter().zip(types) {
                assert!(pasteboard.setData_forType(Some(&NSData::with_bytes(data)), name));
            }
        };
        put(&[("com.example.one", &[1, 2, 3]), ("com.example.empty", &[]), ("XML Spreadsheet", b"<xml>")]);
        let names = native.names().unwrap();
        assert!(names.iter().any(|name| name == "com.example.one") && names.iter().any(|name| name == "XML Spreadsheet"), "{names:?}");
        assert_eq!(native.read("com.example.one", 3).unwrap(), Found::Data(vec![1, 2, 3]));
        assert_eq!(native.read("com.example.one", 2).unwrap(), Found::TooLarge(3));
        assert_eq!(native.read("com.example.empty", 10).unwrap(), Found::Data(Vec::new()));
        assert_eq!(native.read("com.example.two", 10).unwrap(), Found::Nothing);
        // A name that is no name finds nothing and does no harm.
        for name in ["", " ", "\u{0}", "a,b", "日本語"] {
            assert_eq!(native.read(name, 10).unwrap(), Found::Nothing, "{name:?}");
        }

        // Reading changes nothing; another copy is told by the stamp.
        let before = native.stamp().unwrap();
        native.names().unwrap();
        native.read("com.example.one", 10).unwrap();
        assert_eq!(native.stamp().unwrap(), before);
        put(&[("com.example.one", &[1, 2, 3])]);
        assert_ne!(native.stamp().unwrap(), before);

        // The limit is looked at before anything is copied.
        let large = vec![7u8; 5 << 20];
        put(&[("com.example.large", &large)]);
        assert_eq!(native.read("com.example.large", (5 << 20) - 1).unwrap(), Found::TooLarge(5 << 20));
        assert_eq!(native.read("com.example.large", 5 << 20).unwrap(), Found::Data(large));
        pasteboard.clearContents();
        // SAFETY: the pasteboard is this test's own and is not used any more.
        let _: () = unsafe { objc2::msg_send![&*pasteboard, releaseGlobally] };
    }
}
