// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Zero-dependency dynamic loader and safe RAII wrapper for NVIDIA cuDNN
//! (legacy 2-D convolution forward path in FP32, NCHW, cross-correlation).
//!
//! This module loads `cudnn64_9.dll` / `cudnn64_8.dll` on Windows or
//! `libcudnn.so.9` / `libcudnn.so.8` / `libcudnn.so` on Linux at runtime with
//! zero external crates and zero link-time toolkit dependency. If cuDNN is
//! absent, [`CudnnHandle::new`] returns [`CudaError::DriverUnavailable`].
//!
//! # Soundness
//!
//! cuDNN interop is at assurance level **A1** (CUDA-compatible, not a CUDA
//! clone, per RFC #74, #22, and #297): each foreign function signature below
//! is an unverified axiom mirroring the installed cuDNN 9 headers
//! (`cudnn_graph.h`, `cudnn_ops.h`, and `cudnn_cnn.h`). NVIDIA's cuDNN
//! libraries, driver, firmware, and GPU hardware are trusted.
//! [`CudnnHandle`] is single-threaded (`Rc`, `!Send`/`!Sync`) and retains both
//! the CUDA primary context and the loaded cuDNN library handle strictly longer
//! than the `cudnnHandle_t` and any descriptor created for a call.

use std::error::Error;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fmt;
use std::mem::size_of;
use std::ptr;

use crate::cuda_driver::{platform, CudaContext, CudaError, CudaStream, DeviceBuffer};

/// Opaque cuDNN library context handle (`cudnnHandle_t` in `cudnn_graph.h`).
type CudnnHandleRaw = *mut c_void;
/// Opaque cuDNN tensor descriptor (`cudnnTensorDescriptor_t` in `cudnn_ops.h`).
type CudnnTensorDesc = *mut c_void;
/// Opaque cuDNN filter descriptor (`cudnnFilterDescriptor_t` in `cudnn_ops.h`).
type CudnnFilterDesc = *mut c_void;
/// Opaque cuDNN convolution descriptor (`cudnnConvolutionDescriptor_t` in `cudnn_cnn.h`).
type CudnnConvDesc = *mut c_void;
/// cuDNN status return code (`cudnnStatus_t` in `cudnn_graph.h`).
type CudnnStatus = c_int;

const CUDNN_STATUS_SUCCESS: CudnnStatus = 0;
/// `CUDNN_DATA_FLOAT` from cuDNN 9 `cudnn_graph.h`.
const CUDNN_DATA_FLOAT: c_int = 0;
/// `CUDNN_TENSOR_NCHW` from cuDNN 9 `cudnn_graph.h`.
const CUDNN_TENSOR_NCHW: c_int = 0;
/// `CUDNN_CROSS_CORRELATION` from cuDNN 9 `cudnn_graph.h`.
const CUDNN_CROSS_CORRELATION: c_int = 1;
/// `CUDNN_CONVOLUTION_FWD_ALGO_IMPLICIT_GEMM` from cuDNN 9 `cudnn_ops.h`.
const CUDNN_CONVOLUTION_FWD_ALGO_IMPLICIT_GEMM: c_int = 0;

/// Shape and padding/stride/dilation parameters for one 2-D convolution.
///
/// Layout is NCHW for input (`N, C, H, W`), output (`N, K, OH, OW`), and
/// filter (`K, C, FH, FW`), matching cuDNN with `CUDNN_TENSOR_NCHW`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conv2dShape {
    pub n: u32,
    pub c: u32,
    pub h: u32,
    pub w: u32,
    pub k: u32,
    pub fh: u32,
    pub fw: u32,
    pub pad_h: u32,
    pub pad_w: u32,
    pub stride_h: u32,
    pub stride_w: u32,
    pub dilation_h: u32,
    pub dilation_w: u32,
}

/// Computed output dimensions and validated element counts for [`Conv2dShape`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conv2dDims {
    pub out_h: u32,
    pub out_w: u32,
    pub input_elems: usize,
    pub filter_elems: usize,
    pub output_elems: usize,
}

/// Validation failure for a 2-D convolution shape or its device buffers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conv2dError {
    ZeroDimension {
        field: &'static str,
    },
    ZeroStrideOrDilation {
        field: &'static str,
    },
    DimensionOutOfRange {
        field: &'static str,
        value: u64,
    },
    KernelLargerThanInput {
        axis: &'static str,
        padded: u64,
        kernel: u64,
    },
    ElementCountOverflow {
        buffer: &'static str,
    },
    BufferLengthMismatch {
        buffer: &'static str,
        expected: usize,
        actual: usize,
    },
    OutputDimMismatch {
        expected_n: u32,
        expected_c: u32,
        expected_h: u32,
        expected_w: u32,
        actual_n: i32,
        actual_c: i32,
        actual_h: i32,
        actual_w: i32,
    },
}

