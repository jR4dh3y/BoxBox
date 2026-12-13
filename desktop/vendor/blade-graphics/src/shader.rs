use once_cell::sync::Lazy;
#[cfg(not(all(target_os = "linux", not(gles))))]
use std::borrow::Cow;

#[cfg(not(all(target_os = "linux", not(gles))))]
impl From<naga::ShaderStage> for super::ShaderVisibility {
    fn from(stage: naga::ShaderStage) -> Self {
        match stage {
            naga::ShaderStage::Compute => Self::COMPUTE,
            naga::ShaderStage::Vertex => Self::VERTEX,
            naga::ShaderStage::Fragment => Self::FRAGMENT,
            _ => Self::empty(),
        }
    }
}

#[cfg(not(all(target_os = "linux", not(gles))))]
fn parse_and_validate(
    source: &str,
    ray_query: bool,
) -> Result<(naga::Module, naga::valid::ModuleInfo), &'static str> {
    let module = naga::front::wgsl::parse_str(source).map_err(|e| {
        e.emit_to_stderr_with_path(source, "");
        "compilation failed"
    })?;

    // Bindings are set up at pipeline creation, ignore here
    let flags = naga::valid::ValidationFlags::all() ^ naga::valid::ValidationFlags::BINDINGS;
    let mut caps = naga::valid::Capabilities::empty();
    caps.set(
        naga::valid::Capabilities::RAY_QUERY
            | naga::valid::Capabilities::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING,
        ray_query,
    );
    let info = naga::valid::Validator::new(flags, caps)
        .validate(&module)
        .map_err(|e| {
            crate::util::emit_annotated_error(&e, "", source);
            crate::util::print_err(&e);
            "validation failed"
        })?;
    Ok((module, info))
}

impl super::Context {
    pub fn try_create_shader(
        &self,
        desc: super::ShaderDesc,
    ) -> Result<super::Shader, &'static str> {
        #[cfg(all(target_os = "linux", not(gles)))]
        {
            let source_hash = super::hal::precompiled::hash_source(desc.source);
            let bundle = super::hal::precompiled::bundle();
            if source_hash == bundle.source_hash && desc.source.len() == bundle.source_len as usize {
                return Ok(super::Shader {
                    source_hash,
                    cached_structs: &bundle.structs,
                });
            }
            return Err("shader source does not match precompiled GPUI bundle");
        }
        #[cfg(not(all(target_os = "linux", not(gles))))]
        {
            let ray_query = !self.capabilities().ray_query.is_empty();
            #[cfg(all(
                not(gles),
                any(vulkan, windows, target_os = "android", target_os = "freebsd")
            ))]
            {
                let source_hash = super::hal::shader_cache::hash_source(desc.source, ray_query);
                if let Some(structs) =
                    self.shader_cache
                        .get_structs(source_hash, desc.source.len(), ray_query)
                {
                    return Ok(super::Shader {
                        parsed: std::sync::OnceLock::new(),
                        source: desc.source.to_owned(),
                        source_hash,
                        ray_query,
                        cached_structs: Some(structs),
                    });
                }
                let (module, info) = parse_and_validate(desc.source, ray_query)?;
                let structs: Vec<(String, u32)> = module
                    .types
                    .iter()
                    .filter_map(|(_, ty)| match (&ty.name, &ty.inner) {
                        (Some(name), naga::TypeInner::Struct { span, .. }) => {
                            Some((name.clone(), *span))
                        }
                        _ => None,
                    })
                    .collect();
                self.shader_cache.insert_structs(
                    source_hash,
                    desc.source.len(),
                    ray_query,
                    structs.clone(),
                );
                let parsed = std::sync::OnceLock::new();
                let _ = parsed.set((module, info));
                return Ok(super::Shader {
                    parsed,
                    source: desc.source.to_owned(),
                    source_hash,
                    ray_query,
                    cached_structs: Some(structs),
                });
            }
            #[cfg(not(all(
                not(gles),
                any(vulkan, windows, target_os = "android", target_os = "freebsd")
            )))]
            {
                let (module, info) = parse_and_validate(desc.source, ray_query)?;
                let parsed = std::sync::OnceLock::new();
                let _ = parsed.set((module, info));
                Ok(super::Shader {
                    parsed,
                    source: desc.source.to_owned(),
                    source_hash: [0, 0],
                    ray_query,
                    cached_structs: None,
                })
            }
        }
    }

    pub fn create_shader(&self, desc: super::ShaderDesc) -> super::Shader {
        self.try_create_shader(desc).unwrap()
    }
}

