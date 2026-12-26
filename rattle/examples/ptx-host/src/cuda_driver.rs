// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Minimal cross-platform dynamic loader and safe RAII wrappers for the CUDA Driver API.
//!
//! Loads `nvcuda.dll` on Windows or `libcuda.so.1` on Linux at runtime with zero
//! external crate dependencies and zero link-time dependency on the CUDA toolkit.
//! On hosts without a driver or on unsupported operating systems, initialization
//! returns [`CudaError::DriverUnavailable`] instead of panicking or failing to link.
//!
//! # Soundness
//!
//! GPU compute is at assurance level **A1** (#22, #297, RFC #74): each CUDA Driver
//! API foreign function contract below is an unverified axiom, and the PTX emitter,
//! NVIDIA's PTX-to-SASS compiler, the CUDA driver, firmware, and GPU hardware are
//! trusted. Safe wrappers enforce context lifetime ordering via `Rc`, single-threaded
//! affinity (no `Send`/`Sync` impls), overflow-checked byte counts, non-zero buffer
//! checks before kernel launch, and exclusive `&mut` access to output buffers.

use std::error::Error;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString, NulError};
use std::fmt;
use std::marker::PhantomData;
use std::mem::{align_of, size_of};
use std::ptr;
use std::rc::Rc;

use crate::cudnn::Conv2dError;
use crate::launch::{
    checked_byte_len, validate_launch, validate_launch_vec4, validate_launch_vec4_grid_stride,
    validate_matmul, validate_reduce_256, validate_reduce_v4_256, validate_vec4_alignment,
    DeviceSliceSpec, LaunchConfig, LaunchError, MatmulDims, MATMUL_TILE_SIZE,
    MAX_THREADS_PER_BLOCK,
};
use crate::ptx;

/// CUDA Driver API status code (`0` = `CUDA_SUCCESS`).
pub type CUresult = c_int;
/// CUDA device ordinal handle.
pub type CUdevice = c_int;
/// 64-bit CUDA device virtual address (`CUdeviceptr_v2` in `cuda.h`).
pub type CUdeviceptr = u64;
/// Opaque CUDA context handle.
pub type CUcontext = *mut c_void;
/// Opaque CUDA module handle.
pub type CUmodule = *mut c_void;
/// Opaque CUDA kernel function handle.
pub type CUfunction = *mut c_void;
/// Opaque CUDA stream handle (`NULL` denotes the legacy default stream).
pub type CUstream = *mut c_void;
/// Opaque CUDA event handle.
pub type CUevent = *mut c_void;

const CUDA_SUCCESS: CUresult = 0;
const CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MAJOR: c_int = 75;
const CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MINOR: c_int = 76;
const CU_STREAM_DEFAULT: c_uint = 0x0;
const CU_EVENT_DEFAULT: c_uint = 0x0;
const CU_MEMHOSTALLOC_DEFAULT: c_uint = 0x0;

mod private {
    pub trait Sealed {}
    impl Sealed for f32 {}
    impl Sealed for f64 {}
    impl Sealed for i32 {}
    impl Sealed for u32 {}
    impl Sealed for u16 {}
}

/// Plain-old-data scalar types with no uninitialized padding bytes.
///
/// Sealed so callers cannot accidentally upload or download structs containing
/// padding bytes or references via [`DeviceBuffer`].
pub trait DeviceElement: Copy + private::Sealed + 'static {}
impl DeviceElement for f32 {}
impl DeviceElement for f64 {}
impl DeviceElement for i32 {}
impl DeviceElement for u32 {}
impl DeviceElement for u16 {}

/// Error returned by dynamic loading, launch validation, or CUDA driver calls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CudaError {
    /// No compatible CUDA driver library or GPU is available on this host.
    DriverUnavailable(String),
    /// A required symbol was missing from the loaded CUDA driver library.
    MissingSymbol(&'static str),
    /// A successful driver call returned a null handle or descriptor.
    NullHandle(&'static str),
    /// A CUDA Driver API call returned a non-zero `CUresult`.
    DriverCall {
        op: &'static str,
        code: CUresult,
        name: Option<String>,
    },
    /// Launch geometry or device buffer bounds failed validation.
    Launch(LaunchError),
    /// A 2-D convolution shape or its device buffers failed validation.
    Conv2d(Conv2dError),
    /// A caller-supplied slice length did not match the target device buffer.
    LengthMismatch { expected: usize, actual: usize },
    /// A device buffer did not belong to the same CUDA context as the kernel module.
    ContextMismatch,
    /// A PTX source string or symbol name contained an interior NUL byte.
    InteriorNul,
}

impl fmt::Display for CudaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DriverUnavailable(reason) => write!(f, "CUDA driver unavailable: {reason}"),
            Self::MissingSymbol(sym) => write!(f, "CUDA driver missing symbol `{sym}`"),
            Self::NullHandle(op) => write!(f, "`{0}` returned a null handle", op),
            Self::DriverCall { op, code, name } => match name {
                Some(name) => write!(f, "{op} failed with CUDA error {name} ({code})"),
                None => write!(f, "{op} failed with CUDA error code {code}"),
            },
            Self::Launch(err) => write!(f, "launch validation failed: {err}"),
            Self::Conv2d(err) => write!(f, "2-D convolution validation failed: {err}"),
            Self::LengthMismatch { expected, actual } => {
                write!(
                    f,
                    "slice length mismatch: expected {expected}, got {actual}"
                )
            }
            Self::ContextMismatch => {
                write!(f, "CUDA resource belongs to a different CUDA context")
            }
            Self::InteriorNul => write!(f, "string contained an interior NUL byte"),
        }
    }
}

impl Error for CudaError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Launch(err) => Some(err),
            Self::Conv2d(err) => Some(err),
            _ => None,
        }
    }
}

impl From<LaunchError> for CudaError {
    fn from(err: LaunchError) -> Self {
        Self::Launch(err)
    }
}

impl From<NulError> for CudaError {
    fn from(_: NulError) -> Self {
        Self::InteriorNul
    }
}

// ---------------------------------------------------------------------------
// Platform dynamic library loader
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
pub(crate) mod platform {
    use super::*;

    pub const DRIVER_LIB: &[u8] = b"nvcuda.dll\0";
    const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x0000_0008;

    #[link(name = "kernel32")]
    extern "system" {
        /// # Soundness
        ///
        /// A1 platform axiom: `lp_lib_file_name` must point to a valid
        /// NUL-terminated ASCII/ANSI module name. Returns `NULL` on failure,
        /// or a module handle that must be released with `FreeLibrary`.
        fn LoadLibraryA(lp_lib_file_name: *const c_char) -> *mut c_void;

        /// # Soundness
        ///
        /// A1 platform axiom: `lp_lib_file_name` must point to a valid
        /// NUL-terminated ASCII/ANSI module path, `h_file` must be `NULL`, and
        /// `dw_flags` must be valid Win32 loader flags. Returns `NULL` on
        /// failure, or a module handle that must be released with `FreeLibrary`.
        fn LoadLibraryExA(
            lp_lib_file_name: *const c_char,
            h_file: *mut c_void,
            dw_flags: u32,
        ) -> *mut c_void;

        /// # Soundness
        ///
        /// A1 platform axiom: `h_module` must be a live handle returned by
        /// `LoadLibraryA` / `LoadLibraryExA`, and `lp_proc_name` must be a
        /// valid NUL-terminated exported symbol name. Returns `NULL` if absent.
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *mut c_void;

        /// # Soundness
        ///
        /// A1 platform axiom: `h_module` must be a live handle returned by
        /// `LoadLibraryA` / `LoadLibraryExA` and must not be used after
        /// `FreeLibrary` returns.
        fn FreeLibrary(h_module: *mut c_void) -> c_int;
    }

    pub(crate) fn open_library(name: &CStr, altered_search_path: bool) -> *mut c_void {
        if altered_search_path {
            // SAFETY: `name` is NUL-terminated, `h_file` is NULL, flag is valid.
            unsafe {
                LoadLibraryExA(
                    name.as_ptr(),
                    ptr::null_mut(),
                    LOAD_WITH_ALTERED_SEARCH_PATH,
                )
            }
        } else {
            // SAFETY: `name` is NUL-terminated.
            unsafe { LoadLibraryA(name.as_ptr()) }
        }
    }

    pub fn open_driver() -> Result<*mut c_void, CudaError> {
        let name = CStr::from_bytes_with_nul(DRIVER_LIB)
            .map_err(|_| CudaError::DriverUnavailable("invalid library name".to_owned()))?;
        let handle = open_library(name, false);
        if handle.is_null() {
            return Err(CudaError::DriverUnavailable(
                "could not load nvcuda.dll".to_owned(),
            ));
        }
        Ok(handle)
    }