impl fmt::Display for Conv2dError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ZeroDimension { field } => {
                write!(f, "{field} must be non-zero")
            }
            Self::ZeroStrideOrDilation { field } => {
                write!(f, "{field} must be non-zero")
            }
            Self::DimensionOutOfRange { field, value } => {
                write!(f, "{field} = {value} does not fit in cuDNN i32 parameter")
            }
            Self::KernelLargerThanInput {
                axis,
                padded,
                kernel,
            } => write!(
                f,
                "{axis} effective kernel {kernel} exceeds padded input {padded}"
            ),
            Self::ElementCountOverflow { buffer } => {
                write!(f, "{buffer} element count overflows usize bytes")
            }
            Self::BufferLengthMismatch {
                buffer,
                expected,
                actual,
            } => write!(
                f,
                "{buffer} buffer length {actual} does not match expected {expected}"
            ),
            Self::OutputDimMismatch {
                expected_n,
                expected_c,
                expected_h,
                expected_w,
                actual_n,
                actual_c,
                actual_h,
                actual_w,
            } => write!(
                f,
                "cuDNN output dims ({actual_n}, {actual_c}, {actual_h}, {actual_w}) differ from expected ({expected_n}, {expected_c}, {expected_h}, {expected_w})"
            ),
        }
    }
}

impl Error for Conv2dError {}

fn checked_i32(field: &'static str, value: u32) -> Result<i32, Conv2dError> {
    i32::try_from(value).map_err(|_| Conv2dError::DimensionOutOfRange {
        field,
        value: u64::from(value),
    })
}

fn conv_out_dim(
    axis: &'static str,
    input: u32,
    pad: u32,
    filter: u32,
    stride: u32,
    dilation: u32,
) -> Result<u32, Conv2dError> {
    let padded = u64::from(input) + 2 * u64::from(pad);
    let kernel = u64::from(filter - 1) * u64::from(dilation) + 1;
    if padded < kernel {
        return Err(Conv2dError::KernelLargerThanInput {
            axis,
            padded,
            kernel,
        });
    }
    let out = (padded - kernel) / u64::from(stride) + 1;
    u32::try_from(out).map_err(|_| Conv2dError::DimensionOutOfRange {
        field: axis,
        value: out,
    })
}

fn checked_elems(
    buffer: &'static str,
    dims: impl IntoIterator<Item = usize>,
) -> Result<usize, Conv2dError> {
    let mut elems = 1usize;
    for dim in dims {
        elems = elems
            .checked_mul(dim)
            .ok_or(Conv2dError::ElementCountOverflow { buffer })?;
    }
    elems
        .checked_mul(size_of::<f32>())
        .map(|_| elems)
        .ok_or(Conv2dError::ElementCountOverflow { buffer })
}

impl Conv2dShape {
    /// Validates all dimensions and computes output dims and element counts.
    ///
    /// All parameters must be non-zero except the two paddings, must fit a
    /// cuDNN `int`, and the padded input must hold the dilated filter.
    pub fn validate(&self) -> Result<Conv2dDims, Conv2dError> {
        for (field, value) in [
            ("n", self.n),
            ("c", self.c),
            ("h", self.h),
            ("w", self.w),
            ("k", self.k),
            ("fh", self.fh),
            ("fw", self.fw),
        ] {
            if value == 0 {
                return Err(Conv2dError::ZeroDimension { field });
            }
        }
        for (field, value) in [
            ("stride_h", self.stride_h),
            ("stride_w", self.stride_w),
            ("dilation_h", self.dilation_h),
            ("dilation_w", self.dilation_w),
        ] {
            if value == 0 {
                return Err(Conv2dError::ZeroStrideOrDilation { field });
            }
        }
        for (field, value) in [
            ("n", self.n),
            ("c", self.c),
            ("h", self.h),
            ("w", self.w),
            ("k", self.k),
            ("fh", self.fh),
            ("fw", self.fw),
            ("pad_h", self.pad_h),
            ("pad_w", self.pad_w),
            ("stride_h", self.stride_h),
            ("stride_w", self.stride_w),
            ("dilation_h", self.dilation_h),
            ("dilation_w", self.dilation_w),
        ] {
            checked_i32(field, value)?;
        }

        let out_h = conv_out_dim(
            "h",
            self.h,
            self.pad_h,
            self.fh,
            self.stride_h,
            self.dilation_h,
        )?;
        let out_w = conv_out_dim(
            "w",
            self.w,
            self.pad_w,
            self.fw,
            self.stride_w,
            self.dilation_w,
        )?;
        checked_i32("out_h", out_h)?;
        checked_i32("out_w", out_w)?;

        let input_elems = checked_elems(
            "input",
            [
                self.n as usize,
                self.c as usize,
                self.h as usize,
                self.w as usize,
            ],
        )?;
        let filter_elems = checked_elems(
            "filter",
            [
                self.k as usize,
                self.c as usize,
                self.fh as usize,
                self.fw as usize,
            ],
        )?;
        let output_elems = checked_elems(
            "output",
            [
                self.n as usize,
                self.k as usize,
                out_h as usize,
                out_w as usize,
            ],
        )?;

        Ok(Conv2dDims {
            out_h,
            out_w,
            input_elems,
            filter_elems,
            output_elems,
        })
    }

