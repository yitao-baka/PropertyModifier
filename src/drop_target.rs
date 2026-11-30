use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{HWND, POINTL, S_OK};
use windows_sys::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL};
use windows_sys::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_NONE, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows_sys::core::{GUID, HRESULT, IUnknown_Vtbl};

const E_NOINTERFACE: HRESULT = 0x8000_4002u32 as HRESULT;
const IID_IDROP_TARGET: GUID = GUID::from_u128(0x0000_0122_0000_0000_c000_000000000046);

#[repr(C)]
struct IDataObject {
    vtable: *const IDataObjectVtable,
}

#[repr(C)]
struct IDataObjectVtable {
    unknown: IUnknown_Vtbl,
    get_data:
        unsafe extern "system" fn(*mut IDataObject, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
}

#[repr(C)]
struct IDropTarget {
    vtable: *const IDropTargetVtable,
}

#[repr(C)]
struct IDropTargetVtable {
    unknown: IUnknown_Vtbl,
    drag_enter: unsafe extern "system" fn(
        *mut IDropTarget,
        *const IDataObject,
        u32,
        *const POINTL,
        *mut u32,
    ) -> HRESULT,
    drag_over: unsafe extern "system" fn(*mut IDropTarget, u32, *const POINTL, *mut u32) -> HRESULT,
    drag_leave: unsafe extern "system" fn(*mut IDropTarget) -> HRESULT,
    drop: unsafe extern "system" fn(
        *mut IDropTarget,
        *const IDataObject,
        u32,
        *const POINTL,
        *mut u32,
    ) -> HRESULT,
}

pub enum DropEvent {
    Hover,
    Leave,
    Drop(PathBuf),
}

#[repr(C)]
struct FileDropTarget {
    interface: IDropTarget,
    refcount: AtomicUsize,
    hovered: bool,
    callback: Box<dyn FnMut(DropEvent)>,
}

impl FileDropTarget {
    fn new(callback: Box<dyn FnMut(DropEvent)>) -> *mut Self {
        Box::into_raw(Box::new(Self {
            interface: IDropTarget {
                vtable: &DROP_TARGET_VTABLE,
            },
            refcount: AtomicUsize::new(1),
            hovered: false,
            callback,
        }))
    }

    unsafe fn from_interface<'a>(this: *mut IDropTarget) -> &'a mut Self {
        unsafe { &mut *(this as *mut Self) }
    }

    unsafe extern "system" fn query_interface(
        this: *mut c_void,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if out.is_null() {
            return E_NOINTERFACE;
        }
        let supported = unsafe { riid.as_ref() }.is_some_and(|id| {
            guid_eq(id, &windows_sys::core::IID_IUnknown) || guid_eq(id, &IID_IDROP_TARGET)
        });
        if !supported {
            unsafe { *out = ptr::null_mut() };
            return E_NOINTERFACE;
        }
        unsafe {
            Self::add_ref(this);
            *out = this;
        }
        S_OK
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        let target = unsafe { Self::from_interface(this as *mut IDropTarget) };
        (target.refcount.fetch_add(1, Ordering::Relaxed) + 1) as u32
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        let target = unsafe { Self::from_interface(this as *mut IDropTarget) };
        let remaining = target.refcount.fetch_sub(1, Ordering::Release) - 1;
        if remaining == 0 {
            drop(unsafe { Box::from_raw(target as *mut Self) });
        }
        remaining as u32
    }