    pub(crate) unsafe fn load_sym(handle: *mut c_void, symbol: &'static [u8]) -> *mut c_void {
        // SAFETY: Caller guarantees `handle` is live and `symbol` is NUL-terminated.
        unsafe { GetProcAddress(handle, symbol.as_ptr().cast()) }
    }

    pub(crate) unsafe fn close_library(handle: *mut c_void) {
        // SAFETY: Caller guarantees `handle` is live and not used afterward.
        let _ = unsafe { FreeLibrary(handle) };
    }

    pub unsafe fn close_driver(handle: *mut c_void) {
        // SAFETY: Delegated to `close_library` under identical preconditions.
        unsafe { close_library(handle) };
    }
}

#[cfg(target_os = "linux")]
pub(crate) mod platform {
    use super::*;

    pub const DRIVER_LIB: &[u8] = b"libcuda.so.1\0";
    const RTLD_LAZY: c_int = 1;

    #[link(name = "dl")]
    extern "C" {
        /// # Soundness
        ///
        /// A1 platform axiom: `filename` must point to a valid NUL-terminated
        /// shared-object name. Returns `NULL` on failure, or a handle to be
        /// released with `dlclose`.
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;

        /// # Soundness
        ///
        /// A1 platform axiom: `handle` must be a live handle from `dlopen` and
        /// `symbol` must be a valid NUL-terminated symbol name.
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;

        /// # Soundness
        ///
        /// A1 platform axiom: `handle` must be a live handle from `dlopen` and
        /// must not be used after `dlclose` returns.
        fn dlclose(handle: *mut c_void) -> c_int;
    }

    pub(crate) fn open_library(name: &CStr, _altered_search_path: bool) -> *mut c_void {
        // SAFETY: `name` is NUL-terminated.
        unsafe { dlopen(name.as_ptr(), RTLD_LAZY) }
    }

    pub fn open_driver() -> Result<*mut c_void, CudaError> {
        let name = CStr::from_bytes_with_nul(DRIVER_LIB)
            .map_err(|_| CudaError::DriverUnavailable("invalid library name".to_owned()))?;
        let handle = open_library(name, false);
        if handle.is_null() {
            return Err(CudaError::DriverUnavailable(
                "could not load libcuda.so.1".to_owned(),
            ));
        }
        Ok(handle)
    }

    pub(crate) unsafe fn load_sym(handle: *mut c_void, symbol: &'static [u8]) -> *mut c_void {
        // SAFETY: Caller guarantees `handle` is live and `symbol` is NUL-terminated.
        unsafe { dlsym(handle, symbol.as_ptr().cast()) }
    }

    pub(crate) unsafe fn close_library(handle: *mut c_void) {
        // SAFETY: Caller guarantees `handle` is live and not used afterward.
        let _ = unsafe { dlclose(handle) };
    }