    /// Validates the shape and requires exact input/filter/output lengths.
    pub fn validate_lengths(
        &self,
        input_len: usize,
        filter_len: usize,
        output_len: usize,
    ) -> Result<Conv2dDims, Conv2dError> {
        let dims = self.validate()?;
        for (buffer, expected, actual) in [
            ("input", dims.input_elems, input_len),
            ("filter", dims.filter_elems, filter_len),
            ("output", dims.output_elems, output_len),
        ] {
            if expected != actual {
                return Err(Conv2dError::BufferLengthMismatch {
                    buffer,
                    expected,
                    actual,
                });
            }
        }
        Ok(dims)
    }
}

/// Returns the static cuDNN status name for `code` (fallback when
/// `cudnnGetErrorString` is unavailable or returns an empty string).
pub fn cudnn_status_name(code: c_int) -> &'static str {
    match code {
        0 => "CUDNN_STATUS_SUCCESS",
        1001 => "CUDNN_STATUS_NOT_INITIALIZED",
        1002 => "CUDNN_STATUS_SUBLIBRARY_VERSION_MISMATCH",
        1003 => "CUDNN_STATUS_SERIALIZATION_VERSION_MISMATCH",
        1004 => "CUDNN_STATUS_DEPRECATED",
        1005 => "CUDNN_STATUS_LICENSE_ERROR",
        1006 => "CUDNN_STATUS_RUNTIME_IN_PROGRESS",
        1007 => "CUDNN_STATUS_RUNTIME_FP_OVERFLOW",
        1008 => "CUDNN_STATUS_SUBLIBRARY_LOADING_FAILED",
        2000 => "CUDNN_STATUS_BAD_PARAM",
        2001 => "CUDNN_STATUS_INVALID_VALUE",
        2002 => "CUDNN_STATUS_BAD_PARAM_NULL_POINTER",
        2003 => "CUDNN_STATUS_BAD_PARAM_MISALIGNED_POINTER",
        2004 => "CUDNN_STATUS_BAD_PARAM_NOT_FINALIZED",
        2005 => "CUDNN_STATUS_BAD_PARAM_OUT_OF_BOUND",
        2006 => "CUDNN_STATUS_BAD_PARAM_SIZE_INSUFFICIENT",
        2007 => "CUDNN_STATUS_BAD_PARAM_STREAM_MISMATCH",
        2008 => "CUDNN_STATUS_BAD_PARAM_SHAPE_MISMATCH",
        2009 => "CUDNN_STATUS_BAD_PARAM_DUPLICATED_ENTRIES",
        2010 => "CUDNN_STATUS_BAD_PARAM_ATTRIBUTE_TYPE",
        2011 => "CUDNN_STATUS_BAD_PARAM_CUDA_GRAPH_MISMATCH",
        2012 => "CUDNN_STATUS_BAD_PARAM_DESCRIPTOR_TYPE",
        3000 => "CUDNN_STATUS_NOT_SUPPORTED",
        3001 => "CUDNN_STATUS_NOT_SUPPORTED_GRAPH_PATTERN",
        3002 => "CUDNN_STATUS_NOT_SUPPORTED_SHAPE",
        3003 => "CUDNN_STATUS_NOT_SUPPORTED_DATA_TYPE",
        3004 => "CUDNN_STATUS_NOT_SUPPORTED_LAYOUT",
        3005 => "CUDNN_STATUS_NOT_SUPPORTED_INCOMPATIBLE_CUDA_DRIVER",
        3006 => "CUDNN_STATUS_NOT_SUPPORTED_INCOMPATIBLE_CUDART",
        3007 => "CUDNN_STATUS_NOT_SUPPORTED_ARCH_MISMATCH",
        3008 => "CUDNN_STATUS_NOT_SUPPORTED_RUNTIME_PREREQUISITE_MISSING",
        3009 => "CUDNN_STATUS_NOT_SUPPORTED_SUBLIBRARY_UNAVAILABLE",
        3010 => "CUDNN_STATUS_NOT_SUPPORTED_SHARED_MEMORY_INSUFFICIENT",
        3011 => "CUDNN_STATUS_NOT_SUPPORTED_PADDING",
        3012 => "CUDNN_STATUS_NOT_SUPPORTED_BAD_LAUNCH_PARAM",
        3013 => "CUDNN_STATUS_NOT_SUPPORTED_CUDA_GRAPH_NATIVE_API",
        3014 => "CUDNN_STATUS_NOT_SUPPORTED_INVALID_DYNAMIC_SHAPE",
        4000 => "CUDNN_STATUS_INTERNAL_ERROR",
        4001 => "CUDNN_STATUS_INTERNAL_ERROR_COMPILATION_FAILED",
        4002 => "CUDNN_STATUS_INTERNAL_ERROR_UNEXPECTED_VALUE",
        4003 => "CUDNN_STATUS_INTERNAL_ERROR_HOST_ALLOCATION_FAILED",
        4004 => "CUDNN_STATUS_INTERNAL_ERROR_DEVICE_ALLOCATION_FAILED",
        4005 => "CUDNN_STATUS_INTERNAL_ERROR_BAD_LAUNCH_PARAM",
        4006 => "CUDNN_STATUS_INTERNAL_ERROR_TEXTURE_CREATION_FAILED",
        5000 => "CUDNN_STATUS_EXECUTION_FAILED",
        5001 => "CUDNN_STATUS_EXECUTION_FAILED_CUDA_DRIVER",
        5002 => "CUDNN_STATUS_EXECUTION_FAILED_CUBLAS",
        5003 => "CUDNN_STATUS_EXECUTION_FAILED_CUDART",
        5004 => "CUDNN_STATUS_EXECUTION_FAILED_CURAND",
        _ => "CUDNN_STATUS_UNKNOWN",
    }
}

