//! Dragging on macOS: a dragging session of AppKit, with a pasteboard item for each file and what
//! else there is in the first of them.

use std::cell::RefCell;
use std::ffi::c_void;

use ditto_core::custom_formats::{self, System};
use ditto_core::model::formats;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{NSObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource, NSEvent, NSEventType, NSImage, NSPasteboard, NSPasteboardItem,
    NSPasteboardItemDataProvider, NSPasteboardType, NSPasteboardWriting, NSView, NSWindow,
};
use objc2_foundation::{NSArray, NSData, NSObjectProtocol, NSPoint, NSProcessInfo, NSRect, NSSize, NSString, NSURL};

use super::{BUTTON_IS_UP, Drag, Source, lines};
use crate::{PlatformError, Result};

const TEXT: &str = "public.utf8-plain-text";
const HTML: &str = "public.html";
const RTF: &str = "public.rtf";
const PNG: &str = "public.png";
const TIFF: &str = "public.tiff";
const FILE: &str = "public.file-url";

/// The picture under the pointer: AppKit's own for several documents.
const IMAGE: &str = "NSMultipleDocuments";
const IMAGE_SIZE: f64 = 32.0;

fn failed(what: &'static str) -> PlatformError {
    PlatformError::Unsupported(what)
}

/// The types a format is offered as.
fn types_of(format: &str) -> Vec<&str> {
    match format {
        formats::TEXT => vec![TEXT],
        formats::HTML => vec![HTML],
        formats::RTF => vec![RTF],
        // Most programs take either, older ones only the second.
        formats::PNG => vec![PNG, TIFF],
        formats::FILES => vec![FILE],
        own => vec![own].into_iter().filter(|name| custom_formats::check(System::MacOs, name).is_ok()).collect(),
    }
}

/// The format a type is made of.
fn format_of(name: &str) -> &str {
    match name {
        TEXT => formats::TEXT,
        HTML => formats::HTML,
        RTF => formats::RTF,
        PNG | TIFF => formats::PNG,
        own => own,
    }
}

/// What is left of a drag that nobody has taken.
struct Nothing;

impl Source for Nothing {
    fn data(&mut self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn moved(&mut self) {}

    fn ended(&mut self, _: bool) {}
}

/// A view of the window that takes drops, and what it takes.
type Taker = (Retained<NSView>, Retained<NSArray<NSPasteboardType>>);

struct Ivars {
    source: RefCell<Box<dyn Source>>,
    /// One for each file, and one if there are none.
    items: RefCell<Vec<Retained<NSPasteboardItem>>>,
    /// The paths of the files, once they have been asked for.
    files: RefCell<Option<Vec<String>>>,
    /// What took drops before the drag began.
    takers: RefCell<Vec<Taker>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and there is no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DittoRsDragSource"]
    #[ivars = Ivars]
    struct DragSource;

    unsafe impl NSObjectProtocol for DragSource {}

    unsafe impl NSDraggingSource for DragSource {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn operations(&self, _session: &NSDraggingSession, _context: NSDraggingContext) -> NSDragOperation {
            NSDragOperation::Copy
        }

        // With the command key held down, which drags files only, nothing but a move would be allowed.
        #[unsafe(method(ignoreModifierKeysForDraggingSession:))]
        fn ignores_modifiers(&self, _session: &NSDraggingSession) -> bool {
            true
        }

        #[unsafe(method(draggingSession:movedToPoint:))]
        fn moved(&self, _session: &NSDraggingSession, _point: NSPoint) {
            if let Ok(mut source) = self.ivars().source.try_borrow_mut() {
                source.moved();
            }
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _session: &NSDraggingSession, _point: NSPoint, operation: NSDragOperation) {
            self.take_drops_again();
            if let Ok(mut source) = self.ivars().source.try_borrow_mut() {
                let dropped = operation != NSDragOperation::None;
                source.ended(dropped);
                if !dropped {
                    // Nobody has anything to ask for. It may be a lot.
                    *source = Box::new(Nothing);
                }
            }
        }
    }

    unsafe impl NSPasteboardItemDataProvider for DragSource {
        #[unsafe(method(pasteboard:item:provideDataForType:))]
        fn provide(&self, _pasteboard: Option<&NSPasteboard>, item: &NSPasteboardItem, name: &NSPasteboardType) {
            autoreleasepool(|_| self.put(item, name));
        }
    }
);

impl DragSource {
    /// What is offered, as items for a pasteboard.
    fn new(mtm: MainThreadMarker, drag: Drag) -> Retained<Self> {
        let ivars = Ivars { source: RefCell::new(drag.source), items: RefCell::default(), files: RefCell::default(), takers: RefCell::default() };
        let this = Self::alloc(mtm).set_ivars(ivars);
        // SAFETY: NSObject's init takes nothing and hands back the object.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        for at in 0..drag.files.max(1) {
            let mut types: Vec<&str> = Vec::new();
            if at == 0 {
                types.extend(drag.formats.iter().filter(|format| *format != formats::FILES).flat_map(|format| types_of(format)));
            }
            if at < drag.files {
                types.push(FILE);
            }
            if types.is_empty() {
                continue;
            }
            let names: Vec<Retained<NSString>> = types.iter().map(|name| NSString::from_str(name)).collect();
            let item = NSPasteboardItem::new();
            item.setDataProvider_forTypes(ProtocolObject::from_ref(&*this), &NSArray::from_retained_slice(&names));
            this.ivars().items.borrow_mut().push(item);
        }
        this
    }