    pub unsafe fn close_driver(handle: *mut c_void) {
        // SAFETY: Delegated to `close_library` under identical preconditions.
        unsafe { close_library(handle) };
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub(crate) mod platform {
    use super::*;

    pub(crate) fn open_library(_name: &CStr, _altered_search_path: bool) -> *mut c_void {
        ptr::null_mut()
    }

    pub fn open_driver() -> Result<*mut c_void, CudaError> {
        Err(CudaError::DriverUnavailable(
            "dynamic CUDA driver loading is only implemented for Windows and Linux".to_owned(),
        ))
    }

    pub(crate) unsafe fn load_sym(_handle: *mut c_void, _symbol: &'static [u8]) -> *mut c_void {
        ptr::null_mut()
    }

    pub(crate) unsafe fn close_library(_handle: *mut c_void) {}

    pub unsafe fn close_driver(_handle: *mut c_void) {}
}

// ---------------------------------------------------------------------------
// CUDA Driver API function table (all contracts are A1 axioms per #22/#297)
// ---------------------------------------------------------------------------

// # Soundness
//
// Each function pointer type below mirrors the exact CUDA 13.3 Driver API C ABI
// declared in `cuda.h` (`CUDAAPI` = `extern "system"` on both Windows and Linux).
// Calling any pointer is an A1 axiom: callers must supply valid handles, live
// pointers of the required size/alignment, and a current context where required.
type CuInitFn = unsafe extern "system" fn(flags: c_uint) -> CUresult;
type CuGetErrorNameFn =
    unsafe extern "system" fn(error: CUresult, p_str: *mut *const c_char) -> CUresult;
type CuDeviceGetFn = unsafe extern "system" fn(device: *mut CUdevice, ordinal: c_int) -> CUresult;
type CuDeviceGetNameFn =
    unsafe extern "system" fn(name: *mut c_char, len: c_int, dev: CUdevice) -> CUresult;
type CuDeviceGetAttributeFn =
    unsafe extern "system" fn(pi: *mut c_int, attrib: c_int, dev: CUdevice) -> CUresult;
type CuDevicePrimaryCtxRetainFn =
    unsafe extern "system" fn(pctx: *mut CUcontext, dev: CUdevice) -> CUresult;
type CuDevicePrimaryCtxReleaseFn = unsafe extern "system" fn(dev: CUdevice) -> CUresult;
type CuCtxSetCurrentFn = unsafe extern "system" fn(ctx: CUcontext) -> CUresult;
type CuCtxSynchronizeFn = unsafe extern "system" fn() -> CUresult;
type CuMemAllocV2Fn =
    unsafe extern "system" fn(dptr: *mut CUdeviceptr, bytesize: usize) -> CUresult;
type CuMemFreeV2Fn = unsafe extern "system" fn(dptr: CUdeviceptr) -> CUresult;
type CuMemcpyHtoDV2Fn = unsafe extern "system" fn(
    dst_device: CUdeviceptr,
    src_host: *const c_void,
    byte_count: usize,
) -> CUresult;
type CuMemcpyDtoHV2Fn = unsafe extern "system" fn(
    dst_host: *mut c_void,
    src_device: CUdeviceptr,
    byte_count: usize,
) -> CUresult;
type CuMemcpyHtoDAsyncV2Fn = unsafe extern "system" fn(
    dst_device: CUdeviceptr,
    src_host: *const c_void,
    byte_count: usize,
    h_stream: CUstream,
) -> CUresult;
type CuMemcpyDtoHAsyncV2Fn = unsafe extern "system" fn(
    dst_host: *mut c_void,
    src_device: CUdeviceptr,
    byte_count: usize,
    h_stream: CUstream,
) -> CUresult;
type CuMemHostAllocFn =
    unsafe extern "system" fn(pp: *mut *mut c_void, bytesize: usize, flags: c_uint) -> CUresult;
type CuMemFreeHostFn = unsafe extern "system" fn(p: *mut c_void) -> CUresult;
type CuStreamCreateFn =
    unsafe extern "system" fn(ph_stream: *mut CUstream, flags: c_uint) -> CUresult;
type CuStreamSynchronizeFn = unsafe extern "system" fn(h_stream: CUstream) -> CUresult;
type CuStreamDestroyV2Fn = unsafe extern "system" fn(h_stream: CUstream) -> CUresult;
type CuEventCreateFn = unsafe extern "system" fn(ph_event: *mut CUevent, flags: c_uint) -> CUresult;
type CuEventRecordFn = unsafe extern "system" fn(h_event: CUevent, h_stream: CUstream) -> CUresult;
type CuEventSynchronizeFn = unsafe extern "system" fn(h_event: CUevent) -> CUresult;
type CuEventElapsedTimeFn = unsafe extern "system" fn(
    p_milliseconds: *mut f32,
    h_start: CUevent,
    h_end: CUevent,
) -> CUresult;
type CuEventDestroyV2Fn = unsafe extern "system" fn(h_event: CUevent) -> CUresult;
type CuModuleLoadDataFn =
    unsafe extern "system" fn(module: *mut CUmodule, image: *const c_void) -> CUresult;
type CuModuleUnloadFn = unsafe extern "system" fn(hmod: CUmodule) -> CUresult;
type CuModuleGetFunctionFn = unsafe extern "system" fn(
    hfunc: *mut CUfunction,
    hmod: CUmodule,
    name: *const c_char,
) -> CUresult;
type CuLaunchKernelFn = unsafe extern "system" fn(
    f: CUfunction,
    grid_dim_x: c_uint,
    grid_dim_y: c_uint,
    grid_dim_z: c_uint,
    block_dim_x: c_uint,
    block_dim_y: c_uint,
    block_dim_z: c_uint,
    shared_mem_bytes: c_uint,
    h_stream: CUstream,
    kernel_params: *mut *mut c_void,
    extra: *mut *mut c_void,
) -> CUresult;

struct CudaApi {
    lib_handle: *mut c_void,
    // Keep the loaded driver library alive strictly longer than all resolved pointers.
    cu_init: CuInitFn,
    cu_get_error_name: Option<CuGetErrorNameFn>,
    cu_device_get: CuDeviceGetFn,
    cu_device_get_name: CuDeviceGetNameFn,
    cu_device_get_attribute: CuDeviceGetAttributeFn,
    cu_device_primary_ctx_retain: CuDevicePrimaryCtxRetainFn,
    cu_device_primary_ctx_release: CuDevicePrimaryCtxReleaseFn,
    cu_ctx_set_current: CuCtxSetCurrentFn,
    cu_ctx_synchronize: CuCtxSynchronizeFn,
    cu_mem_alloc_v2: CuMemAllocV2Fn,
    cu_mem_free_v2: CuMemFreeV2Fn,
    cu_memcpy_htod_v2: CuMemcpyHtoDV2Fn,
    cu_memcpy_dtoh_v2: CuMemcpyDtoHV2Fn,
    cu_memcpy_htod_async_v2: CuMemcpyHtoDAsyncV2Fn,
    cu_memcpy_dtoh_async_v2: CuMemcpyDtoHAsyncV2Fn,
    cu_mem_host_alloc: CuMemHostAllocFn,
    cu_mem_free_host: CuMemFreeHostFn,
    cu_stream_create: CuStreamCreateFn,
    cu_stream_synchronize: CuStreamSynchronizeFn,
    cu_stream_destroy_v2: CuStreamDestroyV2Fn,
    cu_event_create: CuEventCreateFn,
    cu_event_record: CuEventRecordFn,
    cu_event_synchronize: CuEventSynchronizeFn,
    cu_event_elapsed_time: CuEventElapsedTimeFn,
    cu_event_destroy_v2: CuEventDestroyV2Fn,
    cu_module_load_data: CuModuleLoadDataFn,
    cu_module_unload: CuModuleUnloadFn,
    cu_module_get_function: CuModuleGetFunctionFn,
    cu_launch_kernel: CuLaunchKernelFn,
}

impl CudaApi {
    fn load() -> Result<Self, CudaError> {
        let handle = platform::open_driver()?;
        let load_res = (|| -> Result<Self, CudaError> {
            macro_rules! resolve {
                ($sym:literal, $ty:ty) => {{
                    let raw = unsafe { platform::load_sym(handle, concat!($sym, "\0").as_bytes()) };
                    if raw.is_null() {
                        return Err(CudaError::MissingSymbol($sym));
                    }
                    // SAFETY: `raw` is a non-null symbol address resolved from the CUDA
                    // driver library matching `$ty` in `cuda.h` (A1 axiom).
                    unsafe { std::mem::transmute::<*mut c_void, $ty>(raw) }
                }};
            }

            let err_name_raw = unsafe { platform::load_sym(handle, b"cuGetErrorName\0") };
            let cu_get_error_name = if err_name_raw.is_null() {
                None
            } else {
                // SAFETY: `err_name_raw` matches `cuGetErrorName` in `cuda.h` (A1 axiom).
                Some(unsafe { std::mem::transmute::<*mut c_void, CuGetErrorNameFn>(err_name_raw) })
            };

            // CUDA 13.3 `cuda.h` line 175 remaps `cuEventElapsedTime` to
            // `cuEventElapsedTime_v2` (identical signature); fall back to the
            // unversioned export for older drivers.
            let elapsed_v2 = unsafe { platform::load_sym(handle, b"cuEventElapsedTime_v2\0") };
            let elapsed_raw = if !elapsed_v2.is_null() {
                elapsed_v2
            } else {
                unsafe { platform::load_sym(handle, b"cuEventElapsedTime\0") }
            };
            if elapsed_raw.is_null() {
                return Err(CudaError::MissingSymbol("cuEventElapsedTime_v2"));
            }
            // SAFETY: `elapsed_raw` matches `cuEventElapsedTime[_v2]` in `cuda.h` (A1 axiom).
            let cu_event_elapsed_time =
                unsafe { std::mem::transmute::<*mut c_void, CuEventElapsedTimeFn>(elapsed_raw) };

            Ok(Self {
                lib_handle: handle,
                cu_init: resolve!("cuInit", CuInitFn),
                cu_get_error_name,
                cu_device_get: resolve!("cuDeviceGet", CuDeviceGetFn),
                cu_device_get_name: resolve!("cuDeviceGetName", CuDeviceGetNameFn),
                cu_device_get_attribute: resolve!("cuDeviceGetAttribute", CuDeviceGetAttributeFn),
                cu_device_primary_ctx_retain: resolve!(
                    "cuDevicePrimaryCtxRetain",
                    CuDevicePrimaryCtxRetainFn
                ),
                cu_device_primary_ctx_release: resolve!(
                    "cuDevicePrimaryCtxRelease_v2",
                    CuDevicePrimaryCtxReleaseFn
                ),
                cu_ctx_set_current: resolve!("cuCtxSetCurrent", CuCtxSetCurrentFn),
                cu_ctx_synchronize: resolve!("cuCtxSynchronize", CuCtxSynchronizeFn),
                cu_mem_alloc_v2: resolve!("cuMemAlloc_v2", CuMemAllocV2Fn),
                cu_mem_free_v2: resolve!("cuMemFree_v2", CuMemFreeV2Fn),
                cu_memcpy_htod_v2: resolve!("cuMemcpyHtoD_v2", CuMemcpyHtoDV2Fn),
                cu_memcpy_dtoh_v2: resolve!("cuMemcpyDtoH_v2", CuMemcpyDtoHV2Fn),
                cu_memcpy_htod_async_v2: resolve!("cuMemcpyHtoDAsync_v2", CuMemcpyHtoDAsyncV2Fn),
                cu_memcpy_dtoh_async_v2: resolve!("cuMemcpyDtoHAsync_v2", CuMemcpyDtoHAsyncV2Fn),
                cu_mem_host_alloc: resolve!("cuMemHostAlloc", CuMemHostAllocFn),
                cu_mem_free_host: resolve!("cuMemFreeHost", CuMemFreeHostFn),
                cu_stream_create: resolve!("cuStreamCreate", CuStreamCreateFn),
                cu_stream_synchronize: resolve!("cuStreamSynchronize", CuStreamSynchronizeFn),
                cu_stream_destroy_v2: resolve!("cuStreamDestroy_v2", CuStreamDestroyV2Fn),
                cu_event_create: resolve!("cuEventCreate", CuEventCreateFn),
                cu_event_record: resolve!("cuEventRecord", CuEventRecordFn),
                cu_event_synchronize: resolve!("cuEventSynchronize", CuEventSynchronizeFn),
                cu_event_elapsed_time,
                cu_event_destroy_v2: resolve!("cuEventDestroy_v2", CuEventDestroyV2Fn),
                cu_module_load_data: resolve!("cuModuleLoadData", CuModuleLoadDataFn),
                cu_module_unload: resolve!("cuModuleUnload", CuModuleUnloadFn),
                cu_module_get_function: resolve!("cuModuleGetFunction", CuModuleGetFunctionFn),
                cu_launch_kernel: resolve!("cuLaunchKernel", CuLaunchKernelFn),
            })
        })();

        if load_res.is_err() {
            // SAFETY: No resolved function pointers escape when loading fails.
            unsafe { platform::close_driver(handle) };
        }
        load_res
    }

    fn check(&self, op: &'static str, code: CUresult) -> Result<(), CudaError> {
        if code == CUDA_SUCCESS {
            return Ok(());
        }
        let name = self.cu_get_error_name.and_then(|get_name| {
            let mut ptr: *const c_char = ptr::null();
            // SAFETY: `ptr` is valid writable storage for the static error name pointer.
            let rc = unsafe { get_name(code, &mut ptr) };
            if rc == CUDA_SUCCESS && !ptr.is_null() {
                // SAFETY: Per CUDA contract, `cuGetErrorName` returns a static NUL-terminated string.
                Some(
                    unsafe { CStr::from_ptr(ptr) }
                        .to_string_lossy()
                        .into_owned(),
                )
            } else {
                None
            }
        });
        Err(CudaError::DriverCall { op, code, name })
    }
}

impl Drop for CudaApi {
    fn drop(&mut self) {
        // SAFETY: `CudaApi` is dropped only after every `CudaContextInner`,
        // `CudaModuleInner`, `CudaStream`, `CudaEvent`, `PinnedBuffer`, and
        // `DeviceBuffer` has already dropped.
        unsafe { platform::close_driver(self.lib_handle) };
    }
}

// ---------------------------------------------------------------------------
// Safe RAII wrappers (single-threaded via `Rc` to match CUDA context affinity)
// ---------------------------------------------------------------------------

pub(crate) struct CudaContextInner {
    api: Rc<CudaApi>,
    device: CUdevice,
    context: CUcontext,
}

impl CudaContextInner {
    pub(crate) fn make_current(&self) -> Result<(), CudaError> {
        // SAFETY: `self.context` is retained for the lifetime of `self`.
        let rc = unsafe { (self.api.cu_ctx_set_current)(self.context) };
        self.api.check("cuCtxSetCurrent", rc)
    }
}

impl Drop for CudaContextInner {
    fn drop(&mut self) {
        // SAFETY: `self.device` had its primary context retained once in `CudaContext::new`
        // and all modules/buffers referencing `self` have already been dropped.
        let _ = unsafe { (self.api.cu_device_primary_ctx_release)(self.device) };
    }
}

/// Active CUDA primary context on a single device.
///
/// This type is intentionally `!Send` and `!Sync` because CUDA current-context
/// state is thread-local.
#[derive(Clone)]
pub struct CudaContext {
    inner: Rc<CudaContextInner>,
    device_name: String,
    compute_major: i32,
    compute_minor: i32,
}

impl CudaContext {
    /// Initializes the CUDA driver and retains the primary context for `device_ordinal`.
    pub fn new(device_ordinal: i32) -> Result<Self, CudaError> {
        let api = Rc::new(CudaApi::load()?);

        // SAFETY: Passing `flags = 0` per CUDA Driver API specification.
        let rc = unsafe { (api.cu_init)(0) };
        api.check("cuInit", rc)?;

        let mut device: CUdevice = 0;
        // SAFETY: `device` points to valid writable storage.
        let rc = unsafe { (api.cu_device_get)(&mut device, device_ordinal) };
        api.check("cuDeviceGet", rc)?;

        let mut name_buf = [0u8; 256];
        // SAFETY: `name_buf` provides 256 writable bytes for the NUL-terminated name.
        let rc = unsafe {
            (api.cu_device_get_name)(
                name_buf.as_mut_ptr().cast(),
                name_buf.len() as c_int,
                device,
            )
        };
        api.check("cuDeviceGetName", rc)?;
        let device_name = CStr::from_bytes_until_nul(&name_buf)
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_else(|_| String::from_utf8_lossy(&name_buf).into_owned());

        let mut compute_major: c_int = 0;
        // SAFETY: `compute_major` points to valid writable storage.
        let rc = unsafe {
            (api.cu_device_get_attribute)(
                &mut compute_major,
                CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MAJOR,
                device,
            )
        };
        api.check("cuDeviceGetAttribute(MAJOR)", rc)?;

        let mut compute_minor: c_int = 0;
        // SAFETY: `compute_minor` points to valid writable storage.
        let rc = unsafe {
            (api.cu_device_get_attribute)(
                &mut compute_minor,
                CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MINOR,
                device,
            )
        };
        api.check("cuDeviceGetAttribute(MINOR)", rc)?;

        let mut context: CUcontext = ptr::null_mut();
        // SAFETY: `context` receives the retained primary context handle.
        let rc = unsafe { (api.cu_device_primary_ctx_retain)(&mut context, device) };
        api.check("cuDevicePrimaryCtxRetain", rc)?;
        if context.is_null() {
            return Err(CudaError::DriverUnavailable(
                "cuDevicePrimaryCtxRetain returned null context".to_owned(),
            ));
        }

        let inner = Rc::new(CudaContextInner {
            api,
            device,
            context,
        });
        inner.make_current()?;

        Ok(Self {
            inner,
            device_name,
            compute_major,
            compute_minor,
        })
    }

    /// Returns the human-readable GPU name reported by the driver.
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// Returns the device compute capability as `(major, minor)`.
    pub fn compute_capability(&self) -> (i32, i32) {
        (self.compute_major, self.compute_minor)
    }

    pub(crate) fn inner_rc(&self) -> Rc<CudaContextInner> {
        Rc::clone(&self.inner)
    }

    /// Waits for all queued work on this CUDA context to complete.
    pub fn sync(&self) -> Result<(), CudaError> {
        self.inner.make_current()?;
        // SAFETY: `self.inner.context` is live and now current on this thread.
        let rc = unsafe { (self.inner.api.cu_ctx_synchronize)() };
        self.inner.api.check("cuCtxSynchronize", rc)
    }

    /// Compiles and loads a PTX module into this context using `cuModuleLoadData`.
    pub fn load_ptx(&self, ptx_source: &str) -> Result<CudaModule, CudaError> {
        let image = ptx::to_c_string(ptx_source)?;
        self.inner.make_current()?;

        let mut module: CUmodule = ptr::null_mut();
        // SAFETY: `image` is a valid NUL-terminated PTX string alive for the call.
        let rc =
            unsafe { (self.inner.api.cu_module_load_data)(&mut module, image.as_ptr().cast()) };
        self.inner.api.check("cuModuleLoadData", rc)?;
        if module.is_null() {
            return Err(CudaError::DriverUnavailable(
                "cuModuleLoadData returned null module".to_owned(),
            ));
        }

        Ok(CudaModule {
            inner: Rc::new(CudaModuleInner {
                ctx: Rc::clone(&self.inner),
                module,
            }),
        })
    }
}

/// Owned, reusable GPU device memory allocation.
///
/// Zero-length buffers do not call `cuMemAlloc_v2` or `cuMemFree_v2`.
pub struct DeviceBuffer<T: DeviceElement> {
    ctx: Rc<CudaContextInner>,
    ptr: CUdeviceptr,
    len: usize,
    byte_len: usize,
    _marker: PhantomData<T>,
}

impl<T: DeviceElement> DeviceBuffer<T> {
    /// Allocates device storage for `len` elements of `T`.
    pub fn alloc(ctx: &CudaContext, len: usize) -> Result<Self, CudaError> {
        let byte_len = checked_byte_len(len, size_of::<T>())?;
        if byte_len == 0 {
            return Ok(Self {
                ctx: Rc::clone(&ctx.inner),
                ptr: 0,
                len: 0,
                byte_len: 0,
                _marker: PhantomData,
            });
        }

        ctx.inner.make_current()?;
        let mut ptr: CUdeviceptr = 0;
        // SAFETY: `ptr` is valid writable storage and `byte_len > 0`.
        let rc = unsafe { (ctx.inner.api.cu_mem_alloc_v2)(&mut ptr, byte_len) };
        ctx.inner.api.check("cuMemAlloc_v2", rc)?;
        if ptr == 0 {
            return Err(CudaError::DriverUnavailable(
                "cuMemAlloc_v2 returned null device pointer".to_owned(),
            ));
        }

        Ok(Self {
            ctx: Rc::clone(&ctx.inner),
            ptr,
            len,
            byte_len,
            _marker: PhantomData,
        })
    }

    /// Allocates device storage and copies `src` to the device.
    pub fn from_slice(ctx: &CudaContext, src: &[T]) -> Result<Self, CudaError> {
        let mut buf = Self::alloc(ctx, src.len())?;
        buf.copy_from_slice(src)?;
        Ok(buf)
    }

    /// Reuses this device allocation to upload exactly `self.len()` elements.
    pub fn copy_from_slice(&mut self, src: &[T]) -> Result<(), CudaError> {
        if src.len() != self.len {
            return Err(CudaError::LengthMismatch {
                expected: self.len,
                actual: src.len(),
            });
        }
        self.copy_prefix_from_slice(src)
    }

    /// Reuses this device allocation to upload `src` into elements `0..src.len()`.
    pub fn copy_prefix_from_slice(&mut self, src: &[T]) -> Result<(), CudaError> {
        if src.len() > self.len {
            return Err(CudaError::LengthMismatch {
                expected: self.len,
                actual: src.len(),
            });
        }
        if src.is_empty() {
            return Ok(());
        }
        let byte_count = checked_byte_len(src.len(), size_of::<T>())?;
        self.ctx.make_current()?;
        // SAFETY: `self.ptr` holds at least `self.byte_len >= byte_count` bytes,
        // and `src` is a valid immutable slice of `byte_count` initialized bytes.
        let rc =
            unsafe { (self.ctx.api.cu_memcpy_htod_v2)(self.ptr, src.as_ptr().cast(), byte_count) };
        self.ctx.api.check("cuMemcpyHtoD_v2", rc)
    }

    /// Copies all `self.len()` elements from the device into `dst`.
    pub fn copy_to_slice(&self, dst: &mut [T]) -> Result<(), CudaError> {
        if dst.len() != self.len {
            return Err(CudaError::LengthMismatch {
                expected: self.len,
                actual: dst.len(),
            });
        }
        if dst.is_empty() {
            return Ok(());
        }
        self.ctx.make_current()?;
        // SAFETY: `self.ptr` holds `self.byte_len` bytes, and `dst` is a valid
        // exclusively borrowed slice of `self.byte_len` bytes of POD type `T`.
        let rc = unsafe {
            (self.ctx.api.cu_memcpy_dtoh_v2)(dst.as_mut_ptr().cast(), self.ptr, self.byte_len)
        };
        self.ctx.api.check("cuMemcpyDtoH_v2", rc)
    }

    /// Number of elements in this buffer.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Size of this allocation in bytes.
    pub const fn byte_len(&self) -> usize {
        self.byte_len
    }

    /// Returns `true` if the buffer has zero elements.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the raw CUDA device pointer (`0` when empty).
    pub const fn as_raw(&self) -> CUdeviceptr {
        self.ptr
    }

    pub(crate) fn matches_ctx(&self, ctx: &Rc<CudaContextInner>) -> bool {
        Rc::ptr_eq(&self.ctx, ctx)
    }
}

impl<T: DeviceElement> Drop for DeviceBuffer<T> {
    fn drop(&mut self) {
        if self.ptr != 0 {
            let _ = self.ctx.make_current();
            // SAFETY: `self.ptr` was allocated by `cuMemAlloc_v2` in `self.ctx`
            // and is freed exactly once here.
            let _ = unsafe { (self.ctx.api.cu_mem_free_v2)(self.ptr) };
        }
    }
}

/// Owned CUDA execution stream bound to a single [`CudaContext`].
///
/// Intentionally `!Send` and `!Sync` via `Rc`.
pub struct CudaStream {
    ctx: Rc<CudaContextInner>,
    stream: CUstream,
}

impl CudaStream {
    /// Creates a new CUDA stream with `CU_STREAM_DEFAULT` flags.
    pub fn new(ctx: &CudaContext) -> Result<Self, CudaError> {
        ctx.inner.make_current()?;
        let mut stream: CUstream = ptr::null_mut();
        // SAFETY: `stream` is valid writable storage and context is current.
        let rc = unsafe { (ctx.inner.api.cu_stream_create)(&mut stream, CU_STREAM_DEFAULT) };
        ctx.inner.api.check("cuStreamCreate", rc)?;
        if stream.is_null() {
            return Err(CudaError::DriverUnavailable(
                "cuStreamCreate returned null stream".to_owned(),
            ));
        }
        Ok(Self {
            ctx: Rc::clone(&ctx.inner),
            stream,
        })
    }

    /// Blocks until all previously enqueued work on this stream completes.
    pub fn sync(&self) -> Result<(), CudaError> {
        self.ctx.make_current()?;
        // SAFETY: `self.stream` is a live stream handle in `self.ctx`.
        let rc = unsafe { (self.ctx.api.cu_stream_synchronize)(self.stream) };
        self.ctx.api.check("cuStreamSynchronize", rc)
    }

    /// Returns the raw `CUstream` handle owned by this stream.
    pub const fn as_raw(&self) -> CUstream {
        self.stream
    }

    pub(crate) fn matches_ctx(&self, ctx: &Rc<CudaContextInner>) -> bool {
        Rc::ptr_eq(&self.ctx, ctx)
    }
}

impl Drop for CudaStream {
    fn drop(&mut self) {
        if !self.stream.is_null() {
            let _ = self.ctx.make_current();
            // SAFETY: `self.stream` was created by `cuStreamCreate` in `self.ctx`
            // and is destroyed exactly once here.
            let _ = unsafe { (self.ctx.api.cu_stream_destroy_v2)(self.stream) };
        }
    }
}

/// Owned CUDA timing event bound to a single [`CudaContext`].
///
/// Intentionally `!Send` and `!Sync` via `Rc`.
pub struct CudaEvent {
    ctx: Rc<CudaContextInner>,
    event: CUevent,
}

impl CudaEvent {
    /// Creates a new CUDA timing event with `CU_EVENT_DEFAULT` flags.
    pub fn new(ctx: &CudaContext) -> Result<Self, CudaError> {
        ctx.inner.make_current()?;
        let mut event: CUevent = ptr::null_mut();
        // SAFETY: `event` is valid writable storage and context is current.
        let rc = unsafe { (ctx.inner.api.cu_event_create)(&mut event, CU_EVENT_DEFAULT) };
        ctx.inner.api.check("cuEventCreate", rc)?;
        if event.is_null() {
            return Err(CudaError::DriverUnavailable(
                "cuEventCreate returned null event".to_owned(),
            ));
        }
        Ok(Self {
            ctx: Rc::clone(&ctx.inner),
            event,
        })
    }

    /// Records this event after all prior work submitted to `stream`.
    pub fn record(&self, stream: &CudaStream) -> Result<(), CudaError> {
        if !Rc::ptr_eq(&self.ctx, &stream.ctx) {
            return Err(CudaError::ContextMismatch);
        }
        self.ctx.make_current()?;
        // SAFETY: `self.event` and `stream.stream` are live handles in `self.ctx`.
        let rc = unsafe { (self.ctx.api.cu_event_record)(self.event, stream.stream) };
        self.ctx.api.check("cuEventRecord", rc)
    }

    /// Blocks until the work captured by the most recent `record` completes.
    pub fn sync(&self) -> Result<(), CudaError> {
        self.ctx.make_current()?;
        // SAFETY: `self.event` is a live event handle in `self.ctx`.
        let rc = unsafe { (self.ctx.api.cu_event_synchronize)(self.event) };
        self.ctx.api.check("cuEventSynchronize", rc)
    }

    /// Returns elapsed GPU time in milliseconds between two recorded events.
    pub fn elapsed_ms(start: &CudaEvent, end: &CudaEvent) -> Result<f32, CudaError> {
        if !Rc::ptr_eq(&start.ctx, &end.ctx) {
            return Err(CudaError::ContextMismatch);
        }
        start.ctx.make_current()?;
        let mut ms = 0.0_f32;
        // SAFETY: `ms` is valid writable storage; both events are live handles
        // in the same current context.
        let rc = unsafe { (start.ctx.api.cu_event_elapsed_time)(&mut ms, start.event, end.event) };
        start.ctx.api.check("cuEventElapsedTime", rc)?;
        Ok(ms)
    }
}

impl Drop for CudaEvent {
    fn drop(&mut self) {
        if !self.event.is_null() {
            let _ = self.ctx.make_current();
            // SAFETY: `self.event` was created by `cuEventCreate` in `self.ctx`
            // and is destroyed exactly once here.
            let _ = unsafe { (self.ctx.api.cu_event_destroy_v2)(self.event) };
        }
    }
}

/// Owned page-locked (pinned) host buffer for asynchronous DMA transfers.
///
/// Zero-length buffers do not call `cuMemHostAlloc` or `cuMemFreeHost`.
/// Allocated memory is zero-initialized before being exposed as a slice.
/// Intentionally `!Send` and `!Sync` via `Rc` and `*mut T`.
pub struct PinnedBuffer<T: DeviceElement> {
    ctx: Rc<CudaContextInner>,
    ptr: *mut T,
    len: usize,
    byte_len: usize,
    _marker: PhantomData<T>,
}

impl<T: DeviceElement> PinnedBuffer<T> {
    /// Allocates and zero-initializes page-locked host storage for `len` elements of `T`.
    pub fn alloc(ctx: &CudaContext, len: usize) -> Result<Self, CudaError> {
        let byte_len = checked_byte_len(len, size_of::<T>())?;
        if byte_len == 0 {
            return Ok(Self {
                ctx: Rc::clone(&ctx.inner),
                ptr: ptr::null_mut(),
                len: 0,
                byte_len: 0,
                _marker: PhantomData,
            });
        }

        ctx.inner.make_current()?;
        let mut raw: *mut c_void = ptr::null_mut();
        // SAFETY: `raw` is valid writable storage and `byte_len > 0`.
        let rc = unsafe {
            (ctx.inner.api.cu_mem_host_alloc)(&mut raw, byte_len, CU_MEMHOSTALLOC_DEFAULT)
        };
        ctx.inner.api.check("cuMemHostAlloc", rc)?;
        if raw.is_null() {
            return Err(CudaError::DriverUnavailable(
                "cuMemHostAlloc returned null host pointer".to_owned(),
            ));
        }
        if !(raw as usize).is_multiple_of(align_of::<T>()) {
            // SAFETY: `raw` was returned by `cuMemHostAlloc` and must be freed on error.
            let _ = unsafe { (ctx.inner.api.cu_mem_free_host)(raw) };
            return Err(CudaError::DriverUnavailable(
                "cuMemHostAlloc returned misaligned host pointer".to_owned(),
            ));
        }

        // SAFETY: `raw` owns `byte_len` writable bytes; all-zero bytes are valid
        // for every sealed `DeviceElement` (`f32`, `f64`, `i32`, `u32`, `u16`).
        unsafe { ptr::write_bytes(raw.cast::<u8>(), 0, byte_len) };

        Ok(Self {
            ctx: Rc::clone(&ctx.inner),
            ptr: raw.cast::<T>(),
            len,
            byte_len,
            _marker: PhantomData,
        })
    }

    /// Returns an immutable slice view of this pinned buffer.
    pub fn as_slice(&self) -> &[T] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: `self.ptr` points to `self.len` initialized, aligned elements of `T`
        // owned by `self` and not mutably aliased while `&self` is held.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }

    /// Returns a mutable slice view of this pinned buffer.
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        if self.len == 0 {
            return &mut [];
        }
        // SAFETY: `self.ptr` points to `self.len` initialized, aligned elements of `T`
        // exclusively borrowed via `&mut self`.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }

    /// Number of elements in this buffer.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Size of this allocation in bytes.
    pub const fn byte_len(&self) -> usize {
        self.byte_len
    }

    /// Returns `true` if this buffer has zero elements.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Enqueues an asynchronous host-to-device copy on `stream`.
    ///
    /// **A1 synchronization contract:** Call `stream.sync()` (or synchronize an
    /// event recorded after this copy) before mutating or dropping `self` or
    /// relying on completion.
    pub fn copy_to_device_async(
        &self,
        dst: &mut DeviceBuffer<T>,
        stream: &CudaStream,
    ) -> Result<(), CudaError> {
        if !Rc::ptr_eq(&self.ctx, &dst.ctx) || !Rc::ptr_eq(&self.ctx, &stream.ctx) {
            return Err(CudaError::ContextMismatch);
        }
        if self.len != dst.len {
            return Err(CudaError::LengthMismatch {
                expected: dst.len,
                actual: self.len,
            });
        }
        if self.is_empty() {
            return Ok(());
        }
        self.ctx.make_current()?;
        // SAFETY: `self.ptr` holds `self.byte_len` initialized bytes, `dst.ptr` holds
        // `self.byte_len` device bytes, and all handles belong to `self.ctx`.
        let rc = unsafe {
            (self.ctx.api.cu_memcpy_htod_async_v2)(
                dst.ptr,
                self.ptr.cast(),
                self.byte_len,
                stream.stream,
            )
        };
        self.ctx.api.check("cuMemcpyHtoDAsync_v2", rc)
    }

    /// Enqueues an asynchronous device-to-host copy on `stream`.
    ///
    /// **A1 synchronization contract:** Call `stream.sync()` (or synchronize an
    /// event recorded after this copy) before reading, mutating, or dropping `self`.
    pub fn copy_from_device_async(
        &mut self,
        src: &DeviceBuffer<T>,
        stream: &CudaStream,
    ) -> Result<(), CudaError> {
        if !Rc::ptr_eq(&self.ctx, &src.ctx) || !Rc::ptr_eq(&self.ctx, &stream.ctx) {
            return Err(CudaError::ContextMismatch);
        }
        if self.len != src.len {
            return Err(CudaError::LengthMismatch {
                expected: src.len,
                actual: self.len,
            });
        }
        if self.is_empty() {
            return Ok(());
        }
        self.ctx.make_current()?;
        // SAFETY: `self.ptr` holds `self.byte_len` writable bytes, `src.ptr` holds
        // `self.byte_len` device bytes, and all handles belong to `self.ctx`.
        let rc = unsafe {
            (self.ctx.api.cu_memcpy_dtoh_async_v2)(
                self.ptr.cast(),
                src.ptr,
                self.byte_len,
                stream.stream,
            )
        };
        self.ctx.api.check("cuMemcpyDtoHAsync_v2", rc)
    }
}

impl<T: DeviceElement> Drop for PinnedBuffer<T> {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            let _ = self.ctx.make_current();
            // SAFETY: `self.ptr` was allocated by `cuMemHostAlloc` in `self.ctx`
            // and is freed exactly once here.
            let _ = unsafe { (self.ctx.api.cu_mem_free_host)(self.ptr.cast()) };
        }
    }
}