// # Soundness
//
// A1 axioms mirroring the installed cuDNN 9 headers (`CUDNNWINAPI` is
// `__stdcall` on Windows and empty on Linux, matching Rust's `extern "system"`).
// Callers must pass a live `cudnnHandle_t`, descriptors created and configured
// in the same context, valid host `alpha`/`beta` pointers, and valid device
// pointers sized for the declared descriptors.
type CudnnCreateFn = unsafe extern "system" fn(handle: *mut CudnnHandleRaw) -> CudnnStatus;
type CudnnDestroyFn = unsafe extern "system" fn(handle: CudnnHandleRaw) -> CudnnStatus;
type CudnnSetStreamFn =
    unsafe extern "system" fn(handle: CudnnHandleRaw, stream_id: *mut c_void) -> CudnnStatus;
type CudnnGetErrorStringFn = unsafe extern "system" fn(status: CudnnStatus) -> *const c_char;
type CudnnCreateTensorDescriptorFn =
    unsafe extern "system" fn(tensor_desc: *mut CudnnTensorDesc) -> CudnnStatus;
type CudnnDestroyTensorDescriptorFn =
    unsafe extern "system" fn(tensor_desc: CudnnTensorDesc) -> CudnnStatus;
type CudnnSetTensor4dDescriptorFn = unsafe extern "system" fn(
    tensor_desc: CudnnTensorDesc,
    format: c_int,
    data_type: c_int,
    n: c_int,
    c: c_int,
    h: c_int,
    w: c_int,
) -> CudnnStatus;
type CudnnCreateFilterDescriptorFn =
    unsafe extern "system" fn(filter_desc: *mut CudnnFilterDesc) -> CudnnStatus;
type CudnnDestroyFilterDescriptorFn =
    unsafe extern "system" fn(filter_desc: CudnnFilterDesc) -> CudnnStatus;
type CudnnSetFilter4dDescriptorFn = unsafe extern "system" fn(
    filter_desc: CudnnFilterDesc,
    data_type: c_int,
    format: c_int,
    k: c_int,
    c: c_int,
    h: c_int,
    w: c_int,
) -> CudnnStatus;
type CudnnCreateConvolutionDescriptorFn =
    unsafe extern "system" fn(conv_desc: *mut CudnnConvDesc) -> CudnnStatus;
type CudnnDestroyConvolutionDescriptorFn =
    unsafe extern "system" fn(conv_desc: CudnnConvDesc) -> CudnnStatus;
type CudnnSetConvolution2dDescriptorFn = unsafe extern "system" fn(
    conv_desc: CudnnConvDesc,
    pad_h: c_int,
    pad_w: c_int,
    u: c_int,
    v: c_int,
    dilation_h: c_int,
    dilation_w: c_int,
    mode: c_int,
    compute_type: c_int,
) -> CudnnStatus;
type CudnnGetConvolution2dForwardOutputDimFn = unsafe extern "system" fn(
    conv_desc: CudnnConvDesc,
    input_tensor_desc: CudnnTensorDesc,
    filter_desc: CudnnFilterDesc,
    n: *mut c_int,
    c: *mut c_int,
    h: *mut c_int,
    w: *mut c_int,
) -> CudnnStatus;
type CudnnGetConvolutionForwardWorkspaceSizeFn = unsafe extern "system" fn(
    handle: CudnnHandleRaw,
    x_desc: CudnnTensorDesc,
    w_desc: CudnnFilterDesc,
    conv_desc: CudnnConvDesc,
    y_desc: CudnnTensorDesc,
    algo: c_int,
    size_in_bytes: *mut usize,
) -> CudnnStatus;
type CudnnConvolutionForwardFn = unsafe extern "system" fn(
    handle: CudnnHandleRaw,
    alpha: *const c_void,
    x_desc: CudnnTensorDesc,
    x: *const c_void,
    w_desc: CudnnFilterDesc,
    w: *const c_void,
    conv_desc: CudnnConvDesc,
    algo: c_int,
    work_space: *mut c_void,
    work_space_size_in_bytes: usize,
    beta: *const c_void,
    y_desc: CudnnTensorDesc,
    y: *mut c_void,
) -> CudnnStatus;

#[cfg(target_os = "windows")]
fn open_cudnn_library() -> Result<*mut c_void, CudaError> {
    for candidate in ["cudnn64_9.dll", "cudnn64_8.dll"] {
        if let Ok(c_name) = CString::new(candidate) {
            let handle = platform::open_library(&c_name, false);
            if !handle.is_null() {
                return Ok(handle);
            }
        }
    }
    Err(CudaError::DriverUnavailable(
        "could not load cudnn64_9.dll or cudnn64_8.dll".to_owned(),
    ))
}

