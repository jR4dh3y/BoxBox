use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write as _;
use std::path::PathBuf;
use std::{env, fs};

fn main() {
    let mut identity = DefaultHasher::new();
    env::var("TARGET").unwrap().hash(&mut identity);
    env!("CARGO_PKG_VERSION").hash(&mut identity);
    // Cargo.lock identifies Naga and its dependencies. The two source files
    // own WGSL parsing, validation, SPIR-V options and reflection.
    for path in ["../../Cargo.lock", "src/shader.rs", "src/vulkan/pipeline.rs"] {
        println!("cargo:rerun-if-changed={path}");
        fs::read(path).unwrap().hash(&mut identity);
    }
    println!(
        "cargo:rustc-env=BOXBOX_SHADER_COMPILER={:016x}",
        identity.finish()
    );

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let is_gles = env::var_os("CARGO_CFG_GLES").is_some();
    if target_os == "linux" && !is_gles {
        precompile_gpui_shaders();
    }
}

struct Hasher128 {
    a: u64,
    b: u64,
}

impl Hasher128 {
    fn new() -> Self {
        Self {
            a: 0xcbf29ce484222325,
            b: 0x100000001b3 ^ 0x9e3779b97f4a7c15,
        }
    }

    fn bytes(&mut self, data: &[u8]) {
        for &byte in data {
            self.a ^= u64::from(byte);
            self.a = self.a.wrapping_mul(0x100000001b3);
            self.b ^= u64::from(byte).wrapping_add(0x51);
            self.b = self.b.wrapping_mul(0x00000100000001b3 ^ 0x2000000000000000);
        }
        self.u64(data.len() as u64);
    }

    fn u8(&mut self, value: u8) {
        self.a ^= u64::from(value);
        self.a = self.a.wrapping_mul(0x100000001b3);
        self.b = self.b.rotate_left(7) ^ u64::from(value);
        self.b = self.b.wrapping_mul(0x9e3779b97f4a7c15);
    }

    fn u32(&mut self, value: u32) {
        self.u64(u64::from(value));
    }

    fn u64(&mut self, value: u64) {
        self.a ^= value;
        self.a = self.a.wrapping_mul(0x100000001b3);
        self.b ^= value.rotate_left(19);
        self.b = self.b.wrapping_mul(0x9e3779b97f4a7c15);
    }