struct CudaModuleInner {
    ctx: Rc<CudaContextInner>,
    module: CUmodule,
}

impl Drop for CudaModuleInner {
    fn drop(&mut self) {
        if !self.module.is_null() {
            let _ = self.ctx.make_current();
            // SAFETY: `self.module` was returned by `cuModuleLoadData` and is
            // unloaded exactly once after all `CudaFunction` handles drop.
            let _ = unsafe { (self.ctx.api.cu_module_unload)(self.module) };
        }
    }
}

/// Loaded CUDA module holding compiled PTX kernels.
#[derive(Clone)]
pub struct CudaModule {
    inner: Rc<CudaModuleInner>,
}

impl CudaModule {
    /// Looks up a `.visible .entry` kernel by name within this module.
    pub fn function(&self, name: &str) -> Result<CudaFunction, CudaError> {
        let cname = CString::new(name)?;
        self.inner.ctx.make_current()?;

        let mut func: CUfunction = ptr::null_mut();
        // SAFETY: `self.inner.module` is live and `cname` is NUL-terminated.
        let rc = unsafe {
            (self.inner.ctx.api.cu_module_get_function)(
                &mut func,
                self.inner.module,
                cname.as_ptr(),
            )
        };
        self.inner.ctx.api.check("cuModuleGetFunction", rc)?;
        if func.is_null() {
            return Err(CudaError::DriverUnavailable(
                "cuModuleGetFunction returned null function".to_owned(),
            ));
        }

        Ok(CudaFunction {
            module: Rc::clone(&self.inner),
            func,
        })
    }
}