#[cfg(target_os = "linux")]
fn open_cudnn_library() -> Result<*mut c_void, CudaError> {
    for candidate in ["libcudnn.so.9", "libcudnn.so.8", "libcudnn.so"] {
        if let Ok(c_name) = CString::new(candidate) {
            let handle = platform::open_library(&c_name, false);
            if !handle.is_null() {
                return Ok(handle);
            }
        }
    }
    Err(CudaError::DriverUnavailable(
        "could not load libcudnn.so.9, libcudnn.so.8, or libcudnn.so".to_owned(),
    ))
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn open_cudnn_library() -> Result<*mut c_void, CudaError> {
    Err(CudaError::DriverUnavailable(
        "dynamic cuDNN loading is only implemented for Windows and Linux".to_owned(),
    ))
}

struct CudnnApi {
    lib_handle: *mut c_void,
    cudnn_create: CudnnCreateFn,
    cudnn_destroy: CudnnDestroyFn,
    cudnn_set_stream: CudnnSetStreamFn,
    cudnn_get_error_string: CudnnGetErrorStringFn,
    cudnn_create_tensor_descriptor: CudnnCreateTensorDescriptorFn,
    cudnn_destroy_tensor_descriptor: CudnnDestroyTensorDescriptorFn,
    cudnn_set_tensor4d_descriptor: CudnnSetTensor4dDescriptorFn,
    cudnn_create_filter_descriptor: CudnnCreateFilterDescriptorFn,
    cudnn_destroy_filter_descriptor: CudnnDestroyFilterDescriptorFn,
    cudnn_set_filter4d_descriptor: CudnnSetFilter4dDescriptorFn,
    cudnn_create_convolution_descriptor: CudnnCreateConvolutionDescriptorFn,
    cudnn_destroy_convolution_descriptor: CudnnDestroyConvolutionDescriptorFn,
    cudnn_set_convolution2d_descriptor: CudnnSetConvolution2dDescriptorFn,
    cudnn_get_convolution2d_forward_output_dim: CudnnGetConvolution2dForwardOutputDimFn,
    cudnn_get_convolution_forward_workspace_size: CudnnGetConvolutionForwardWorkspaceSizeFn,
    cudnn_convolution_forward: CudnnConvolutionForwardFn,
}

impl CudnnApi {
    fn load() -> Result<Self, CudaError> {
        let handle = open_cudnn_library()?;
        let load_res = (|| -> Result<Self, CudaError> {
            macro_rules! resolve {
                ($sym:literal, $ty:ty) => {{
                    let raw = unsafe { platform::load_sym(handle, concat!($sym, "\0").as_bytes()) };
                    if raw.is_null() {
                        return Err(CudaError::DriverUnavailable(format!(
                            "cuDNN library lacks symbol `{}`",
                            $sym
                        )));
                    }
                    // SAFETY: `raw` is a non-null symbol address matching `$ty`
                    // in the installed cuDNN 9 headers (A1 axiom).
                    unsafe { std::mem::transmute::<*mut c_void, $ty>(raw) }
                }};
            }

            Ok(Self {
                lib_handle: handle,
                cudnn_create: resolve!("cudnnCreate", CudnnCreateFn),
                cudnn_destroy: resolve!("cudnnDestroy", CudnnDestroyFn),
                cudnn_set_stream: resolve!("cudnnSetStream", CudnnSetStreamFn),
                cudnn_get_error_string: resolve!("cudnnGetErrorString", CudnnGetErrorStringFn),
                cudnn_create_tensor_descriptor: resolve!(
                    "cudnnCreateTensorDescriptor",
                    CudnnCreateTensorDescriptorFn
                ),
                cudnn_destroy_tensor_descriptor: resolve!(
                    "cudnnDestroyTensorDescriptor",
                    CudnnDestroyTensorDescriptorFn
                ),
                cudnn_set_tensor4d_descriptor: resolve!(
                    "cudnnSetTensor4dDescriptor",
                    CudnnSetTensor4dDescriptorFn
                ),
                cudnn_create_filter_descriptor: resolve!(
                    "cudnnCreateFilterDescriptor",
                    CudnnCreateFilterDescriptorFn
                ),
                cudnn_destroy_filter_descriptor: resolve!(
                    "cudnnDestroyFilterDescriptor",
                    CudnnDestroyFilterDescriptorFn
                ),
                cudnn_set_filter4d_descriptor: resolve!(
                    "cudnnSetFilter4dDescriptor",
                    CudnnSetFilter4dDescriptorFn
                ),
                cudnn_create_convolution_descriptor: resolve!(
                    "cudnnCreateConvolutionDescriptor",
                    CudnnCreateConvolutionDescriptorFn
                ),
                cudnn_destroy_convolution_descriptor: resolve!(
                    "cudnnDestroyConvolutionDescriptor",
                    CudnnDestroyConvolutionDescriptorFn
                ),
                cudnn_set_convolution2d_descriptor: resolve!(
                    "cudnnSetConvolution2dDescriptor",
                    CudnnSetConvolution2dDescriptorFn
                ),
                cudnn_get_convolution2d_forward_output_dim: resolve!(
                    "cudnnGetConvolution2dForwardOutputDim",
                    CudnnGetConvolution2dForwardOutputDimFn
                ),
                cudnn_get_convolution_forward_workspace_size: resolve!(
                    "cudnnGetConvolutionForwardWorkspaceSize",
                    CudnnGetConvolutionForwardWorkspaceSizeFn
                ),
                cudnn_convolution_forward: resolve!(
                    "cudnnConvolutionForward",
                    CudnnConvolutionForwardFn
                ),
            })
        })();

        if load_res.is_err() {
            // SAFETY: No resolved function pointers escape when loading fails.
            unsafe { platform::close_library(handle) };
        }
        load_res
    }

    fn status_name(&self, code: CudnnStatus) -> String {
        // SAFETY: `cudnnGetErrorString` returns a static NUL-terminated string
        // or null for any status code.
        let raw = unsafe { (self.cudnn_get_error_string)(code) };
        if raw.is_null() {
            return cudnn_status_name(code).to_owned();
        }
        // SAFETY: `raw` is non-null and NUL-terminated for the static lifetime
        // of the cuDNN library, which outlives `self`.
        let text = unsafe { CStr::from_ptr(raw) }
            .to_string_lossy()
            .into_owned();
        if text.is_empty() {
            cudnn_status_name(code).to_owned()
        } else {
            text
        }
    }

    fn check(&self, op: &'static str, code: CudnnStatus) -> Result<(), CudaError> {
        if code == CUDNN_STATUS_SUCCESS {
            Ok(())
        } else {
            Err(CudaError::DriverCall {
                op,
                code,
                name: Some(self.status_name(code)),
            })
        }
    }
}

impl Drop for CudnnApi {
    fn drop(&mut self) {
        // SAFETY: Descriptors and `cudnnHandle_t` are destroyed before this
        // `CudnnApi` field is dropped, so no calls remain active.
        unsafe { platform::close_library(self.lib_handle) };
    }
}

struct TensorDescriptor<'a> {
    api: &'a CudnnApi,
    raw: CudnnTensorDesc,
}