    fn finish(self) -> [u64; 2] {
        [self.a, self.b]
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum BindingKind {
    Texture,
    Sampler,
    Buffer,
    Plain(u32),
}

fn hash_layout(bindings: &[(&str, BindingKind)]) -> [u64; 2] {
    let mut h = Hasher128::new();
    h.u32(1); // single group layout
    h.u32(bindings.len() as u32);
    for &(name, kind) in bindings {
        h.bytes(name.as_bytes());
        match kind {
            BindingKind::Texture => h.u8(0),
            BindingKind::Sampler => h.u8(2),
            BindingKind::Buffer => h.u8(3),
            BindingKind::Plain(size) => {
                h.u8(6);
                h.u32(size);
            }
        }
    }
    h.finish()
}

fn stage_visibility(stage: naga::ShaderStage) -> u32 {
    match stage {
        naga::ShaderStage::Compute => 1 << 0,
        naga::ShaderStage::Vertex => 1 << 1,
        naga::ShaderStage::Fragment => 1 << 2,
        _ => 0,
    }
}

fn stage_to_u8(stage: naga::ShaderStage) -> u8 {
    match stage {
        naga::ShaderStage::Vertex => 0,
        naga::ShaderStage::Fragment => 1,
        naga::ShaderStage::Compute => 2,
        other => panic!("Unsupported shader stage: {other:?}"),
    }
}

fn precompile_gpui_shaders() {
    use naga::back::spv;

    let wgsl_path = "shaders/gpui-0.2.2.wgsl";
    println!("cargo:rerun-if-changed={wgsl_path}");
    let source = fs::read_to_string(wgsl_path).expect("read gpui-0.2.2.wgsl");

    let mut src_hasher = Hasher128::new();
    src_hasher.bytes(source.as_bytes());
    let source_hash = src_hasher.finish();

    let parsed_module = naga::front::wgsl::parse_str(&source).expect("parse gpui wgsl");
    let flags = naga::valid::ValidationFlags::all() ^ naga::valid::ValidationFlags::BINDINGS;
    let parsed_info = naga::valid::Validator::new(flags, naga::valid::Capabilities::empty())
        .validate(&parsed_module)
        .expect("validate gpui wgsl");

    let structs: Vec<(String, u32)> = parsed_module
        .types
        .iter()
        .filter_map(|(_, ty)| match (&ty.name, &ty.inner) {
            (Some(name), naga::TypeInner::Struct { span, .. }) => Some((name.clone(), *span)),
            _ => None,
        })
        .collect();

    let pipelines: &[(&[(&str, BindingKind)], &[&str])] = &[
        (
            &[
                ("globals", BindingKind::Plain(16)),
                ("b_quads", BindingKind::Buffer),
            ],
            &["vs_quad", "fs_quad"],
        ),
        (
            &[
                ("globals", BindingKind::Plain(16)),
                ("b_shadows", BindingKind::Buffer),
            ],
            &["vs_shadow", "fs_shadow"],
        ),
        (
            &[
                ("globals", BindingKind::Plain(16)),
                ("b_path_vertices", BindingKind::Buffer),
            ],
            &["vs_path_rasterization", "fs_path_rasterization"],
        ),
        (
            &[
                ("globals", BindingKind::Plain(16)),
                ("t_sprite", BindingKind::Texture),
                ("s_sprite", BindingKind::Sampler),
                ("b_path_sprites", BindingKind::Buffer),
            ],
            &["vs_path", "fs_path"],
        ),
        (
            &[
                ("globals", BindingKind::Plain(16)),
                ("b_underlines", BindingKind::Buffer),
            ],
            &["vs_underline", "fs_underline"],
        ),
        (
            &[
                ("globals", BindingKind::Plain(16)),
                ("gamma_ratios", BindingKind::Plain(16)),
                ("grayscale_enhanced_contrast", BindingKind::Plain(4)),
                ("t_sprite", BindingKind::Texture),
                ("s_sprite", BindingKind::Sampler),
                ("b_mono_sprites", BindingKind::Buffer),
            ],
            &["vs_mono_sprite", "fs_mono_sprite"],
        ),
        (
            &[
                ("globals", BindingKind::Plain(16)),
                ("t_sprite", BindingKind::Texture),
                ("s_sprite", BindingKind::Sampler),
                ("b_poly_sprites", BindingKind::Buffer),
            ],
            &["vs_poly_sprite", "fs_poly_sprite"],
        ),
        (
            &[
                ("globals", BindingKind::Plain(16)),
                ("surface_locals", BindingKind::Plain(32)),
                ("t_y", BindingKind::Texture),
                ("t_cb_cr", BindingKind::Texture),
                ("s_surface", BindingKind::Sampler),
            ],
            &["vs_surface", "fs_surface"],
        ),
    ];

    let spv_options = spv::Options {
        lang_version: (1, 3),
        flags: spv::WriterFlags::FORCE_POINT_SIZE,
        binding_map: spv::BindingMap::default(),
        capabilities: None,
        bounds_check_policies: naga::proc::BoundsCheckPolicies::default(),
        zero_initialize_workgroup_memory: spv::ZeroInitializeWorkgroupMemoryMode::None,
        force_loop_bounding: false,
        debug_info: None,
    };

    let mut out = Vec::with_capacity(64 * 1024);
    out.extend_from_slice(&source_hash[0].to_le_bytes());
    out.extend_from_slice(&source_hash[1].to_le_bytes());
    out.extend_from_slice(&(source.len() as u32).to_le_bytes());

    out.extend_from_slice(&(structs.len() as u32).to_le_bytes());
    for (name, span) in &structs {
        out.extend_from_slice(&(name.len() as u32).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&span.to_le_bytes());
    }

    let total_entries: usize = pipelines.iter().map(|(_, eps)| eps.len()).sum();
    out.extend_from_slice(&(total_entries as u32).to_le_bytes());

    for &(bindings, entry_points) in pipelines {
        let layout_hash = hash_layout(bindings);
        for &ep_name in entry_points {
            let ep_index = parsed_module
                .entry_points
                .iter()
                .position(|ep| ep.name == ep_name)
                .unwrap_or_else(|| panic!("entry point {ep_name} not found"));
            let ep = &parsed_module.entry_points[ep_index];
            let ep_info = parsed_info.get_entry_point(ep_index);

            let mut module = parsed_module.clone();
            let mut layouter = naga::proc::Layouter::default();
            layouter.update(module.to_ctx()).unwrap();

            let mut visibility = 0u32;
            let mut binding_access = vec![0u32; bindings.len()];

            for (handle, var) in module.global_variables.iter_mut() {
                if ep_info[handle].is_empty() {
                    continue;
                }
                let var_access = match var.space {
                    naga::AddressSpace::Storage { access } => access,
                    naga::AddressSpace::Uniform | naga::AddressSpace::Handle => {
                        naga::StorageAccess::empty()
                    }
                    _ => continue,
                };
                assert_eq!(var.binding, None);
                let var_name = var.name.as_ref().unwrap();
                let (binding_index, &(_, proto_binding)) = bindings
                    .iter()
                    .enumerate()
                    .find(|&(_, &(name, _))| name == var_name)
                    .unwrap_or_else(|| {
                        panic!("Unable to resolve binding '{var_name}' in '{ep_name}'")
                    });

                let (expected_proto, access) = match module.types[var.ty].inner {
                    naga::TypeInner::Image {
                        class: naga::ImageClass::Storage { access, .. },
                        ..
                    } => (BindingKind::Texture, access),
                    naga::TypeInner::Image { .. } => {
                        (BindingKind::Texture, naga::StorageAccess::empty())
                    }
                    naga::TypeInner::Sampler { .. } => {
                        (BindingKind::Sampler, naga::StorageAccess::empty())
                    }
                    _ => {
                        let type_layout = &layouter[var.ty];
                        let proto =
                            if var_access.is_empty() && proto_binding != BindingKind::Buffer {
                                BindingKind::Plain(type_layout.size)
                            } else {
                                BindingKind::Buffer
                            };
                        (proto, var_access)
                    }
                };
                assert_eq!(
                    proto_binding, expected_proto,
                    "Mismatched binding '{var_name}' in '{ep_name}'"
                );
                var.binding = Some(naga::ResourceBinding {
                    group: 0,
                    binding: binding_index as u32,
                });
                visibility |= stage_visibility(ep.stage);
                binding_access[binding_index] |= access.bits();
            }

            let pipeline_options = spv::PipelineOptions {
                shader_stage: ep.stage,
                entry_point: ep_name.to_string(),
            };
            let spv_words = spv::write_vec(
                &module,
                &parsed_info,
                &spv_options,
                Some(&pipeline_options),
            )
            .unwrap_or_else(|err| panic!("write_vec failed for {ep_name}: {err:?}"));

            out.extend_from_slice(&(ep_name.len() as u32).to_le_bytes());
            out.extend_from_slice(ep_name.as_bytes());
            out.extend_from_slice(&layout_hash[0].to_le_bytes());
            out.extend_from_slice(&layout_hash[1].to_le_bytes());
            out.push(stage_to_u8(ep.stage));
            for dim in ep.workgroup_size {
                out.extend_from_slice(&dim.to_le_bytes());
            }
            out.extend_from_slice(&(spv_words.len() as u32).to_le_bytes());
            for word in spv_words {
                out.extend_from_slice(&word.to_le_bytes());
            }
            // Single group info
            out.extend_from_slice(&visibility.to_le_bytes());
            out.extend_from_slice(&(binding_access.len() as u32).to_le_bytes());
            for acc in binding_access {
                out.extend_from_slice(&acc.to_le_bytes());
            }
        }
    }

    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(&out).unwrap();
    let compressed = encoder.finish().unwrap();

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out_dir.join("precompiled_shaders.deflate"), compressed).unwrap();
}
