//! The calls of NVIDIA's driver, loaded when a program asks for a GPU, so that a program that has this crate starts on
//! a machine with no driver. **Each declaration here is taken from `cuda.h` and trusted**, as is the driver.

use crate::Error;
use std::ffi::{c_char, c_int, c_uint, c_void};

pub type Handle = *mut c_void;
/// An address in the device's memory.
pub type Address = u64;

#[cfg(windows)]
mod platform {
    use std::ffi::{c_char, c_void};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    /// The driver's installer puts it there, and nowhere else is searched, so a file of this name beside the program
    /// isn't loaded.
    const SYSTEM32: u32 = 0x800;

    pub fn open() -> Option<*mut c_void> {
        let name: Vec<u16> = "nvcuda.dll\0".encode_utf16().collect();
        // SAFETY: the name ends in 0, and the other arguments are as the function's page asks.
        let library = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), SYSTEM32) };
        (!library.is_null()).then_some(library)
    }

    /// # Safety
    ///
    /// `library` is from `open`, and `name` ends in 0.
    pub unsafe fn symbol(library: *mut c_void, name: &str) -> *mut c_void {
        // SAFETY: as the caller says.
        unsafe { GetProcAddress(library, name.as_ptr().cast()) }
    }
}

// `target_env` is empty on Linux only under Rattle, whose programs are static and load no library.
#[cfg(all(target_os = "linux", not(target_env = "")))]
mod platform {
    use std::ffi::{c_char, c_int, c_void};

    #[link(name = "dl")]
    unsafe extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    const RTLD_NOW: c_int = 2;

    pub fn open() -> Option<*mut c_void> {
        // SAFETY: the name ends in 0.
        let library = unsafe { dlopen(c"libcuda.so.1".as_ptr(), RTLD_NOW) };
        (!library.is_null()).then_some(library)
    }

    /// # Safety
    ///
    /// `library` is from `open`, and `name` ends in 0.
    pub unsafe fn symbol(library: *mut c_void, name: &str) -> *mut c_void {
        // SAFETY: as the caller says.
        unsafe { dlsym(library, name.as_ptr().cast()) }
    }
}

/// There is no CUDA driver for the other systems.
#[cfg(not(any(windows, all(target_os = "linux", not(target_env = "")))))]
mod platform {
    use std::ffi::c_void;

    pub fn open() -> Option<*mut c_void> {
        None
    }

    /// # Safety
    ///
    /// Nothing: `open` gives no library.
    pub unsafe fn symbol(_library: *mut c_void, _name: &str) -> *mut c_void {
        std::ptr::null_mut()
    }
}

macro_rules! api {
    ($($field:ident = $symbol:literal ($($argument:ty),*);)*) => {
        pub struct Api {
            $(pub $field: unsafe extern "system" fn($($argument),*) -> c_int,)*
        }

        impl Api {
            /// The driver's functions. The library stays loaded until the process ends, so they stay good.
            pub fn load() -> Result<Api, Error> {
                let library = platform::open().ok_or(Error::NoDriver)?;
                Ok(Api {
                    $($field: {
                        // SAFETY: the library is from `open`, and the name ends in 0.
                        let symbol = unsafe { platform::symbol(library, concat!($symbol, "\0")) };
                        if symbol.is_null() {
                            return Err(Error::OldDriver($symbol));
                        }
                        // SAFETY: `cuda.h` declares the function of this name with these types.
                        unsafe { std::mem::transmute::<*mut c_void, unsafe extern "system" fn($($argument),*) -> c_int>(symbol) }
                    },)*
                })
            }
        }
    };
}

api! {
    init = "cuInit"(c_uint);
    device_get = "cuDeviceGet"(*mut c_int, c_int);
    device_get_name = "cuDeviceGetName"(*mut c_char, c_int, c_int);
    context_retain = "cuDevicePrimaryCtxRetain"(*mut Handle, c_int);
    context_release = "cuDevicePrimaryCtxRelease_v2"(c_int);
    context_set_current = "cuCtxSetCurrent"(Handle);
    context_synchronize = "cuCtxSynchronize"();
    module_load = "cuModuleLoadDataEx"(*mut Handle, *const c_void, c_uint, *mut c_int, *mut *mut c_void);
    module_unload = "cuModuleUnload"(Handle);
    module_get_function = "cuModuleGetFunction"(*mut Handle, Handle, *const c_char);
    memory_allocate = "cuMemAlloc_v2"(*mut Address, usize);
    memory_free = "cuMemFree_v2"(Address);
    host_allocate = "cuMemHostAlloc"(*mut *mut c_void, usize, c_uint);
    host_free = "cuMemFreeHost"(*mut c_void);
    copy_to_device = "cuMemcpyHtoD_v2"(Address, *const c_void, usize);
    copy_to_host = "cuMemcpyDtoH_v2"(*mut c_void, Address, usize);
    copy_to_device_later = "cuMemcpyHtoDAsync_v2"(Address, *const c_void, usize, Handle);
    copy_to_host_later = "cuMemcpyDtoHAsync_v2"(*mut c_void, Address, usize, Handle);
    stream_create = "cuStreamCreate"(*mut Handle, c_uint);
    stream_synchronize = "cuStreamSynchronize"(Handle);
    stream_destroy = "cuStreamDestroy_v2"(Handle);
    event_create = "cuEventCreate"(*mut Handle, c_uint);
    event_record = "cuEventRecord"(Handle, Handle);
    event_synchronize = "cuEventSynchronize"(Handle);
    event_elapsed = "cuEventElapsedTime"(*mut f32, Handle, Handle);
    event_destroy = "cuEventDestroy_v2"(Handle);
    launch = "cuLaunchKernel"(
        Handle, c_uint, c_uint, c_uint, c_uint, c_uint, c_uint, c_uint, Handle, *mut *mut c_void, *mut *mut c_void
    );
}