    fn data(&self, format: &str) -> Option<Vec<u8>> {
        // Asked for while the program is at work on an earlier call: there is nothing to give.
        self.ivars().source.try_borrow_mut().ok()?.data(format)
    }

    /// The path of the file that an item stands for.
    fn path(&self, item: &NSPasteboardItem) -> Option<String> {
        let at = self.ivars().items.borrow().iter().position(|known| std::ptr::eq(&**known, item))?;
        let known = self.ivars().files.borrow().clone();
        let files = known.unwrap_or_else(|| {
            let files = lines(self.data(formats::FILES));
            *self.ivars().files.borrow_mut() = Some(files.clone());
            files
        });
        files.get(at).cloned()
    }

    /// Hand over one type of an item.
    fn put(&self, item: &NSPasteboardItem, name: &NSPasteboardType) {
        let wanted = name.to_string();
        if wanted == FILE {
            let url = self.path(item).and_then(|path| NSURL::fileURLWithPath(&NSString::from_str(&path)).absoluteString());
            if let Some(url) = url {
                item.setString_forType(&url, name);
            }
            return;
        }
        let Some(data) = self.data(format_of(&wanted)) else { return };
        match wanted.as_str() {
            TEXT | HTML => _ = item.setString_forType(&NSString::from_str(&String::from_utf8_lossy(&data)), name),
            TIFF => {
                let picture = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&data));
                if let Some(tiff) = picture.and_then(|picture| picture.TIFFRepresentation()) {
                    item.setData_forType(&tiff, name);
                }
            }
            _ => _ = item.setData_forType(&NSData::with_bytes(&data), name),
        }
    }

    /// While something is dragged out of it the window takes no drops. It is what the pointer is
    /// over to begin with, and would ask for the files before anybody else does.
    fn take_no_drops(&self, view: &NSView) {
        let types = view.registeredDraggedTypes();
        if !types.is_empty() {
            view.unregisterDraggedTypes();
            self.ivars().takers.borrow_mut().push((view.retain(), types));
        }
        for child in view.subviews().iter() {
            self.take_no_drops(&child);
        }
    }

    fn take_drops_again(&self) {
        for (view, types) in self.ivars().takers.borrow_mut().drain(..) {
            view.registerForDraggedTypes(&types);
        }
    }
}

thread_local! {
    /// The drag that was begun last. Its data can be asked for until the next one begins.
    static LAST: RefCell<Option<Retained<DragSource>>> = const { RefCell::new(None) };
}