pub static EMPTY_CONSTANTS: Lazy<super::PipelineConstants> = Lazy::new(Default::default);

impl super::Shader {
    #[cfg(not(all(target_os = "linux", not(gles))))]
    pub(crate) fn module_and_info(&self) -> (&naga::Module, &naga::valid::ModuleInfo) {
        let (module, info) = self.parsed.get_or_init(|| {
            parse_and_validate(&self.source, self.ray_query)
                .expect("cached shader failed to parse")
        });
        (module, info)
    }

    #[cfg(not(all(target_os = "linux", not(gles))))]
    pub(crate) fn module(&self) -> &naga::Module {
        self.module_and_info().0
    }

    pub fn at<'a>(&'a self, entry_point: &'a str) -> super::ShaderFunction<'a> {
        super::ShaderFunction {
            shader: self,
            entry_point,
            constants: Lazy::force(&EMPTY_CONSTANTS),
        }
    }

    pub fn with_constants<'a>(
        &'a self,
        entry_point: &'a str,
        constants: &'a super::PipelineConstants,
    ) -> super::ShaderFunction<'a> {
        super::ShaderFunction {
            shader: self,
            entry_point,
            constants,
        }
    }

    #[cfg(not(all(target_os = "linux", not(gles))))]
    pub fn resolve_constants<'a>(
        &'a self,
        constants: &super::PipelineConstants,
    ) -> (naga::Module, Cow<'a, naga::valid::ModuleInfo>) {
        let (module, info) = self.module_and_info();
        let (module, info) =
            naga::back::pipeline_constants::process_overrides(module, info, constants).unwrap();
        (module.into_owned(), info)
    }

    pub fn get_struct_size(&self, struct_name: &str) -> u32 {
        #[cfg(all(target_os = "linux", not(gles)))]
        {
            self.cached_structs
                .iter()
                .find(|(name, _)| name == struct_name)
                .map(|&(_, span)| span)
                .unwrap_or_else(|| panic!("Struct '{struct_name}' is not found in the shader"))
        }
        #[cfg(not(all(target_os = "linux", not(gles))))]
        {
            if let Some(ref structs) = self.cached_structs {
                if let Some(&(_, span)) = structs.iter().find(|(name, _)| name == struct_name) {
                    return span;
                }
            }
            match self
                .module()
                .types
                .iter()
                .find(|&(_, ty)| ty.name.as_deref() == Some(struct_name))
            {
                Some((_, ty)) => match ty.inner {
                    naga::TypeInner::Struct { members: _, span } => span,
                    _ => panic!("Type '{struct_name}' is not a struct in the shader"),
                },
                None => panic!("Struct '{struct_name}' is not found in the shader"),
            }
        }
    }

    pub fn check_struct_size<T>(&self) {
        use std::{any::type_name, mem::size_of};
        let name = type_name::<T>().rsplit("::").next().unwrap();
        assert_eq!(
            size_of::<T>(),
            self.get_struct_size(name) as usize,
            "Host struct '{name}' size doesn't match the shader"
        );
    }

    #[cfg(not(all(target_os = "linux", not(gles))))]
    pub(crate) fn fill_resource_bindings(
        module: &mut naga::Module,
        sd_infos: &mut [crate::ShaderDataInfo],
        naga_stage: naga::ShaderStage,
        ep_info: &naga::valid::FunctionInfo,
        group_layouts: &[&crate::ShaderDataLayout],
    ) {
        let mut layouter = naga::proc::Layouter::default();
        layouter.update(module.to_ctx()).unwrap();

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
            for (group_index, (&layout, info)) in
                group_layouts.iter().zip(sd_infos.iter_mut()).enumerate()
            {
                if let Some((binding_index, &(_, proto_binding))) = layout
                    .bindings
                    .iter()
                    .enumerate()
                    .find(|&(_, &(name, _))| name == var_name)
                {
                    let (expected_proto, access) = match module.types[var.ty].inner {
                        naga::TypeInner::Image {
                            class: naga::ImageClass::Storage { access, format: _ },
                            ..
                        } => (crate::ShaderBinding::Texture, access),
                        naga::TypeInner::Image { .. } => {
                            (crate::ShaderBinding::Texture, naga::StorageAccess::empty())
                        }
                        naga::TypeInner::Sampler { .. } => {
                            (crate::ShaderBinding::Sampler, naga::StorageAccess::empty())
                        }
                        naga::TypeInner::AccelerationStructure { vertex_return: _ } => (
                            crate::ShaderBinding::AccelerationStructure,
                            naga::StorageAccess::empty(),
                        ),
                        naga::TypeInner::BindingArray { base, size: _ } => {
                            //Note: we could extract the count from `size` for more rigor
                            let count = match proto_binding {
                                crate::ShaderBinding::TextureArray { count } => count,
                                crate::ShaderBinding::BufferArray { count } => count,
                                _ => 0,
                            };
                            let proto = match module.types[base].inner {
                                naga::TypeInner::Image { .. } => {
                                    crate::ShaderBinding::TextureArray { count }
                                }
                                naga::TypeInner::Struct { .. } => {
                                    crate::ShaderBinding::BufferArray { count }
                                }
                                ref other => panic!("Unsupported binding array for {:?}", other),
                            };
                            (proto, var_access)
                        }
                        _ => {
                            let type_layout = &layouter[var.ty];
                            let proto = if var_access.is_empty()
                                && proto_binding != crate::ShaderBinding::Buffer
                            {
                                crate::ShaderBinding::Plain {
                                    size: type_layout.size,
                                }
                            } else {
                                crate::ShaderBinding::Buffer
                            };
                            (proto, var_access)
                        }
                    };
                    assert_eq!(
                        proto_binding, expected_proto,
                        "Mismatched type for binding '{}'",
                        var_name
                    );
                    assert_eq!(var.binding, None);
                    var.binding = Some(naga::ResourceBinding {
                        group: group_index as u32,
                        binding: binding_index as u32,
                    });
                    info.visibility |= naga_stage.into();
                    info.binding_access[binding_index] |= access;
                    break;
                }
            }

            assert!(
                var.binding.is_some(),
                "Unable to resolve binding for '{}' in stage '{:?}'",
                var_name,
                naga_stage,
            );
        }
    }

    #[cfg(not(all(target_os = "linux", not(gles))))]
    pub(crate) fn fill_vertex_locations(
        module: &mut naga::Module,
        selected_ep_index: usize,
        fetch_states: &[crate::VertexFetchState],
    ) -> Vec<crate::VertexAttributeMapping> {
        let mut attribute_mappings = Vec::new();
        for (ep_index, ep) in module.entry_points.iter().enumerate() {
            let mut location = 0;
            if ep.stage != naga::ShaderStage::Vertex {
                continue;
            }

            for argument in ep.function.arguments.iter() {
                if argument.binding.is_some() {
                    continue;
                }

                let arg_name = match argument.name {
                    Some(ref name) => name.as_str(),
                    None => "?",
                };
                let mut ty = module.types[argument.ty].clone();
                let members = match ty.inner {
                    naga::TypeInner::Struct {
                        ref mut members, ..
                    } => members,
                    ref other => {
                        log::error!("Unexpected type for '{}': {:?}", arg_name, other);
                        continue;
                    }
                };

                if ep_index == selected_ep_index {
                    log::debug!("Processing vertex argument: {}", arg_name);

                    'member: for member in members.iter_mut() {
                        let member_name = match member.name {
                            Some(ref name) => name.as_str(),
                            None => "?",
                        };
                        if let Some(ref binding) = member.binding {
                            log::warn!(
                                "Member '{}' alread has binding: {:?}",
                                member_name,
                                binding
                            );
                            continue;
                        }
                        let binding = naga::Binding::Location {
                            location: attribute_mappings.len() as u32,
                            interpolation: None,
                            sampling: None,
                            blend_src: None,
                        };
                        for (buffer_index, vertex_fetch) in fetch_states.iter().enumerate() {
                            for (attribute_index, &(at_name, _)) in
                                vertex_fetch.layout.attributes.iter().enumerate()
                            {
                                if at_name == member_name {
                                    log::debug!("Assigning location({}) for member '{}' to be using input {}:{}",
                                        attribute_mappings.len(), member_name, buffer_index, attribute_index);
                                    member.binding = Some(binding);
                                    attribute_mappings.push(crate::VertexAttributeMapping {
                                        buffer_index,
                                        attribute_index,
                                    });
                                    continue 'member;
                                }
                            }
                        }
                        assert_ne!(
                            member.binding, None,
                            "Field {} is not covered by the vertex fetch layouts!",
                            member_name
                        );
                    }
                } else {
                    // Just fill out the locations for the module to be valid
                    for member in members.iter_mut() {
                        if member.binding.is_none() {
                            member.binding = Some(naga::Binding::Location {
                                location,
                                interpolation: None,
                                sampling: None,
                                blend_src: None,
                            });
                            location += 1;
                        }
                    }
                }

                module.types.replace(argument.ty, ty);
            }
        }
        attribute_mappings
    }
}
