//! Streaming XZ/LZMA and Zstd decompression via `dlopen("liblzma.so.5")` and
//! `dlopen("libzstd.so.1")`, keeping static C libraries (~190 KiB) out of the binary
//! without adding `DT_NEEDED` dependencies.

use std::ffi::{c_char, c_uint, c_void};
use std::io::{self, Read};
use std::sync::OnceLock;

const BUF_SIZE: usize = 16 * 1024;
const LZMA_OK: u32 = 0;
const LZMA_STREAM_END: u32 = 1;
const LZMA_RUN: u32 = 0;
const LZMA_FINISH: u32 = 3;

#[repr(C)]
struct ZstdInBuffer {
    src: *const c_void,
    size: usize,
    pos: usize,
}

#[repr(C)]
struct ZstdOutBuffer {
    dst: *mut c_void,
    size: usize,
    pos: usize,
}

#[repr(C)]
struct LzmaStream {
    next_in: *const u8,
    avail_in: usize,
    total_in: u64,
    next_out: *mut u8,
    avail_out: usize,
    total_out: u64,
    _reserved: [u64; 11],
}

impl Default for LzmaStream {
    fn default() -> Self {
        Self {
            next_in: std::ptr::null(),
            avail_in: 0,
            total_in: 0,
            next_out: std::ptr::null_mut(),
            avail_out: 0,
            total_out: 0,
            _reserved: [0; 11],
        }
    }
}

struct ZstdApi {
    create_dstream: unsafe extern "C" fn() -> *mut c_void,
    free_dstream: unsafe extern "C" fn(*mut c_void) -> usize,
    init_dstream: unsafe extern "C" fn(*mut c_void) -> usize,
    decompress_stream:
        unsafe extern "C" fn(*mut c_void, *mut ZstdOutBuffer, *mut ZstdInBuffer) -> usize,
    is_error: unsafe extern "C" fn(usize) -> c_uint,
}

struct LzmaApi {
    stream_decoder: unsafe extern "C" fn(*mut LzmaStream, u64, u32) -> u32,
    alone_decoder: unsafe extern "C" fn(*mut LzmaStream, u64) -> u32,
    code: unsafe extern "C" fn(*mut LzmaStream, u32) -> u32,
    end: unsafe extern "C" fn(*mut LzmaStream),
}

unsafe fn load_sym<T>(handle: *mut c_void, name: &[u8]) -> Option<T> {
    let ptr = unsafe { libc::dlsym(handle, name.as_ptr().cast::<c_char>()) };
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute_copy(&ptr) })
    }
}

unsafe fn open_lib(names: &[&[u8]]) -> Option<*mut c_void> {
    for name in names {
        let handle = unsafe { libc::dlopen(name.as_ptr().cast::<c_char>(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        if !handle.is_null() {
            return Some(handle);
        }
    }
    None
}

fn zstd_api() -> io::Result<&'static ZstdApi> {
    static API: OnceLock<Option<ZstdApi>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let handle = open_lib(&[b"libzstd.so.1\0", b"libzstd.so\0"])?;
        Some(ZstdApi {
            create_dstream: load_sym(handle, b"ZSTD_createDStream\0")?,
            free_dstream: load_sym(handle, b"ZSTD_freeDStream\0")?,
            init_dstream: load_sym(handle, b"ZSTD_initDStream\0")?,
            decompress_stream: load_sym(handle, b"ZSTD_decompressStream\0")?,
            is_error: load_sym(handle, b"ZSTD_isError\0")?,
        })
    })
    .as_ref()
    .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "libzstd.so.1 is not available"))
}

fn lzma_api() -> io::Result<&'static LzmaApi> {
    static API: OnceLock<Option<LzmaApi>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let handle = open_lib(&[b"liblzma.so.5\0", b"liblzma.so\0"])?;
        Some(LzmaApi {
            stream_decoder: load_sym(handle, b"lzma_stream_decoder\0")?,
            alone_decoder: load_sym(handle, b"lzma_alone_decoder\0")?,
            code: load_sym(handle, b"lzma_code\0")?,
            end: load_sym(handle, b"lzma_end\0")?,
        })
    })
    .as_ref()
    .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "liblzma.so.5 is not available"))
}

pub(super) struct ZstdDecoder<R> {
    api: &'static ZstdApi,
    dstream: *mut c_void,
    inner: R,
    buf: Box<[u8]>,
    pos: usize,
    len: usize,
    frame_done: bool,
}