/// Handle to a kernel entry point within a live [`CudaModule`].
#[derive(Clone)]
pub struct CudaFunction {
    module: Rc<CudaModuleInner>,
    func: CUfunction,
}

impl CudaFunction {
    fn launch_raw(
        &self,
        cfg: LaunchConfig,
        params: &mut [*mut c_void],
        sync: bool,
    ) -> Result<(), CudaError> {
        self.launch_raw_on_stream(cfg, params, ptr::null_mut(), sync)
    }

    fn launch_raw_on_stream(
        &self,
        cfg: LaunchConfig,
        params: &mut [*mut c_void],
        stream: CUstream,
        sync: bool,
    ) -> Result<(), CudaError> {
        let ctx = &self.module.ctx;
        ctx.make_current()?;

        // SAFETY: `self.func` belongs to the live `self.module`, `cfg` has been
        // validated against CUDA dimension and buffer-length limits, `stream` is
        // either NULL (default stream) or a live stream in `ctx`, and `params`
        // points to live stack locals matching the kernel's `.param` layout.
        let rc = unsafe {
            (ctx.api.cu_launch_kernel)(
                self.func,
                cfg.grid.x,
                cfg.grid.y,
                cfg.grid.z,
                cfg.block.x,
                cfg.block.y,
                cfg.block.z,
                0,
                stream,
                params.as_mut_ptr(),
                ptr::null_mut(),
            )
        };
        ctx.api.check("cuLaunchKernel", rc)?;

        if sync {
            // SAFETY: Synchronizes the current context so launch/execution errors surface immediately.
            let sync_rc = unsafe { (ctx.api.cu_ctx_synchronize)() };
            ctx.api.check("cuCtxSynchronize", sync_rc)?;
        }
        Ok(())
    }

