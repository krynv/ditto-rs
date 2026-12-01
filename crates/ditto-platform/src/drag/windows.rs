//! Dragging on Windows: OLE's `DoDragDrop`, with a data object that asks for what it holds when
//! somebody wants it (Ditto: `COleDataSource::DelayRenderData`).

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::ManuallyDrop;

use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC, DV_E_TYMED, E_NOTIMPL, E_OUTOFMEMORY, E_POINTER, GlobalFree, HGLOBAL, HWND,
    OLE_E_ADVISENOTSUPPORTED, POINT, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumFORMATETC_Impl, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0,
    TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetCursorPos, GetSystemMetrics, SM_SWAPBUTTON, WindowFromPoint};
use windows::core::{BOOL, HRESULT, Ref, implement};

use ditto_core::custom_formats::windows_format_id;
use ditto_core::model::formats;

use super::payload::{self, HDROP};
use super::{BUTTON_IS_UP, Drag, Source};
use crate::{PlatformError, Result};

fn failed(what: &'static str) -> PlatformError {
    PlatformError::Unsupported(what)
}

/// The number of a format: Windows' own, or what it is registered as.
fn id_of(name: &str) -> Option<u16> {
    match windows_format_id(name) {
        Some(id) => u16::try_from(id).ok(),
        None => clipboard_win::register_format(name).and_then(|id| u16::try_from(id.get()).ok()),
    }
}

fn described(id: u16) -> FORMATETC {
    FORMATETC { cfFormat: id, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

/// What is dragged, shared by the two objects OLE is handed.
struct Dragged {
    source: RefCell<Box<dyn Source>>,
    /// The number of each format, the name it is offered under and the one it is stored under.
    offered: Vec<(u16, String, String)>,
    window: HWND,
}

impl Dragged {
    /// Whether the pointer is over the window that is dragged out of.
    fn over_itself(&self) -> bool {
        let mut point = POINT::default();
        // SAFETY: the point is ours, and a window that is gone has no ancestor.
        unsafe { GetCursorPos(&mut point).is_ok() && GetAncestor(WindowFromPoint(point), GA_ROOT) == self.window }
    }

    fn data(&self, format: u16) -> Option<Vec<u8>> {
        let (_, name, stored) = self.offered.iter().find(|(id, ..)| *id == format)?;
        // It is what the pointer is over to begin with: the window itself would ask for the files
        // before anybody else does.
        if name == HDROP && self.over_itself() {
            return None;
        }
        payload::payload(name, self.source.try_borrow_mut().ok()?.data(stored)?)
    }
}

/// Memory that is handed over, with these bytes in it.
fn global(data: &[u8]) -> windows::core::Result<HGLOBAL> {
    // SAFETY: the memory is as long as the bytes, and is freed again if it cannot be filled.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1))?;
        let to = GlobalLock(memory);
        if to.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err(E_OUTOFMEMORY.into());
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), to.cast(), data.len());
        let _ = GlobalUnlock(memory);
        Ok(memory)
    }
}

#[implement(IDataObject, Agile = false)]
struct DataObject(std::rc::Rc<Dragged>);

impl DataObject_Impl {
    /// Whether what is asked for is something there is.
    fn check(&self, wanted: *const FORMATETC) -> HRESULT {
        // SAFETY: OLE hands over a description, or nothing.
        let Some(wanted) = (unsafe { wanted.as_ref() }) else { return E_POINTER };
        if wanted.tymed & TYMED_HGLOBAL.0 as u32 == 0 {
            return DV_E_TYMED;
        }
        if wanted.dwAspect == DVASPECT_CONTENT.0 && self.0.offered.iter().any(|(id, ..)| *id == wanted.cfFormat) { S_OK } else { DV_E_FORMATETC }
    }
}