impl<'a> TensorDescriptor<'a> {
    fn create(api: &'a CudnnApi) -> Result<Self, CudaError> {
        let mut raw: CudnnTensorDesc = ptr::null_mut();
        // SAFETY: `raw` is valid writable storage for the new descriptor.
        let rc = unsafe { (api.cudnn_create_tensor_descriptor)(&mut raw) };
        api.check("cudnnCreateTensorDescriptor", rc)?;
        if raw.is_null() {
            return Err(CudaError::NullHandle("cudnnCreateTensorDescriptor"));
        }
        Ok(Self { api, raw })
    }
}

impl Drop for TensorDescriptor<'_> {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: `self.raw` was returned by `cudnnCreateTensorDescriptor`
            // and is destroyed once here while `self.api` is alive.
            let _ = unsafe { (self.api.cudnn_destroy_tensor_descriptor)(self.raw) };
        }
    }
}

struct FilterDescriptor<'a> {
    api: &'a CudnnApi,
    raw: CudnnFilterDesc,
}

impl<'a> FilterDescriptor<'a> {
    fn create(api: &'a CudnnApi) -> Result<Self, CudaError> {
        let mut raw: CudnnFilterDesc = ptr::null_mut();
        // SAFETY: `raw` is valid writable storage for the new descriptor.
        let rc = unsafe { (api.cudnn_create_filter_descriptor)(&mut raw) };
        api.check("cudnnCreateFilterDescriptor", rc)?;
        if raw.is_null() {
            return Err(CudaError::NullHandle("cudnnCreateFilterDescriptor"));
        }
        Ok(Self { api, raw })
    }
}

impl Drop for FilterDescriptor<'_> {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: `self.raw` was returned by `cudnnCreateFilterDescriptor`
            // and is destroyed once here while `self.api` is alive.
            let _ = unsafe { (self.api.cudnn_destroy_filter_descriptor)(self.raw) };
        }
    }
}

struct ConvDescriptor<'a> {
    api: &'a CudnnApi,
    raw: CudnnConvDesc,
}

impl<'a> ConvDescriptor<'a> {
    fn create(api: &'a CudnnApi) -> Result<Self, CudaError> {
        let mut raw: CudnnConvDesc = ptr::null_mut();
        // SAFETY: `raw` is valid writable storage for the new descriptor.
        let rc = unsafe { (api.cudnn_create_convolution_descriptor)(&mut raw) };
        api.check("cudnnCreateConvolutionDescriptor", rc)?;
        if raw.is_null() {
            return Err(CudaError::NullHandle("cudnnCreateConvolutionDescriptor"));
        }
        Ok(Self { api, raw })
    }
}