    unsafe extern "system" fn drag_enter(
        this: *mut IDropTarget,
        data: *const IDataObject,
        _key_state: u32,
        _point: *const POINTL,
        effect: *mut u32,
    ) -> HRESULT {
        let target = unsafe { Self::from_interface(this) };
        let paths = unsafe { Self::read_paths(data) };
        target.hovered = !paths.is_empty();
        if !paths.is_empty() {
            (target.callback)(DropEvent::Hover);
        }
        unsafe {
            *effect = if target.hovered {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
        S_OK
    }

    unsafe extern "system" fn drag_over(
        this: *mut IDropTarget,
        _key_state: u32,
        _point: *const POINTL,
        effect: *mut u32,
    ) -> HRESULT {
        let target = unsafe { Self::from_interface(this) };
        unsafe {
            *effect = if target.hovered {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
        S_OK
    }

    unsafe extern "system" fn drag_leave(this: *mut IDropTarget) -> HRESULT {
        let target = unsafe { Self::from_interface(this) };
        if target.hovered {
            target.hovered = false;
            (target.callback)(DropEvent::Leave);
        }
        S_OK
    }

    unsafe extern "system" fn drop(
        this: *mut IDropTarget,
        data: *const IDataObject,
        _key_state: u32,
        _point: *const POINTL,
        effect: *mut u32,
    ) -> HRESULT {
        let target = unsafe { Self::from_interface(this) };
        target.hovered = false;
        let mut path = unsafe { Self::read_paths(data) }.into_iter();
        if let Some(path) = path.next() {
            (target.callback)(DropEvent::Drop(path));
            unsafe { *effect = DROPEFFECT_COPY };
        } else {
            unsafe { *effect = DROPEFFECT_NONE };
        }
        S_OK
    }

    unsafe fn read_paths(data: *const IDataObject) -> Vec<PathBuf> {
        if data.is_null() {
            return Vec::new();
        }

        let format = FORMATETC {
            cfFormat: CF_HDROP,
            ptd: ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL as u32,
        };
        let mut medium = unsafe { std::mem::zeroed::<STGMEDIUM>() };
        let get_data = unsafe { (*(*data).vtable).get_data };
        let result = unsafe { get_data(data as *mut _, &format, &mut medium) };
        if result < 0 {
            return Vec::new();
        }

        let hdrop = unsafe { medium.u.hGlobal } as HDROP;
        let count = unsafe { DragQueryFileW(hdrop, u32::MAX, ptr::null_mut(), 0) };
        let mut paths = Vec::with_capacity(count as usize);
        for index in 0..count {
            let length = unsafe { DragQueryFileW(hdrop, index, ptr::null_mut(), 0) } as usize;
            let mut buffer = vec![0u16; length + 1];
            unsafe { DragQueryFileW(hdrop, index, buffer.as_mut_ptr(), buffer.len() as u32) };
            paths.push(PathBuf::from(OsString::from_wide(&buffer[..length])));
        }
        unsafe { ReleaseStgMedium(&mut medium) };
        paths
    }
}

static DROP_TARGET_VTABLE: IDropTargetVtable = IDropTargetVtable {
    unknown: IUnknown_Vtbl {
        QueryInterface: FileDropTarget::query_interface,
        AddRef: FileDropTarget::add_ref,
        Release: FileDropTarget::release,
    },
    drag_enter: FileDropTarget::drag_enter,
    drag_over: FileDropTarget::drag_over,
    drag_leave: FileDropTarget::drag_leave,
    drop: FileDropTarget::drop,
};

fn guid_eq(left: &GUID, right: &GUID) -> bool {
    left.data1 == right.data1
        && left.data2 == right.data2
        && left.data3 == right.data3
        && left.data4 == right.data4
}

pub fn install(window: &slint::Window, callback: Box<dyn FnMut(DropEvent)>) -> Result<(), String> {
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let hwnd = window
        .with_winit_window(|window| {
            let handle = window.window_handle().ok()?;
            let RawWindowHandle::Win32(win32) = handle.as_raw() else {
                return None;
            };
            Some(win32.hwnd.get() as HWND)
        })
        .flatten()
        .ok_or_else(|| "无法取得原生窗口句柄".to_string())?;

    unsafe {
        RevokeDragDrop(hwnd);
    }
    let target = FileDropTarget::new(callback);
    let result = unsafe { RegisterDragDrop(hwnd, target as *mut c_void) };
    if result < 0 {
        unsafe {
            FileDropTarget::release(target as *mut c_void);
        }
        return Err(format!("无法注册系统拖放目标：HRESULT 0x{result:08X}"));
    }
    Ok(())
}