    fn check_buffer_ctx<T: DeviceElement>(&self, buf: &DeviceBuffer<T>) -> Result<(), CudaError> {
        if Rc::ptr_eq(&self.module.ctx, &buf.ctx) {
            Ok(())
        } else {
            Err(CudaError::ContextMismatch)
        }
    }

    fn check_stream_ctx(&self, stream: &CudaStream) -> Result<(), CudaError> {
        if Rc::ptr_eq(&self.module.ctx, &stream.ctx) {
            Ok(())
        } else {
            Err(CudaError::ContextMismatch)
        }
    }

    /// Launches `vector_add(a, b, out, count)` and waits for completion.
    ///
    /// When `count == 0`, validates context ownership, `block_size`, and buffer specs
    /// and returns `Ok(())` without invoking `cuLaunchKernel`.
    pub fn launch_vector_add(
        &self,
        a: &DeviceBuffer<f32>,
        b: &DeviceBuffer<f32>,
        out: &mut DeviceBuffer<f32>,
        count: u32,
        block_size: u32,
    ) -> Result<(), CudaError> {
        self.launch_vector_add_inner(a, b, out, count, block_size, true)
    }

    /// Queues `vector_add(a, b, out, count)` on the default stream without synchronizing.
    ///
    /// Call [`CudaContext::sync`] before reading `out` or dropping errors from execution.
    pub fn launch_vector_add_async(
        &self,
        a: &DeviceBuffer<f32>,
        b: &DeviceBuffer<f32>,
        out: &mut DeviceBuffer<f32>,
        count: u32,
        block_size: u32,
    ) -> Result<(), CudaError> {
        self.launch_vector_add_inner(a, b, out, count, block_size, false)
    }

