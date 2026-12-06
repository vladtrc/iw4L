use std::sync::Arc;

use render_frame::CompiledPassWgsl;
use render_frame::WgpuPassLayout;
use render_material::{
    ExecutablePassView, PackedCodeConstantLane, PassProgramAbi, PortId, RuntimeShaderStage,
};

use super::gpu_prepare::{
    ConstantPackRefusal, PassConstantBuffers, overlay_lane_bytes, pack_code_on_seed,
    require_abi_rows_with_lanes,
};

#[derive(Clone, Debug)]
pub struct AdmittedExactPort {
    pub id: PortId,
    pub abi: Arc<PassProgramAbi>,
    pub module: Arc<CompiledPassWgsl>,
    pub layout: Arc<WgpuPassLayout>,
    pub lowering: render_material::ProgramLoweringRecipe,
    pub uber_class: Option<render_material::uber::UberClass>,
}

impl AdmittedExactPort {
    pub fn id(&self) -> PortId {
        self.id
    }

    pub fn abi(&self) -> &PassProgramAbi {
        &self.abi
    }

    pub fn module(&self) -> &CompiledPassWgsl {
        &self.module
    }

    pub fn shared_module(&self) -> Arc<CompiledPassWgsl> {
        Arc::clone(&self.module)
    }

    pub fn wgpu_layout(&self) -> &WgpuPassLayout {
        &self.layout
    }

    pub fn accepts_pass(&self, pass: ExecutablePassView<'_>) -> bool {
        pass.port == self.id && pass.port.matches_shader_pair(pass.shader_pair)
    }