impl<R: Read> ZstdDecoder<R> {
    pub(super) fn new(inner: R) -> io::Result<Self> {
        let api = zstd_api()?;
        let dstream = unsafe { (api.create_dstream)() };
        if dstream.is_null() {
            return Err(io::Error::other("ZSTD_createDStream failed"));
        }
        let rc = unsafe { (api.init_dstream)(dstream) };
        if unsafe { (api.is_error)(rc) } != 0 {
            unsafe { (api.free_dstream)(dstream) };
            return Err(io::Error::new(io::ErrorKind::InvalidData, "ZSTD_initDStream failed"));
        }
        Ok(Self {
            api,
            dstream,
            inner,
            buf: vec![0u8; BUF_SIZE].into_boxed_slice(),
            pos: 0,
            len: 0,
            frame_done: false,
        })
    }
}

impl<R: Read> Read for ZstdDecoder<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        loop {
            if self.pos == self.len {
                let n = self.inner.read(&mut self.buf)?;
                if n == 0 {
                    return if self.frame_done {
                        Ok(0)
                    } else {
                        Err(io::Error::new(io::ErrorKind::UnexpectedEof, "truncated zstd stream"))
                    };
                }
                self.pos = 0;
                self.len = n;
            }
            let mut in_buf = ZstdInBuffer {
                src: self.buf.as_ptr().cast(),
                size: self.len,
                pos: self.pos,
            };
            let mut out_buf = ZstdOutBuffer {
                dst: out.as_mut_ptr().cast(),
                size: out.len(),
                pos: 0,
            };
            let rc = unsafe { (self.api.decompress_stream)(self.dstream, &mut out_buf, &mut in_buf) };
            if unsafe { (self.api.is_error)(rc) } != 0 {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid zstd data"));
            }
            self.pos = in_buf.pos;
            self.frame_done = rc == 0;
            if out_buf.pos > 0 {
                return Ok(out_buf.pos);
            }
        }
    }
}

impl<R> Drop for ZstdDecoder<R> {
    fn drop(&mut self) {
        unsafe {
            (self.api.free_dstream)(self.dstream);
        }
    }
}

pub(super) struct LzmaDecoder<R> {
    api: &'static LzmaApi,
    stream: Box<LzmaStream>,
    inner: R,
    buf: Box<[u8]>,
    pos: usize,
    len: usize,
    eof: bool,
    done: bool,
}

impl<R: Read> LzmaDecoder<R> {
    pub(super) fn new(inner: R, memlimit: u64, legacy: bool) -> io::Result<Self> {
        let api = lzma_api()?;
        let mut stream = Box::new(LzmaStream::default());
        let rc = unsafe {
            if legacy {
                (api.alone_decoder)(&mut *stream, memlimit)
            } else {
                (api.stream_decoder)(&mut *stream, memlimit, 0)
            }
        };
        if rc != LZMA_OK {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("liblzma init failed ({rc})")));
        }
        Ok(Self {
            api,
            stream,
            inner,
            buf: vec![0u8; BUF_SIZE].into_boxed_slice(),
            pos: 0,
            len: 0,
            eof: false,
            done: false,
        })
    }
}

impl<R: Read> Read for LzmaDecoder<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.done {
            return Ok(0);
        }
        loop {
            if self.pos == self.len && !self.eof {
                let n = self.inner.read(&mut self.buf)?;
                if n == 0 {
                    self.eof = true;
                } else {
                    self.pos = 0;
                    self.len = n;
                }
            }
            self.stream.next_in = self.buf[self.pos..self.len].as_ptr();
            self.stream.avail_in = self.len - self.pos;
            self.stream.next_out = out.as_mut_ptr();
            self.stream.avail_out = out.len();
            let action = if self.eof { LZMA_FINISH } else { LZMA_RUN };
            let rc = unsafe { (self.api.code)(&mut *self.stream, action) };
            self.pos = self.len - self.stream.avail_in;
            let written = out.len() - self.stream.avail_out;
            match rc {
                LZMA_STREAM_END => {
                    self.done = true;
                    return Ok(written);
                }
                LZMA_OK => {
                    if written > 0 {
                        return Ok(written);
                    }
                    if self.eof && self.pos == self.len {
                        return Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "truncated xz/lzma stream",
                        ));
                    }
                }
                code => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("liblzma decode error ({code})"),
                    ));
                }
            }
        }
    }
}

impl<R> Drop for LzmaDecoder<R> {
    fn drop(&mut self) {
        unsafe {
            (self.api.end)(&mut *self.stream);
        }
    }
}