    fn launch_vector_add_inner(
        &self,
        a: &DeviceBuffer<f32>,
        b: &DeviceBuffer<f32>,
        out: &mut DeviceBuffer<f32>,
        count: u32,
        block_size: u32,
        sync: bool,
    ) -> Result<(), CudaError> {
        self.check_buffer_ctx(a)?;
        self.check_buffer_ctx(b)?;
        self.check_buffer_ctx(out)?;
        let cfg = LaunchConfig::for_elementwise(count, block_size)?;
        DeviceSliceSpec::binary(a.len(), b.len(), out.len()).validate(count)?;
        if cfg.is_noop() {
            return Ok(());
        }

        let mut a_ptr = a.as_raw();
        let mut b_ptr = b.as_raw();
        let mut out_ptr = out.as_raw();
        let mut count_arg = count;
        let mut params: [*mut c_void; 4] = [
            ptr::addr_of_mut!(a_ptr).cast(),
            ptr::addr_of_mut!(b_ptr).cast(),
            ptr::addr_of_mut!(out_ptr).cast(),
            ptr::addr_of_mut!(count_arg).cast(),
        ];
        self.launch_raw(cfg, &mut params, sync)
    }

    /// Launches `vector_scale(a, out, alpha, count)` and waits for completion.
    ///
    /// When `count == 0`, validates context ownership, `block_size`, and buffer specs
    /// and returns `Ok(())` without invoking `cuLaunchKernel`.
    pub fn launch_vector_scale(
        &self,
        a: &DeviceBuffer<f32>,
        out: &mut DeviceBuffer<f32>,
        alpha: f32,
        count: u32,
        block_size: u32,
    ) -> Result<(), CudaError> {
        self.launch_vector_scale_inner(a, out, alpha, count, block_size, true)
    }

    /// Queues `vector_scale(a, out, alpha, count)` on the default stream without synchronizing.
    ///
    /// Call [`CudaContext::sync`] before reading `out` or observing execution errors.
    pub fn launch_vector_scale_async(
        &self,
        a: &DeviceBuffer<f32>,
        out: &mut DeviceBuffer<f32>,
        alpha: f32,
        count: u32,
        block_size: u32,
    ) -> Result<(), CudaError> {
        self.launch_vector_scale_inner(a, out, alpha, count, block_size, false)
    }

    fn launch_vector_scale_inner(
        &self,
        a: &DeviceBuffer<f32>,
        out: &mut DeviceBuffer<f32>,
        alpha: f32,
        count: u32,
        block_size: u32,
        sync: bool,
    ) -> Result<(), CudaError> {
        self.check_buffer_ctx(a)?;
        self.check_buffer_ctx(out)?;
        let cfg = LaunchConfig::for_elementwise(count, block_size)?;
        DeviceSliceSpec::unary(a.len(), out.len()).validate(count)?;
        if cfg.is_noop() {
            return Ok(());
        }

        let mut a_ptr = a.as_raw();
        let mut out_ptr = out.as_raw();
        let mut alpha_arg = alpha;
        let mut count_arg = count;
        let mut params: [*mut c_void; 4] = [
            ptr::addr_of_mut!(a_ptr).cast(),
            ptr::addr_of_mut!(out_ptr).cast(),
            ptr::addr_of_mut!(alpha_arg).cast(),
            ptr::addr_of_mut!(count_arg).cast(),
        ];
        self.launch_raw(cfg, &mut params, sync)
    }

    /// Launches `vector_axpy(a, b, out, alpha, count)` and waits for completion.
    ///
    /// When `count == 0`, validates context ownership, `block_size`, and buffer specs
    /// and returns `Ok(())` without invoking `cuLaunchKernel`.
    pub fn launch_vector_axpy(
        &self,
        a: &DeviceBuffer<f32>,
        b: &DeviceBuffer<f32>,
        out: &mut DeviceBuffer<f32>,
        alpha: f32,
        count: u32,
        block_size: u32,
    ) -> Result<(), CudaError> {
        let cfg = LaunchConfig::for_elementwise(count, block_size)?;
        self.launch_vector_axpy_inner(a, b, out, alpha, cfg, true)
    }

    /// Queues `vector_axpy(a, b, out, alpha, count)` on the default stream without synchronizing.
    ///
    /// Call [`CudaContext::sync`] before reading `out` or observing execution errors.
    pub fn launch_vector_axpy_async(
        &self,
        a: &DeviceBuffer<f32>,
        b: &DeviceBuffer<f32>,
        out: &mut DeviceBuffer<f32>,
        alpha: f32,
        count: u32,
        block_size: u32,
    ) -> Result<(), CudaError> {
        let cfg = LaunchConfig::for_elementwise(count, block_size)?;
        self.launch_vector_axpy_inner(a, b, out, alpha, cfg, false)
    }

    fn launch_vector_axpy_inner(
        &self,
        a: &DeviceBuffer<f32>,
        b: &DeviceBuffer<f32>,
        out: &mut DeviceBuffer<f32>,
        alpha: f32,
        cfg: LaunchConfig,
        sync: bool,
    ) -> Result<(), CudaError> {
        self.check_buffer_ctx(a)?;
        self.check_buffer_ctx(b)?;
        self.check_buffer_ctx(out)?;
        DeviceSliceSpec::binary(a.len(), b.len(), out.len()).validate(cfg.count)?;
        if cfg.is_noop() {
            return Ok(());
        }

        let mut a_ptr = a.as_raw();
        let mut b_ptr = b.as_raw();
        let mut out_ptr = out.as_raw();
        let mut alpha_arg = alpha;
        let mut count_arg = cfg.count;
        let mut params: [*mut c_void; 5] = [
            ptr::addr_of_mut!(a_ptr).cast(),
            ptr::addr_of_mut!(b_ptr).cast(),
            ptr::addr_of_mut!(out_ptr).cast(),
            ptr::addr_of_mut!(alpha_arg).cast(),
            ptr::addr_of_mut!(count_arg).cast(),
        ];
        self.launch_raw(cfg, &mut params, sync)
    }

    /// Enqueues `vector_add(a, b, out, cfg.count)` on `stream` without synchronizing.
    pub fn launch_vector_add_on_stream(
        &self,
        a: &DeviceBuffer<f32>,
        b: &DeviceBuffer<f32>,
        out: &mut DeviceBuffer<f32>,
        cfg: LaunchConfig,
        stream: &CudaStream,
    ) -> Result<(), CudaError> {
        self.check_stream_ctx(stream)?;
        self.check_buffer_ctx(a)?;
        self.check_buffer_ctx(b)?;
        self.check_buffer_ctx(out)?;
        if cfg.is_noop() {
            DeviceSliceSpec::binary(a.len(), b.len(), out.len()).validate(cfg.count)?;
            if cfg.block.x == 0 || cfg.block.y == 0 || cfg.block.z == 0 {
                return Err(LaunchError::ZeroBlockDim.into());
            }
            let threads = cfg
                .block
                .checked_product()
                .ok_or(LaunchError::BlockTooLarge {
                    threads: u32::MAX,
                    max: MAX_THREADS_PER_BLOCK,
                })?;
            if threads > MAX_THREADS_PER_BLOCK {
                return Err(LaunchError::BlockTooLarge {
                    threads,
                    max: MAX_THREADS_PER_BLOCK,
                }
                .into());
            }
            return Ok(());
        }
        validate_launch(cfg.grid, cfg.block, cfg.count, a.len(), b.len(), out.len())?;

        let mut a_ptr = a.as_raw();
        let mut b_ptr = b.as_raw();
        let mut out_ptr = out.as_raw();
        let mut count_arg = cfg.count;
        let mut params: [*mut c_void; 4] = [
            ptr::addr_of_mut!(a_ptr).cast(),
            ptr::addr_of_mut!(b_ptr).cast(),
            ptr::addr_of_mut!(out_ptr).cast(),
            ptr::addr_of_mut!(count_arg).cast(),
        ];
        self.launch_raw_on_stream(cfg, &mut params, stream.as_raw(), false)
    }

    /// Enqueues vectorized 128-bit `vector_add_v4(a, b, out, cfg.count)` on `stream`.
    ///
    /// Validates 16-byte alignment on all three device pointers, context ownership,
    /// launch dimensions, and buffer bounds.
    pub fn launch_vector_add_v4_on_stream(
        &self,
        a: &DeviceBuffer<f32>,
        b: &DeviceBuffer<f32>,
        out: &mut DeviceBuffer<f32>,
        cfg: LaunchConfig,
        stream: &CudaStream,
    ) -> Result<(), CudaError> {
        self.check_stream_ctx(stream)?;
        self.check_buffer_ctx(a)?;
        self.check_buffer_ctx(b)?;
        self.check_buffer_ctx(out)?;
        validate_vec4_alignment(a.as_raw(), b.as_raw(), out.as_raw())?;
        validate_launch_vec4(cfg, a.len(), b.len(), out.len())?;
        if cfg.is_noop() {
            return Ok(());
        }

        let mut a_ptr = a.as_raw();
        let mut b_ptr = b.as_raw();
        let mut out_ptr = out.as_raw();
        let mut count_arg = cfg.count;
        let mut params: [*mut c_void; 4] = [
            ptr::addr_of_mut!(a_ptr).cast(),
            ptr::addr_of_mut!(b_ptr).cast(),
            ptr::addr_of_mut!(out_ptr).cast(),
            ptr::addr_of_mut!(count_arg).cast(),
        ];
        self.launch_raw_on_stream(cfg, &mut params, stream.as_raw(), false)
    }

