// SPDX-License-Identifier: MIT OR Apache-2.0

use crate::{Backend, Display, FrameFormat, PixelFormat};
use std::{io, os::fd::RawFd, ptr, slice};

#[repr(C)]
pub struct DisplayBackendsHandle {
    display: Display,
}

fn error_code(error: &io::Error) -> libc::c_int {
    error.raw_os_error().unwrap_or(libc::EIO)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn display_backends_create(
    backend: u32,
    bus_fd: RawFd,
    control_fd: RawFd,
    output: *mut *mut DisplayBackendsHandle,
) -> libc::c_int {
    // SAFETY: the caller reserves an exclusive output slot, which need not
    // have an initial value. Reject null before writing the failure default.
    let Some(output) = (unsafe {
        output
            .cast::<std::mem::MaybeUninit<*mut DisplayBackendsHandle>>()
            .as_mut()
    }) else {
        return libc::EINVAL;
    };
    output.write(ptr::null_mut());
    let backend = match Backend::try_from(backend) {
        Ok(backend) => backend,
        Err(error) => return error_code(&error),
    };
    let control = (backend.control_line_count() != 0).then_some(control_fd);
    match Display::from_raw_fds(backend, bus_fd, control) {
        Ok(display) => {
            let handle = Box::new(DisplayBackendsHandle { display });
            output.write(Box::into_raw(handle));
            0
        }
        Err(error) => error_code(&error),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn display_backends_write_frame(
    handle: *mut DisplayBackendsHandle,
    pixel_format: u32,
    width: usize,
    height: usize,
    stride: usize,
    framebuffer: *const u8,
    length: usize,
) -> libc::c_int {
    if handle.is_null() || framebuffer.is_null() {
        return libc::EINVAL;
    }
    let pixel_format = match PixelFormat::try_from(pixel_format) {
        Ok(pixel_format) => pixel_format,
        Err(error) => return error_code(&error),
    };
    let format = match FrameFormat::new(pixel_format, width, height, stride) {
        Ok(format) => format,
        Err(error) => return error_code(&error),
    };
    // SAFETY: the C caller lends a live exclusive display and a disjoint frame.
    unsafe { write_frame(&mut (*handle).display, framebuffer, length, Some(format)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn display_backends_write_native_frame(
    handle: *mut DisplayBackendsHandle,
    framebuffer: *const u8,
    length: usize,
) -> libc::c_int {
    if handle.is_null() || framebuffer.is_null() {
        return libc::EINVAL;
    }
    // SAFETY: the C caller lends a live exclusive display and a disjoint frame.
    unsafe { write_frame(&mut (*handle).display, framebuffer, length, None) }
}

/// # Safety
/// A frame of the expected length must be readable for this call and
/// disjoint from the exclusively borrowed display.
unsafe fn write_frame(
    display: &mut Display,
    framebuffer: *const u8,
    length: usize,
    format: Option<FrameFormat>,
) -> libc::c_int {
    let expected = match format
        .unwrap_or_else(|| display.native_format())
        .required_len()
    {
        Ok(expected) => expected,
        Err(error) => return error_code(&error),
    };
    if length != expected || length > isize::MAX as usize {
        return libc::EINVAL;
    }
    // SAFETY: both callers checked for null and guarantee a readable frame
    // of the declared length, which now matches the format.
    let bytes = unsafe { slice::from_raw_parts(framebuffer, length) };
    let result = match format {
        Some(format) => display.write_frame(bytes, format),
        None => display.write_native_frame(bytes),
    };
    match result {
        Ok(()) => 0,
        Err(error) => error_code(&error),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn display_backends_shutdown(
    handle: *mut DisplayBackendsHandle,
) -> libc::c_int {
    if handle.is_null() {
        return libc::EINVAL;
    }
    // SAFETY: The non-null handle is live and exclusively borrowed by the caller for this operation.
    match unsafe { &mut *handle }.display.shutdown() {
        Ok(()) => 0,
        Err(error) => error_code(&error),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn display_backends_destroy(handle: *mut DisplayBackendsHandle) {
    if !handle.is_null() {
        // SAFETY: The caller returns a handle created by Box::into_raw exactly once.
        drop(unsafe { Box::from_raw(handle) });
    }
}
