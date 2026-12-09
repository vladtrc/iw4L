use super::compiler::MaterialCompiler;
use crate::runtime::{
    RuntimeArgumentBinding, RuntimePass, RuntimeShaderPair, RuntimeShaderProgramId,
    RuntimeShaderStage, RuntimeTechnique, sort_pass_args,
};
use crate::{MaterialDefinitions, OwnedTechnique};

pub(super) fn compile_technique(
    compiler: &dyn MaterialCompiler,
    source: &MaterialDefinitions,
    slot: u8,
    technique: &OwnedTechnique,
    shader_hashes: &[u64],
    vertex_decls: &mut std::collections::BTreeSet<u32>,
) -> RuntimeTechnique {
    let passes = technique
        .passes
        .iter()
        .map(|pass| {
            let shader = |reference: &crate::OwnedShaderRef| {
                let index = reference.shader?;
                Some(RuntimeShaderProgramId {
                    asset_slot: u32::try_from(index).ok()?,
                    program_hash: *shader_hashes.get(index)?,
                })
            };

            let vertex_decl_slot = pass
                .vertex_decl
                .and_then(|id| u32::try_from(id).ok())
                .unwrap_or(u32::MAX);
            if pass
                .vertex_decl
                .is_some_and(|index| source.vertex_decls.get(index).is_some())
            {
                vertex_decls.insert(vertex_decl_slot);
            }
            let shader_pair = shader(&pass.vertex_shader)
                .zip(shader(&pass.pixel_shader))
                .map(|(vertex, pixel)| RuntimeShaderPair {
                    vertex,
                    pixel,
                    vertex_decl_slot,
                });
            let arguments = pass
                .arguments
                .iter()
                .map(|argument| match argument {
                    crate::OwnedShaderArgument::MaterialVertexConstant {
                        destination,
                        name_hash,
                    } => RuntimeArgumentBinding::MaterialConstant {
                        stage: RuntimeShaderStage::Vertex,
                        destination: *destination,
                        name_hash: *name_hash,
                    },
                    crate::OwnedShaderArgument::LiteralVertexConstant { destination, words } => {
                        RuntimeArgumentBinding::LiteralConstant {
                            stage: RuntimeShaderStage::Vertex,
                            destination: *destination,
                            words: *words,
                        }
                    }
                    crate::OwnedShaderArgument::MaterialPixelSampler {
                        destination,
                        name_hash,
                    } => RuntimeArgumentBinding::MaterialTexture {
                        destination: *destination,
                        name_hash: *name_hash,
                    },
                    crate::OwnedShaderArgument::CodeVertexConstant {
                        destination,
                        index,
                        first_row,
                        row_count,
                    } => RuntimeArgumentBinding::CodeConstant {
                        stage: RuntimeShaderStage::Vertex,
                        destination: *destination,
                        index: *index,
                        first_row: *first_row,
                        row_count: *row_count,
                    },
                    crate::OwnedShaderArgument::CodePixelSampler { destination, index } => {
                        RuntimeArgumentBinding::CodeTexture {
                            destination: *destination,
                            index: *index,
                        }
                    }
                    crate::OwnedShaderArgument::CodePixelConstant {
                        destination,
                        index,
                        first_row,
                        row_count,
                    } => RuntimeArgumentBinding::CodeConstant {
                        stage: RuntimeShaderStage::Pixel,
                        destination: *destination,
                        index: *index,
                        first_row: *first_row,
                        row_count: *row_count,
                    },
                    crate::OwnedShaderArgument::MaterialPixelConstant {
                        destination,
                        name_hash,
                    } => RuntimeArgumentBinding::MaterialConstant {
                        stage: RuntimeShaderStage::Pixel,
                        destination: *destination,
                        name_hash: *name_hash,
                    },
                    crate::OwnedShaderArgument::LiteralPixelConstant { destination, words } => {
                        RuntimeArgumentBinding::LiteralConstant {
                            stage: RuntimeShaderStage::Pixel,
                            destination: *destination,
                            words: *words,
                        }
                    }
                    crate::OwnedShaderArgument::Unknown { argument_type, raw } => {
                        RuntimeArgumentBinding::Unknown {
                            argument_type: *argument_type,
                            raw: *raw,
                        }
                    }
                })
                .collect();
            let mut runtime_pass = RuntimePass {
                shader_pair,
                custom_sampler_flags: pass.custom_sampler_flags,
                t5_custom_sampler_flags: pass.t5_custom_sampler_flags,
                per_prim_arg_count: pass.per_prim_arg_count,
                per_obj_arg_count: pass.per_obj_arg_count,
                stable_arg_count: pass.stable_arg_count,
                arguments,
                color_space: compiler.color_space(slot),
                hardware_shadow_compare: compiler.hardware_shadow_compare(),
                depth_to_colour: compiler.depth_to_colour(slot),
            };

            sort_pass_args(&mut runtime_pass);
            runtime_pass
        })
        .collect();
    RuntimeTechnique {
        source_selection: technique.source_selection,
        flags: technique.flags,
        passes,
    }
}
