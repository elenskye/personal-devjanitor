//! Hears where `IFileOperation` put each deleted item: the Recycle Bin, or nowhere (deleted for good).
//!
//! The COM object is written out by hand: `windows::core::implement` needs `windows-core` as a dependency.

use std::ffi::c_void;
use std::sync::atomic::{fence, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use windows::core::{IUnknown, IUnknown_Vtbl, Interface, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER, S_OK};
use windows::Win32::UI::Shell::{IFileOperationProgressSink, IFileOperationProgressSink_Vtbl};

/// Indexes of the items that landed in the Recycle Bin.
pub type Landed = Arc<Mutex<Vec<usize>>>;

/// COM's view of it is the first field: a pointer to the vtable.
#[repr(C)]
struct Sink {
    vtbl: *const IFileOperationProgressSink_Vtbl,
    refs: AtomicU32,
    at: usize,
    landed: Landed,
}

/// A sink for one `DeleteItem`: pushes `at` to `landed` if that item goes to the Recycle Bin.
pub fn sink(at: usize, landed: Landed) -> IFileOperationProgressSink {
    let it = Box::new(Sink { vtbl: &VTBL, refs: AtomicU32::new(1), at, landed });
    // SAFETY: a COM object of that interface (vtable first), with the one reference handed over here.
    unsafe { IFileOperationProgressSink::from_raw(Box::into_raw(it).cast()) }
}

type This = *mut c_void;
type Item = *mut c_void;

// SAFETY (all below): COM calls them with the pointer `sink` made, alive while a reference is held.

unsafe extern "system" fn query(this: This, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    if *iid == IUnknown::IID || *iid == IFileOperationProgressSink::IID {
        add_ref(this);
        *out = this;
        return S_OK;
    }
    *out = std::ptr::null_mut();
    E_NOINTERFACE
}

unsafe extern "system" fn add_ref(this: This) -> u32 {
    (*this.cast::<Sink>()).refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release(this: This) -> u32 {
    let left = (*this.cast::<Sink>()).refs.fetch_sub(1, Ordering::Release) - 1;
    if left == 0 {
        fence(Ordering::Acquire);
        drop(Box::from_raw(this.cast::<Sink>()));
    }
    left
}

/// `new`: the item in the Recycle Bin; null when it was deleted for good, or not at all.
unsafe extern "system" fn post_delete(this: This, _: u32, _: Item, _: HRESULT, new: Item) -> HRESULT {
    if !new.is_null() {
        let it = &*this.cast::<Sink>();
        it.landed.lock().unwrap_or_else(PoisonError::into_inner).push(it.at);
    }
    S_OK
}

/// The rest of the interface: nothing to do.
macro_rules! ignore {
    ($($name:ident($($arg:ty),*);)*) => {
        $(unsafe extern "system" fn $name(_: This $(, _: $arg)*) -> HRESULT { S_OK })*
    };
}

ignore! {
    plain();
    finish(HRESULT);
    progress(u32, u32);
    pre_delete(u32, Item);
    pre_named(u32, Item, PCWSTR);
    pre_into(u32, Item, Item, PCWSTR);
    post_rename(u32, Item, PCWSTR, HRESULT, Item);
    post_into(u32, Item, Item, PCWSTR, HRESULT, Item);
    post_new(u32, Item, PCWSTR, PCWSTR, u32, HRESULT, Item);
}

static VTBL: IFileOperationProgressSink_Vtbl = IFileOperationProgressSink_Vtbl {
    base__: IUnknown_Vtbl { QueryInterface: query, AddRef: add_ref, Release: release },
    StartOperations: plain,
    FinishOperations: finish,
    PreRenameItem: pre_named,
    PostRenameItem: post_rename,
    PreMoveItem: pre_into,
    PostMoveItem: post_into,
    PreCopyItem: pre_into,
    PostCopyItem: post_into,
    PreDeleteItem: pre_delete,
    PostDeleteItem: post_delete,
    PreNewItem: pre_named,
    PostNewItem: post_new,
    UpdateProgress: progress,
    ResetTimer: plain,
    PauseTimer: plain,
    ResumeTimer: plain,
};

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Shell::IShellItem;

    #[test]
    fn lives_as_long_as_its_references() {
        let landed = Landed::default();
        let s = sink(3, landed.clone());
        assert_eq!(Arc::strong_count(&landed), 2);
        let unknown: IUnknown = s.cast().unwrap();
        assert!(s.cast::<IShellItem>().is_err(), "nothing else");
        // SAFETY: plain calls on a live object; no item in the bin.
        unsafe {
            s.StartOperations().unwrap();
            s.PostDeleteItem(0, None, S_OK, None).unwrap();
        }
        assert!(landed.lock().unwrap().is_empty());
        drop(s);
        assert_eq!(Arc::strong_count(&landed), 2, "the other reference holds it");
        drop(unknown);
        assert_eq!(Arc::strong_count(&landed), 1);
    }
}