    fn pack_uber_rows(
        &self,
        uber_class: render_material::uber::UberClass,
        pass: ExecutablePassView<'_>,
        overlay: &[PackedCodeConstantLane],
    ) -> Result<[[f32; 4]; 16], ConstantPackRefusal> {
        if !self.accepts_pass(pass) {
            return Err(ConstantPackRefusal::ExecutablePairMismatch);
        }
        let mut rows: [[f32; 4]; 16] = [
            [1.0, 0.0, 0.0, 0.0],    // 0..3: WVP
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 0.0],    // 4..6: WORLD (3x4)
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],    // 7: FOG_PARAMS (no fog default)
            [0.45, 0.55, 0.70, 0.0], // 8: LIGHT_POSITION / sun_dir
            [0.85, 0.82, 0.75, 1.0], // 9: LIGHT_DIFFUSE
            [0.60, 0.58, 0.54, 1.0], // 10: LIGHT_SPECULAR
            [0.5, 0.5, 0.5, 1.0],    // 11: FOG_COLOR_LINEAR
            [0.0, 0.0, 0.0, 0.0],    // 12: BASE_LIGHTING_COORDS
            [0.0, 0.0, 0.0, 0.0],    // 13: LIGHTING_LOOKUP_SCALE
            if uber_class.is_unlit() {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                [0.35, 0.35, 0.35, 1.0]
            },                       // 14: LIGHT_PROBE_AMBIENT / MATERIAL_COLOR
            [0.0, 0.0, 0.0, 0.0],    // 15: UBER_SAMPLER_MAP (packed u32x4)
        ];
        let mut have_specific_wvp = false;
        let mut have_any_wvp = false;
        for lane in pass.code_constants.iter().chain(overlay) {
            let first = usize::from(lane.first_row);
            let count = usize::from(lane.row_count);
            if render_material::uber::is_wvp_code_index(lane.stage, lane.index) {
                if lane.index != 0x56 || !have_specific_wvp {
                    for r in 0..count {
                        let dst = first + r;
                        if dst < 4
                            && let Some(words) = lane.rows.get(dst)
                        {
                            rows[dst] = bytemuck::cast(*words);
                            have_any_wvp = true;
                        }
                    }
                    if lane.index != 0x56 {
                        have_specific_wvp = true;
                    }
                }
            } else if render_material::uber::is_world_code_index(lane.stage, lane.index) {
                for r in 0..count {
                    let dst = first + r;
                    if dst < 3
                        && let Some(words) = lane.rows.get(dst)
                    {
                        rows[4 + dst] = bytemuck::cast(*words);
                    }
                }
            } else if let Some(words) = lane.rows.get(first) {
                let v: [f32; 4] = bytemuck::cast(*words);
                match lane.index {
                    0x25 => rows[7] = v,  // CODE_FOG
                    0x00 => rows[8] = v,  // CODE_LIGHT_POSITION
                    0x01 => rows[9] = v,  // CODE_LIGHT_DIFFUSE
                    0x02 => rows[10] = v, // CODE_LIGHT_SPECULAR
                    0x26 => rows[11] = v, // CODE_FOG_COLOR_LINEAR
                    0x3a => rows[12] = v, // CODE_BASE_LIGHTING_COORDS
                    0x22 => rows[13] = v, // CODE_LIGHTING_LOOKUP_SCALE
                    0x3b if !uber_class.is_unlit() => rows[14] = v,
                    0x24 if uber_class.is_unlit()
                        && v[0].is_finite()
                        && v[0] <= 16.0
                        && v[1] <= 16.0
                        && v[2] <= 16.0 =>
                    {
                        rows[14] = v;
                    }
                    _ => {}
                }
            }
        }
        if !have_any_wvp {
            return Err(ConstantPackRefusal::MissingConstantRegister {
                stage: RuntimeShaderStage::Vertex,
                register: 0,
                source: render_material::ConstantSource::Code { index: 0x6a, row: 0 },
            });
        }

        let none = render_material::uber::UBER_SLOT_NONE;
        let mut color_slot = none;
        let mut normal_slot = none;
        let mut spec_slot = none;
        let mut lm_prim_slot = none;
        let mut lm_sec_slot = none;
        let mut ml3d_slot = none;
        let mut probe_slot = none;
        let mut first_mat_2d = none;
        let local_lanes = pass.local_samplers.map(|s| s.lanes.as_slice()).unwrap_or(&[]);

        for (idx, binding) in self.abi.samplers.iter().enumerate() {
            let slot_u32 = idx as u32;
            match binding.source {
                render_material::SamplerSource::SurfacePrimaryLightmap => {
                    if lm_prim_slot == none {
                        lm_prim_slot = slot_u32;
                    }
                }
                render_material::SamplerSource::SurfaceSecondaryLightmap => {
                    if lm_sec_slot == none {
                        lm_sec_slot = slot_u32;
                    }
                }
                render_material::SamplerSource::CodeTexture { index }
                    if index == u32::from(lighting_iw4::TEXTURE_SRC_CODE_MODEL_LIGHTING) =>
                {
                    if ml3d_slot == none {
                        ml3d_slot = slot_u32;
                    }
                }
                render_material::SamplerSource::SurfaceReflectionProbe => {
                    if probe_slot == none {
                        probe_slot = slot_u32;
                    }
                }
                render_material::SamplerSource::MaterialTexture { name_hash }
                    if binding.dimension == d3d9_sm3::SamplerTextureDimension::D2 =>
                {
                    if first_mat_2d == none {
                        first_mat_2d = slot_u32;
                    }
                    if let Some(local) = local_lanes
                        .iter()
                        .find(|l| l.register == binding.register || l.name_hash == name_hash)
                    {
                        match local.texture.semantic {
                            render_material::uber::UBER_TS_COLOR_MAP if color_slot == none => {
                                color_slot = slot_u32;
                            }
                            render_material::uber::UBER_TS_NORMAL_MAP if normal_slot == none => {
                                normal_slot = slot_u32;
                            }
                            render_material::uber::UBER_TS_SPECULAR_MAP if spec_slot == none => {
                                spec_slot = slot_u32;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        if color_slot == none {
            color_slot = first_mat_2d;
        }

        let packed_map: [u32; 4] = [
            (color_slot & 0xFFFF) | ((normal_slot & 0xFFFF) << 16),
            (spec_slot & 0xFFFF) | ((lm_prim_slot & 0xFFFF) << 16),
            (lm_sec_slot & 0xFFFF) | ((ml3d_slot & 0xFFFF) << 16),
            probe_slot & 0xFFFF,
        ];
        rows[15] = bytemuck::cast(packed_map);
        Ok(rows)
    }

    pub fn pack_hit(
        &self,
        pass: ExecutablePassView<'_>,
    ) -> Result<PassConstantBuffers, ConstantPackRefusal> {
        if let Some(uber_class) = self.uber_class {
            let rows = self.pack_uber_rows(uber_class, pass, &[])?;
            let words: [[u32; 4]; 16] = bytemuck::cast(rows);
            return Ok(PassConstantBuffers {
                vertex: words[0..8].to_vec(),
                pixel: words[8..16].to_vec(),
            });
        }
        let Some(seed) = pass.local_banks.map(Arc::as_ref) else {
            return Err(ConstantPackRefusal::MissingLocalBanks);
        };
        if seed.vertex.len() == self.module.vertex_constant_len
            && seed.pixel.len() == self.module.pixel_constant_len
            && seed.written_vertex.len() == seed.vertex.len()
            && seed.written_pixel.len() == seed.pixel.len()
        {
            return pack_code_on_seed(
                self.id,
                &self.abi.vertex_constants,
                &self.abi.pixel_constants,
                seed,
                pass,
            );
        }
        Err(ConstantPackRefusal::DestinationPastConstantBlock {
            stage: RuntimeShaderStage::Vertex,
            destination: 0,
            block_len: seed.vertex.len(),
        })
    }

    pub fn pack_hit_into(
        &self,
        pass: ExecutablePassView<'_>,
        overlay: &[PackedCodeConstantLane],
        out: &mut Vec<u8>,
    ) -> Result<(), ConstantPackRefusal> {
        if let Some(uber_class) = self.uber_class {
            let rows = self.pack_uber_rows(uber_class, pass, overlay)?;
            out.extend_from_slice(bytemuck::cast_slice(&rows));
            return Ok(());
        }
        let Some(seed) = pass.local_banks.map(Arc::as_ref) else {
            return Err(ConstantPackRefusal::MissingLocalBanks);
        };
        if seed.vertex.len() != self.module.vertex_constant_len
            || seed.pixel.len() != self.module.pixel_constant_len
            || seed.written_vertex.len() != seed.vertex.len()
            || seed.written_pixel.len() != seed.pixel.len()
        {
            return Err(ConstantPackRefusal::DestinationPastConstantBlock {
                stage: RuntimeShaderStage::Vertex,
                destination: 0,
                block_len: seed.vertex.len(),
            });
        }
        if !self.accepts_pass(pass) {
            return Err(ConstantPackRefusal::ExecutablePairMismatch);
        }
        require_abi_rows_with_lanes(
            RuntimeShaderStage::Vertex,
            &self.abi.vertex_constants,
            &seed.written_vertex,
            pass.code_constants,
        )?;
        require_abi_rows_with_lanes(
            RuntimeShaderStage::Pixel,
            &self.abi.pixel_constants,
            &seed.written_pixel,
            pass.code_constants,
        )?;
        let start = out.len();
        out.extend_from_slice(bytemuck::cast_slice(seed.vertex.as_slice()));
        out.extend_from_slice(bytemuck::cast_slice(seed.pixel.as_slice()));
        let result = pass
            .code_constants
            .iter()
            .chain(overlay)
            .try_for_each(|lane| {
                overlay_lane_bytes(lane, &mut out[start..], seed.vertex.len(), seed.pixel.len())
            });
        if result.is_err() {
            out.truncate(start);
        }
        result
    }
}
