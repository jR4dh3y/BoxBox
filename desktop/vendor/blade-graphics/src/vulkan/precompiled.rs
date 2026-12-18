//! Precompiled GPUI SPIR-V shaders embedded at build time so Linux builds do
//! not link runtime `naga` or `codespan-reporting`. (BoxBox patch)

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const PRECOMPILED_DEFLATE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/precompiled_shaders.deflate"));

pub(crate) struct Hasher128 {
    a: u64,
    b: u64,
}

impl Hasher128 {
    pub(crate) fn new() -> Self {
        Self {
            a: 0xcbf29ce484222325,
            b: 0x100000001b3 ^ 0x9e3779b97f4a7c15,
        }
    }

    pub(crate) fn bytes(&mut self, data: &[u8]) {
        for &byte in data {
            self.a ^= u64::from(byte);
            self.a = self.a.wrapping_mul(0x100000001b3);
            self.b ^= u64::from(byte).wrapping_add(0x51);
            self.b = self.b.wrapping_mul(0x00000100000001b3 ^ 0x2000000000000000);
        }
        self.u64(data.len() as u64);
    }

    pub(crate) fn u8(&mut self, value: u8) {
        self.a ^= u64::from(value);
        self.a = self.a.wrapping_mul(0x100000001b3);
        self.b = self.b.rotate_left(7) ^ u64::from(value);
        self.b = self.b.wrapping_mul(0x9e3779b97f4a7c15);
    }

    pub(crate) fn u32(&mut self, value: u32) {
        self.u64(u64::from(value));
    }

    pub(crate) fn u64(&mut self, value: u64) {
        self.a ^= value;
        self.a = self.a.wrapping_mul(0x100000001b3);
        self.b ^= value.rotate_left(19);
        self.b = self.b.wrapping_mul(0x9e3779b97f4a7c15);
    }

    pub(crate) fn finish(self) -> [u64; 2] {
        [self.a, self.b]
    }
}

pub(crate) fn hash_source(source: &str) -> [u64; 2] {
    let mut h = Hasher128::new();
    h.bytes(source.as_bytes());
    h.finish()
}

pub(crate) fn hash_layouts(group_layouts: &[&crate::ShaderDataLayout]) -> [u64; 2] {
    let mut h = Hasher128::new();
    h.u32(group_layouts.len() as u32);
    for layout in group_layouts {
        h.u32(layout.bindings.len() as u32);
        for &(name, binding) in &layout.bindings {
            h.bytes(name.as_bytes());
            match binding {
                crate::ShaderBinding::Texture => h.u8(0),
                crate::ShaderBinding::TextureArray { count } => {
                    h.u8(1);
                    h.u32(count);
                }
                crate::ShaderBinding::Sampler => h.u8(2),
                crate::ShaderBinding::Buffer => h.u8(3),
                crate::ShaderBinding::BufferArray { count } => {
                    h.u8(4);
                    h.u32(count);
                }
                crate::ShaderBinding::AccelerationStructure => h.u8(5),
                crate::ShaderBinding::Plain { size } => {
                    h.u8(6);
                    h.u32(size);
                }
            }
        }
    }
    h.finish()
}

pub(crate) fn cache_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".cache")))
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))?;
    let folder = base.join("boxbox-gpui");
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}

pub(crate) struct PrecompiledSpv {
    pub(crate) entry_point: String,
    pub(crate) layout_hash: [u64; 2],
    pub(crate) stage: u8,
    pub(crate) wg_size: [u32; 3],
    pub(crate) spv: Vec<u32>,
    pub(crate) visibility: u32,
    pub(crate) binding_access: Vec<u32>,
}

pub(crate) struct Bundle {
    pub(crate) source_hash: [u64; 2],
    pub(crate) source_len: u32,
    pub(crate) structs: Vec<(String, u32)>,
    pub(crate) entries: Vec<PrecompiledSpv>,
}

static BUNDLE: OnceLock<Bundle> = OnceLock::new();

pub(crate) fn bundle() -> &'static Bundle {
    BUNDLE.get_or_init(decode_bundle)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> &'a [u8] {
        let (head, tail) = self.0.split_at(len);
        self.0 = tail;
        head
    }

    fn u8(&mut self) -> u8 {
        self.take(1)[0]
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }

    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take(8).try_into().unwrap())
    }

    fn string(&mut self) -> String {
        let len = self.u32() as usize;
        std::str::from_utf8(self.take(len)).unwrap().to_owned()
    }
}

fn decode_bundle() -> Bundle {
    let mut decoder = flate2::read::DeflateDecoder::new(PRECOMPILED_DEFLATE);
    let mut raw = Vec::new();
    decoder.read_to_end(&mut raw).expect("inflate precompiled shaders");

    let mut r = Reader(&raw);
    let source_hash = [r.u64(), r.u64()];
    let source_len = r.u32();

    let struct_count = r.u32() as usize;
    let mut structs = Vec::with_capacity(struct_count);
    for _ in 0..struct_count {
        structs.push((r.string(), r.u32()));
    }

    let entry_count = r.u32() as usize;
    let mut entries = Vec::with_capacity(entry_count);
    for _ in 0..entry_count {
        let entry_point = r.string();
        let layout_hash = [r.u64(), r.u64()];
        let stage = r.u8();
        let wg_size = [r.u32(), r.u32(), r.u32()];
        let spv_len = r.u32() as usize;
        let spv_bytes = r.take(spv_len * 4);
        let spv: Vec<u32> = spv_bytes
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        let visibility = r.u32();
        let access_count = r.u32() as usize;
        let mut binding_access = Vec::with_capacity(access_count);
        for _ in 0..access_count {
            binding_access.push(r.u32());
        }
        entries.push(PrecompiledSpv {
            entry_point,
            layout_hash,
            stage,
            wg_size,
            spv,
            visibility,
            binding_access,
        });
    }
    assert!(r.0.is_empty());

    Bundle {
        source_hash,
        source_len,
        structs,
        entries,
    }
}