    /// Enqueues capped grid-stride `vector_add_v4(a, b, out, cfg.count)` on `stream`.
    ///
    /// Accepts any valid non-zero 1D grid (such as [`LaunchConfig::for_elementwise_vec4_grid_stride`])
    /// while enforcing 16-byte alignment, context ownership, and buffer bounds.
    pub fn launch_vector_add_v4_grid_stride_on_stream(
        &self,
        a: &DeviceBuffer<f32>,
        b: &DeviceBuffer<f32>,
        out: &mut DeviceBuffer<f32>,
        cfg: LaunchConfig,
        stream: &CudaStream,
    ) -> Result<(), CudaError> {
        self.check_stream_ctx(stream)?;
        self.check_buffer_ctx(a)?;
        self.check_buffer_ctx(b)?;
        self.check_buffer_ctx(out)?;
        validate_vec4_alignment(a.as_raw(), b.as_raw(), out.as_raw())?;
        validate_launch_vec4_grid_stride(cfg, a.len(), b.len(), out.len())?;
        if cfg.is_noop() {
            return Ok(());
        }

        let mut a_ptr = a.as_raw();
        let mut b_ptr = b.as_raw();
        let mut out_ptr = out.as_raw();
        let mut count_arg = cfg.count;
        let mut params: [*mut c_void; 4] = [
            ptr::addr_of_mut!(a_ptr).cast(),
            ptr::addr_of_mut!(b_ptr).cast(),
            ptr::addr_of_mut!(out_ptr).cast(),
            ptr::addr_of_mut!(count_arg).cast(),
        ];
        self.launch_raw_on_stream(cfg, &mut params, stream.as_raw(), false)
    }

    /// Enqueues `reduce_sum_f32(input, partial_out, cfg.count)` on `stream`.
    ///
    /// Requires `cfg.block == Dim3::linear(256)` and `partial_out.len() >= cfg.grid.x`.
    pub fn launch_reduce_sum_f32_on_stream(
        &self,
        input: &DeviceBuffer<f32>,
        partial_out: &mut DeviceBuffer<f32>,
        cfg: LaunchConfig,
        stream: &CudaStream,
    ) -> Result<(), CudaError> {
        self.check_stream_ctx(stream)?;
        self.check_buffer_ctx(input)?;
        self.check_buffer_ctx(partial_out)?;
        validate_reduce_256(cfg, input.len(), partial_out.len())?;
        if cfg.is_noop() {
            return Ok(());
        }

        let mut in_ptr = input.as_raw();
        let mut out_ptr = partial_out.as_raw();
        let mut count_arg = cfg.count;
        let mut params: [*mut c_void; 3] = [
            ptr::addr_of_mut!(in_ptr).cast(),
            ptr::addr_of_mut!(out_ptr).cast(),
            ptr::addr_of_mut!(count_arg).cast(),
        ];
        self.launch_raw_on_stream(cfg, &mut params, stream.as_raw(), false)
    }

    /// Enqueues 16x16 shared-memory tiled `matmul_tiled_f32(a, b, c, m, n, k)` on `stream`.
    ///
    /// Computes `C (m x n) = A (m x k) * B (k x n)`. When `m == 0 || n == 0`,
    /// validates context ownership and buffer sizes and returns `Ok(())`.
    pub fn launch_matmul_tiled_f32_on_stream(
        &self,
        a: &DeviceBuffer<f32>,
        b: &DeviceBuffer<f32>,
        c: &mut DeviceBuffer<f32>,
        dims: MatmulDims,
        stream: &CudaStream,
    ) -> Result<(), CudaError> {
        let cfg = LaunchConfig::for_matmul_2d(dims.m, dims.n, MATMUL_TILE_SIZE)?;
        self.launch_matmul_common(a, b, c, dims, cfg, stream)
    }

    /// Enqueues vectorized 128-bit `reduce_sum_v4_f32(input, partial_out, cfg.count)` on `stream`.
    ///
    /// Requires 16-byte alignment on `input`, `cfg.block == Dim3::linear(256)`,
    /// and `partial_out.len() >= cfg.grid.x`.
    pub fn launch_reduce_sum_v4_f32_on_stream(
        &self,
        input: &DeviceBuffer<f32>,
        partial_out: &mut DeviceBuffer<f32>,
        cfg: LaunchConfig,
        stream: &CudaStream,
    ) -> Result<(), CudaError> {
        self.check_stream_ctx(stream)?;
        self.check_buffer_ctx(input)?;
        self.check_buffer_ctx(partial_out)?;
        validate_reduce_v4_256(cfg, input.len(), partial_out.len(), input.as_raw())?;
        if cfg.is_noop() {
            return Ok(());
        }

        let mut in_ptr = input.as_raw();
        let mut out_ptr = partial_out.as_raw();
        let mut count_arg = cfg.count;
        let mut params: [*mut c_void; 3] = [
            ptr::addr_of_mut!(in_ptr).cast(),
            ptr::addr_of_mut!(out_ptr).cast(),
            ptr::addr_of_mut!(count_arg).cast(),
        ];
        self.launch_raw_on_stream(cfg, &mut params, stream.as_raw(), false)
    }

    /// Enqueues register-tiled `matmul_regtiled_f32(a, b, c, m, n, k)` on `stream`.
    ///
    /// Computes `C (m x n) = A (m x k) * B (k x n)`. When `m == 0 || n == 0`,
    /// validates context ownership and buffer sizes and returns `Ok(())`.
    pub fn launch_matmul_regtiled_f32_on_stream(
        &self,
        a: &DeviceBuffer<f32>,
        b: &DeviceBuffer<f32>,
        c: &mut DeviceBuffer<f32>,
        dims: MatmulDims,
        stream: &CudaStream,
    ) -> Result<(), CudaError> {
        let cfg = LaunchConfig::for_matmul_regtiled(dims.m, dims.n)?;
        self.launch_matmul_common(a, b, c, dims, cfg, stream)
    }

    /// Enqueues Tensor Core `matmul_tf32_tc(a, b, c, m, n, k)` on `stream`.
    ///
    /// Computes `C (m x n) = A (m x k) * B (k x n)` using `mma.sync.aligned.m16n8k8`
    /// with TF32 inputs and FP32 accumulation (requires `sm_80`+). When
    /// `m == 0 || n == 0`, validates context ownership and buffer sizes and returns `Ok(())`.
    pub fn launch_matmul_tf32_tc_on_stream(
        &self,
        a: &DeviceBuffer<f32>,
        b: &DeviceBuffer<f32>,
        c: &mut DeviceBuffer<f32>,
        dims: MatmulDims,
        stream: &CudaStream,
    ) -> Result<(), CudaError> {
        let cfg = LaunchConfig::for_matmul_tf32_tc(dims.m, dims.n)?;
        self.launch_matmul_common(a, b, c, dims, cfg, stream)
    }

    fn launch_matmul_common(
        &self,
        a: &DeviceBuffer<f32>,
        b: &DeviceBuffer<f32>,
        c: &mut DeviceBuffer<f32>,
        dims: MatmulDims,
        cfg: LaunchConfig,
        stream: &CudaStream,
    ) -> Result<(), CudaError> {
        self.check_stream_ctx(stream)?;
        self.check_buffer_ctx(a)?;
        self.check_buffer_ctx(b)?;
        self.check_buffer_ctx(c)?;
        validate_matmul(dims.m, dims.n, dims.k, a.len(), b.len(), c.len())?;
        if cfg.is_noop() {
            return Ok(());
        }

        let mut a_ptr = a.as_raw();
        let mut b_ptr = b.as_raw();
        let mut c_ptr = c.as_raw();
        let mut m_arg = dims.m;
        let mut n_arg = dims.n;
        let mut k_arg = dims.k;
        let mut params: [*mut c_void; 6] = [
            ptr::addr_of_mut!(a_ptr).cast(),
            ptr::addr_of_mut!(b_ptr).cast(),
            ptr::addr_of_mut!(c_ptr).cast(),
            ptr::addr_of_mut!(m_arg).cast(),
            ptr::addr_of_mut!(n_arg).cast(),
            ptr::addr_of_mut!(k_arg).cast(),
        ];
        self.launch_raw_on_stream(cfg, &mut params, stream.as_raw(), false)
    }
}