/// Begin a drag out of a window (an `NSWindow`), with the mouse button that is held down.
///
/// # Safety
/// The window is there, or null.
pub unsafe fn start(window: *mut c_void, drag: Drag) -> Result<()> {
    let mtm = MainThreadMarker::new().ok_or(failed("a drag begins on the main thread"))?;
    if window.is_null() {
        return Err(failed("there is no window to drag out of"));
    }
    // SAFETY: not null, and the caller says that it is there.
    let window: &NSWindow = unsafe { &*window.cast() };
    let view = window.contentView().ok_or(failed("there is nothing in the window to drag out of"))?;
    if NSEvent::pressedMouseButtons() & 1 == 0 {
        return Err(failed(BUTTON_IS_UP));
    }
    let pointer = window.mouseLocationOutsideOfEventStream();
    // The event that the page has seen is over by now: this is what it was.
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseDragged,
        pointer,
        NSEvent::modifierFlags_class(),
        NSProcessInfo::processInfo().systemUptime(),
        window.windowNumber(),
        None,
        0,
        1,
        1.0,
    )
    .ok_or(failed("there is no event to begin a drag with"))?;

    let source = DragSource::new(mtm, drag);
    let image = NSImage::imageNamed(&NSString::from_str(IMAGE));
    let at = view.convertPoint_fromView(pointer, None);
    let frame = NSRect::new(NSPoint::new(at.x - IMAGE_SIZE / 2.0, at.y - IMAGE_SIZE / 2.0), NSSize::new(IMAGE_SIZE, IMAGE_SIZE));
    let items: Vec<Retained<NSDraggingItem>> = source
        .ivars()
        .items
        .borrow()
        .iter()
        .map(|item| {
            let writer: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(&**item);
            let dragged = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), writer);
            // SAFETY: an image is one of the things the contents can be.
            unsafe { dragged.setDraggingFrame_contents(frame, image.as_deref().map(AsRef::as_ref)) };
            dragged
        })
        .collect();
    if items.is_empty() {
        return Err(failed("there is nothing to drag"));
    }
    source.take_no_drops(&view);
    LAST.set(Some(source.clone()));
    view.beginDraggingSessionWithItems_event_source(&NSArray::from_retained_slice(&items), &event, ProtocolObject::from_ref(&*source));
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;

    #[test]
    fn formats_are_offered_under_the_names_of_the_system() {
        assert_eq!(types_of(formats::TEXT), ["public.utf8-plain-text"]);
        assert_eq!(types_of(formats::PNG), ["public.png", "public.tiff"]);
        assert_eq!(types_of("com.example.note"), ["com.example.note"]);
        // What a clip of another system has is no type here, and the marks of clipboard programs are none.
        for name in ["XML Spreadsheet", "image/svg+xml", "Ditto File Data", "org.nspasteboard.ConcealedType"] {
            assert!(types_of(name).is_empty(), "{name}");
        }
        for format in [formats::TEXT, formats::HTML, formats::RTF, formats::PNG, "com.example.note"] {
            for name in types_of(format) {
                assert_eq!(format_of(name), format);
            }
        }
    }

    /// Hands over what it has and notes what it was asked for.
    struct Asked(Rc<RefCell<Vec<String>>>);

    impl Source for Asked {
        fn data(&mut self, format: &str) -> Option<Vec<u8>> {
            self.0.borrow_mut().push(format.to_string());
            match format {
                formats::TEXT => Some("text ✓".into()),
                formats::PNG => Some(include_bytes!("../../tests/fixtures/ocr-sample.png").to_vec()),
                formats::FILES => Some(b"/tmp/a b.txt\n/tmp/c.txt".to_vec()),
                "com.example.note" => Some(vec![1, 2, 3]),
                _ => None,
            }
        }

        fn moved(&mut self) {}

        fn ended(&mut self, _: bool) {}
    }

    /// Not the pasteboard of drags and not the clipboard: one of this test's own, with a unique
    /// name, that is gone when the test ends. It has to be on the main thread, where no test is:
    /// run by hand, with the harness off.
    #[test]
    #[ignore = "asks the system for a pasteboard (one of its own, never the clipboard)"]
    fn a_format_is_asked_for_when_somebody_wants_it() {
        // SAFETY: nothing else of this process is at work on AppKit.
        let mtm = unsafe { MainThreadMarker::new_unchecked() };
        let asked = Rc::new(RefCell::new(Vec::new()));
        let formats = [formats::HTML, formats::PNG, formats::TEXT, "com.example.note", "XML Spreadsheet"].map(String::from).to_vec();
        let source = DragSource::new(mtm, Drag { formats, files: 2, source: Box::new(Asked(asked.clone())) });
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        assert_ne!(pasteboard.name().to_string(), "Apple CFPasteboard general");
        let writers: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = source.ivars().items.borrow().iter().map(|item| ProtocolObject::from_retained(item.clone())).collect();
        assert_eq!(writers.len(), 2);
        pasteboard.clearContents();
        assert!(pasteboard.writeObjects(&NSArray::from_retained_slice(&writers)));
        let names = |at: usize| -> Vec<String> {
            let items = pasteboard.pasteboardItems().unwrap();
            items.objectAtIndex(at).types().iter().map(|name| name.to_string()).collect()
        };
        assert_eq!(names(0), [HTML, PNG, TIFF, TEXT, "com.example.note", FILE]);
        assert_eq!(names(1), [FILE]);
        assert!(asked.borrow().is_empty(), "nothing was asked for yet: {:?}", asked.borrow());

        let text = |name: &str| pasteboard.stringForType(&NSString::from_str(name)).map(|text| text.to_string());
        let data = |name: &str| pasteboard.dataForType(&NSString::from_str(name)).map(|data| data.to_vec());
        assert_eq!(text(TEXT).as_deref(), Some("text ✓"));
        assert_eq!(*asked.borrow(), [formats::TEXT]);
        assert_eq!(data("com.example.note"), Some(vec![1, 2, 3]));
        assert!(data(PNG).is_some_and(|png| png.starts_with(b"\x89PNG")));
        assert!(data(TIFF).is_some_and(|tiff| tiff.starts_with(b"MM") || tiff.starts_with(b"II")));
        assert_eq!(data(HTML).unwrap_or_default(), Vec::<u8>::new(), "there is none after all");
        assert!(!asked.borrow().iter().any(|format| format == formats::FILES));
        // Both files are made at once, and once.
        let items = pasteboard.pasteboardItems().unwrap();
        let url = |at: usize| items.objectAtIndex(at).stringForType(&NSString::from_str(FILE)).map(|url| url.to_string());
        assert_eq!((url(1).as_deref(), url(0).as_deref()), (Some("file:///tmp/c.txt"), Some("file:///tmp/a%20b.txt")));
        assert_eq!(asked.borrow().iter().filter(|format| *format == formats::FILES).count(), 1);
        pasteboard.clearContents();
        // SAFETY: the pasteboard is this test's own and is not used any more.
        let _: () = unsafe { msg_send![&*pasteboard, releaseGlobally] };
    }
}