impl Drop for ConvDescriptor<'_> {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: `self.raw` was returned by
            // `cudnnCreateConvolutionDescriptor` and is destroyed once here
            // while `self.api` is alive.
            let _ = unsafe { (self.api.cudnn_destroy_convolution_descriptor)(self.raw) };
        }
    }
}

/// Owned cuDNN handle bound to a single [`CudaContext`].
///
/// Intentionally `!Send` and `!Sync` via `Rc` and raw handles. Drop order
/// destroys the cuDNN handle first, then unloads the cuDNN shared library,
/// then releases its reference to the CUDA primary context.
pub struct CudnnHandle {
    handle: CudnnHandleRaw,
    api: CudnnApi,
    ctx: CudaContext,
}

impl CudnnHandle {
    /// Dynamically loads cuDNN and creates a handle bound to `ctx`.
    pub fn new(ctx: &CudaContext) -> Result<Self, CudaError> {
        let api = CudnnApi::load()?;
        let ctx = ctx.clone();
        ctx.inner_rc().make_current()?;

        let mut handle: CudnnHandleRaw = ptr::null_mut();
        // SAFETY: `handle` is valid writable storage and the context is current.
        let rc = unsafe { (api.cudnn_create)(&mut handle) };
        api.check("cudnnCreate", rc)?;
        if handle.is_null() {
            return Err(CudaError::NullHandle("cudnnCreate"));
        }

        Ok(Self { handle, api, ctx })
    }