#[allow(non_snake_case)]
impl IDataObject_Impl for DataObject_Impl {
    fn GetData(&self, wanted: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        self.check(wanted).ok()?;
        // SAFETY: it was looked at above.
        let format = unsafe { (*wanted).cfFormat };
        let data = self.0.data(format).ok_or(DV_E_FORMATETC)?;
        Ok(STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: global(&data)? }, pUnkForRelease: ManuallyDrop::new(None) })
    }

    fn GetDataHere(&self, _wanted: *const FORMATETC, _medium: *mut STGMEDIUM) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, wanted: *const FORMATETC) -> HRESULT {
        self.check(wanted)
    }

    fn GetCanonicalFormatEtc(&self, _wanted: *const FORMATETC, same: *mut FORMATETC) -> HRESULT {
        // SAFETY: OLE hands over room for a description, or nothing.
        if let Some(same) = unsafe { same.as_mut() } {
            same.ptd = std::ptr::null_mut();
        }
        E_NOTIMPL
    }

    fn SetData(&self, _format: *const FORMATETC, _medium: *const STGMEDIUM, _release: BOOL) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, direction: u32) -> windows::core::Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        Ok(Formats { ids: self.0.offered.iter().map(|(id, ..)| *id).collect(), at: Cell::new(0) }.into())
    }

    fn DAdvise(&self, _format: *const FORMATETC, _flags: u32, _sink: Ref<'_, IAdviseSink>) -> windows::core::Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _connection: u32) -> windows::core::Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

/// The formats, one after the other.
#[implement(IEnumFORMATETC, Agile = false)]
struct Formats {
    ids: Vec<u16>,
    at: Cell<usize>,
}

#[allow(non_snake_case)]
impl IEnumFORMATETC_Impl for Formats_Impl {
    fn Next(&self, count: u32, out: *mut FORMATETC, fetched: *mut u32) -> HRESULT {
        if out.is_null() {
            return E_POINTER;
        }
        let next: Vec<u16> = self.ids.iter().skip(self.at.get()).take(count as usize).copied().collect();
        for (i, id) in next.iter().enumerate() {
            // SAFETY: the caller has room for as many as it asks for.
            unsafe { out.add(i).write(described(*id)) };
        }
        self.at.set(self.at.get() + next.len());
        // SAFETY: room for a number, or nothing.
        if let Some(fetched) = unsafe { fetched.as_mut() } {
            *fetched = next.len() as u32;
        }
        if next.len() == count as usize { S_OK } else { S_FALSE }
    }

    fn Skip(&self, count: u32) -> windows::core::Result<()> {
        let to = self.at.get() + count as usize;
        self.at.set(to.min(self.ids.len()));
        if to <= self.ids.len() { Ok(()) } else { Err(S_FALSE.into()) }
    }

    fn Reset(&self) -> windows::core::Result<()> {
        self.at.set(0);
        Ok(())
    }

    fn Clone(&self) -> windows::core::Result<IEnumFORMATETC> {
        Ok(Formats { ids: self.ids.clone(), at: Cell::new(self.at.get()) }.into())
    }
}

#[implement(IDropSource, Agile = false)]
struct DropSource(std::rc::Rc<Dragged>);

#[allow(non_snake_case)]
impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        if !keys.contains(MK_LBUTTON) {
            return DRAGDROP_S_DROP;
        }
        if let Ok(mut source) = self.0.source.try_borrow_mut() {
            source.moved();
        }
        S_OK
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Whether the left button is held down: the one that is the left one to the user.
fn button_is_down() -> bool {
    // SAFETY: no preconditions.
    unsafe {
        let button = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        GetAsyncKeyState(i32::from(button.0)) < 0
    }
}

/// Begin a drag out of a window (its `HWND`), with the mouse button that is held down. Comes back
/// when it is over.
///
/// # Safety
/// The window is there, or null. (Nothing is done to it here; the other systems are less careful.)
pub unsafe fn start(window: *mut c_void, drag: Drag) -> Result<()> {
    if !button_is_down() {
        return Err(failed(BUTTON_IS_UP));
    }
    let stored: Vec<String> = drag.formats.iter().filter(|name| *name != formats::FILES).cloned().collect();
    let offered: Vec<(u16, String, String)> = payload::offered(&stored, drag.files > 0).into_iter().filter_map(|(name, format)| Some((id_of(&name)?, name, format))).collect();
    if offered.is_empty() {
        return Err(failed("there is nothing to drag"));
    }
    let dragged = std::rc::Rc::new(Dragged { source: RefCell::new(drag.source), offered, window: HWND(window) });
    let data: IDataObject = DataObject(dragged.clone()).into();
    let source: IDropSource = DropSource(dragged.clone()).into();
    let mut effect = DROPEFFECT_NONE;
    // SAFETY: OLE is there for as long as the drag, on this thread.
    let outcome = unsafe {
        // It usually is there already: the window takes drops.
        let here = OleInitialize(None);
        let outcome = DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect);
        if here.is_ok() {
            OleUninitialize();
        }
        outcome
    };
    if let Ok(mut source) = dragged.source.try_borrow_mut() {
        source.ended(outcome == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE);
    }
    Ok(())
}