    /// Computes FP32 `y = conv(x, w)` with `CUDNN_CROSS_CORRELATION`, NCHW
    /// tensors, and filter layout `KCRS`, overwriting every output element.
    ///
    /// When cuDNN requests a non-zero workspace, this call waits for the work
    /// enqueued on `stream` to complete before the workspace buffer is freed.
    /// If `stream.sync` fails, the workspace buffer is leaked on purpose
    /// instead of being freed while the stream may still use it.
    pub fn conv2d_forward(
        &self,
        input: &DeviceBuffer<f32>,
        filter: &DeviceBuffer<f32>,
        output: &mut DeviceBuffer<f32>,
        shape: Conv2dShape,
        stream: &CudaStream,
    ) -> Result<(), CudaError> {
        let ctx_inner = self.ctx.inner_rc();
        if !stream.matches_ctx(&ctx_inner)
            || !input.matches_ctx(&ctx_inner)
            || !filter.matches_ctx(&ctx_inner)
            || !output.matches_ctx(&ctx_inner)
        {
            return Err(CudaError::ContextMismatch);
        }
        let dims = shape.validate_lengths(input.len(), filter.len(), output.len())?;

        let n_i32 = checked_i32("n", shape.n)?;
        let c_i32 = checked_i32("c", shape.c)?;
        let h_i32 = checked_i32("h", shape.h)?;
        let w_i32 = checked_i32("w", shape.w)?;
        let k_i32 = checked_i32("k", shape.k)?;
        let fh_i32 = checked_i32("fh", shape.fh)?;
        let fw_i32 = checked_i32("fw", shape.fw)?;
        let out_h_i32 = checked_i32("out_h", dims.out_h)?;
        let out_w_i32 = checked_i32("out_w", dims.out_w)?;
        let pad_h_i32 = checked_i32("pad_h", shape.pad_h)?;
        let pad_w_i32 = checked_i32("pad_w", shape.pad_w)?;
        let stride_h_i32 = checked_i32("stride_h", shape.stride_h)?;
        let stride_w_i32 = checked_i32("stride_w", shape.stride_w)?;
        let dilation_h_i32 = checked_i32("dilation_h", shape.dilation_h)?;
        let dilation_w_i32 = checked_i32("dilation_w", shape.dilation_w)?;

        self.ctx.inner_rc().make_current()?;
        // SAFETY: `self.handle` and `stream.as_raw()` are live handles in the
        // current context.
        let rc = unsafe { (self.api.cudnn_set_stream)(self.handle, stream.as_raw()) };
        self.api.check("cudnnSetStream", rc)?;

        let x_desc = TensorDescriptor::create(&self.api)?;
        // SAFETY: `x_desc.raw` is a live descriptor and all dims are validated
        // non-zero `i32` values.
        let rc = unsafe {
            (self.api.cudnn_set_tensor4d_descriptor)(
                x_desc.raw,
                CUDNN_TENSOR_NCHW,
                CUDNN_DATA_FLOAT,
                n_i32,
                c_i32,
                h_i32,
                w_i32,
            )
        };
        self.api.check("cudnnSetTensor4dDescriptor(x)", rc)?;

        let y_desc = TensorDescriptor::create(&self.api)?;
        // SAFETY: `y_desc.raw` is a live descriptor and all dims are validated
        // non-zero `i32` values.
        let rc = unsafe {
            (self.api.cudnn_set_tensor4d_descriptor)(
                y_desc.raw,
                CUDNN_TENSOR_NCHW,
                CUDNN_DATA_FLOAT,
                n_i32,
                k_i32,
                out_h_i32,
                out_w_i32,
            )
        };
        self.api.check("cudnnSetTensor4dDescriptor(y)", rc)?;

        let w_desc = FilterDescriptor::create(&self.api)?;
        // SAFETY: `w_desc.raw` is a live filter descriptor and all dims are
        // validated non-zero `i32` values.
        let rc = unsafe {
            (self.api.cudnn_set_filter4d_descriptor)(
                w_desc.raw,
                CUDNN_DATA_FLOAT,
                CUDNN_TENSOR_NCHW,
                k_i32,
                c_i32,
                fh_i32,
                fw_i32,
            )
        };
        self.api.check("cudnnSetFilter4dDescriptor", rc)?;

        let conv_desc = ConvDescriptor::create(&self.api)?;
        // SAFETY: `conv_desc.raw` is a live descriptor and all parameters are
        // validated `i32` values.
        let rc = unsafe {
            (self.api.cudnn_set_convolution2d_descriptor)(
                conv_desc.raw,
                pad_h_i32,
                pad_w_i32,
                stride_h_i32,
                stride_w_i32,
                dilation_h_i32,
                dilation_w_i32,
                CUDNN_CROSS_CORRELATION,
                CUDNN_DATA_FLOAT,
            )
        };
        self.api.check("cudnnSetConvolution2dDescriptor", rc)?;

        let mut actual_n: c_int = 0;
        let mut actual_c: c_int = 0;
        let mut actual_h: c_int = 0;
        let mut actual_w: c_int = 0;
        // SAFETY: Descriptors are live and output pointers are valid writable storage.
        let rc = unsafe {
            (self.api.cudnn_get_convolution2d_forward_output_dim)(
                conv_desc.raw,
                x_desc.raw,
                w_desc.raw,
                &mut actual_n,
                &mut actual_c,
                &mut actual_h,
                &mut actual_w,
            )
        };
        self.api
            .check("cudnnGetConvolution2dForwardOutputDim", rc)?;
        if actual_n != n_i32 || actual_c != k_i32 || actual_h != out_h_i32 || actual_w != out_w_i32
        {
            return Err(CudaError::Conv2d(Conv2dError::OutputDimMismatch {
                expected_n: shape.n,
                expected_c: shape.k,
                expected_h: dims.out_h,
                expected_w: dims.out_w,
                actual_n: actual_n as i32,
                actual_c: actual_c as i32,
                actual_h: actual_h as i32,
                actual_w: actual_w as i32,
            }));
        }

        let mut workspace_bytes: usize = 0;
        // SAFETY: Handle and descriptors are live in the current context and
        // `workspace_bytes` is valid writable storage.
        let rc = unsafe {
            (self.api.cudnn_get_convolution_forward_workspace_size)(
                self.handle,
                x_desc.raw,
                w_desc.raw,
                conv_desc.raw,
                y_desc.raw,
                CUDNN_CONVOLUTION_FWD_ALGO_IMPLICIT_GEMM,
                &mut workspace_bytes,
            )
        };
        self.api
            .check("cudnnGetConvolutionForwardWorkspaceSize", rc)?;

        let workspace = if workspace_bytes == 0 {
            None
        } else {
            let words =
                workspace_bytes
                    .checked_add(size_of::<u32>() - 1)
                    .ok_or(CudaError::Conv2d(Conv2dError::ElementCountOverflow {
                        buffer: "workspace",
                    }))?
                    / size_of::<u32>();
            Some(DeviceBuffer::<u32>::alloc(&self.ctx, words)?)
        };
        let (workspace_ptr, workspace_len) = match &workspace {
            Some(buf) => (buf.as_raw() as usize as *mut c_void, workspace_bytes),
            None => (ptr::null_mut(), 0),
        };

        let alpha = 1.0_f32;
        let beta = 0.0_f32;
        // SAFETY: Shape, buffer lengths, and context membership were validated;
        // descriptors and workspace are live and belong to the current context;
        // `alpha`/`beta` are valid host FP32 scalars.
        let rc = unsafe {
            (self.api.cudnn_convolution_forward)(
                self.handle,
                (&alpha as *const f32).cast(),
                x_desc.raw,
                input.as_raw() as usize as *const c_void,
                w_desc.raw,
                filter.as_raw() as usize as *const c_void,
                conv_desc.raw,
                CUDNN_CONVOLUTION_FWD_ALGO_IMPLICIT_GEMM,
                workspace_ptr,
                workspace_len,
                (&beta as *const f32).cast(),
                y_desc.raw,
                output.as_raw() as usize as *mut c_void,
            )
        };
        let result = self.api.check("cudnnConvolutionForward", rc);
        if workspace.is_some() {
            if let Err(err) = stream.sync() {
                std::mem::forget(workspace);
                return Err(err);
            }
        }
        result
    }
}

impl Drop for CudnnHandle {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            let _ = self.ctx.inner_rc().make_current();
            // SAFETY: `self.handle` was returned by `cudnnCreate` in `self.ctx`
            // and is destroyed before `self.api` unloads the cuDNN library.
            let _ = unsafe { (self.api.cudnn_destroy)(self.handle) };
        }
    }
}

impl From<Conv2dError> for CudaError {
    fn from(err: Conv2dError) -> Self {
        Self::Conv2d(err)
    }
}
