use std::sync::Arc;

use crate::contracts::CompiledPassWgsl;
use crate::contracts::WgpuPassLayout;
use asset_material::runtime::{
    ExecutablePassView, PassProgramAbi, PortId, RuntimeShaderStage,
};

use super::gpu_prepare::{
    ConstantPackRefusal, PassConstantBuffers, overlay_packed_code_in_bytes, overlay_packed_code_on_banks,
    require_abi_rows_with_lanes,
};

#[derive(Clone, Debug)]
pub struct AdmittedExactPort {
    pub id: PortId,
    pub abi: Arc<PassProgramAbi>,
    pub module: Arc<CompiledPassWgsl>,
    pub layout: Arc<WgpuPassLayout>,
    pub clipped: [Option<crate::contracts::CompiledShaderVariant>; 2],
    pub uber_class: Option<asset_material::runtime::uber::UberClass>,
}

/// The exact numeric destination recipe is shared by CPU seeding and the
/// resident constant program. Conditional color assignments retain authored
/// order; the last acceptable row wins, otherwise the seed is white.
pub(super) fn uber_material_color_valid(words: [u32; 4]) -> bool {
    let v: [f32; 4] = bytemuck::cast(words);
    v[0].is_finite() && v[0] <= 16.0 && v[1] <= 16.0 && v[2] <= 16.0
}

pub(super) fn visit_uber_code_rows(
    uber_class: asset_material::runtime::uber::UberClass,
    lanes: &[asset_material::runtime::PackedCodeConstantLane],
    mut visit: impl FnMut(u32, &asset_material::runtime::PackedCodeConstantLane, u16, bool),
) -> Result<(), ConstantPackRefusal> {
    let mut have_specific_wvp = false;
    let mut have_any_wvp = false;
    for lane in lanes {
        let first = usize::from(lane.first_row);
        let count = usize::from(lane.row_count);
        if asset_material::runtime::uber::is_wvp_code_index(lane.stage, lane.index) {
            if lane.index != 0x56 || !have_specific_wvp {
                for row in first..first + count {
                    if row < 4 && lane.rows.get(row).is_some() {
                        visit(row as u32, lane, row as u16, false);
                        have_any_wvp = true;
                    }
                }
                if lane.index != 0x56 {
                    have_specific_wvp = true;
                }
            }
        } else if asset_material::runtime::uber::is_world_code_index(lane.stage, lane.index) {
            for row in first..first + count {
                if row < 3 && lane.rows.get(row).is_some() {
                    visit(4 + row as u32, lane, row as u16, false);
                }
            }
        } else if lane.rows.get(first).is_some() {
            let dst = match lane.index {
                0x25 => 7,
                0x00 => 8,
                0x01 => 9,
                0x02 => 10,
                0x26 => 11,
                0x3a => 12,
                0x22 => 13,
                0x3b if !uber_class.is_unlit() => 14,
                0x24 if uber_class.is_unlit() => 14,
                _ => continue,
            };
            visit(dst, lane, first as u16, lane.index == 0x24);
        }
    }
    if !have_any_wvp {
        return Err(ConstantPackRefusal::MissingConstantRegister {
            stage: RuntimeShaderStage::Vertex,
            register: 0,
            source: asset_material::runtime::ConstantSource::Code { index: 0x6a, row: 0 },
        });
    }
    Ok(())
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
        uber_class: asset_material::runtime::uber::UberClass,
        pass: ExecutablePassView<'_>,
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
        visit_uber_code_rows(uber_class, pass.code_constants, |dst, lane, row, conditional| {
            let words = lane.rows[row as usize];
            if !conditional || uber_material_color_valid(words) {
                rows[dst as usize] = bytemuck::cast(words);
            }
        })?;

        let none = asset_material::runtime::uber::UBER_SLOT_NONE;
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
                asset_material::runtime::SamplerSource::SurfacePrimaryLightmap => {
                    if lm_prim_slot == none {
                        lm_prim_slot = slot_u32;
                    }
                }
                asset_material::runtime::SamplerSource::SurfaceSecondaryLightmap => {
                    if lm_sec_slot == none {
                        lm_sec_slot = slot_u32;
                    }
                }
                asset_material::runtime::SamplerSource::CodeTexture { index }
                    if index == u32::from(lighting_iw4::TEXTURE_SRC_CODE_MODEL_LIGHTING) =>
                {
                    if ml3d_slot == none {
                        ml3d_slot = slot_u32;
                    }
                }
                asset_material::runtime::SamplerSource::SurfaceReflectionProbe => {
                    if probe_slot == none {
                        probe_slot = slot_u32;
                    }
                }
                asset_material::runtime::SamplerSource::MaterialTexture { name_hash }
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
                            asset_material::runtime::uber::UBER_TS_COLOR_MAP if color_slot == none => {
                                color_slot = slot_u32;
                            }
                            asset_material::runtime::uber::UBER_TS_NORMAL_MAP if normal_slot == none => {
                                normal_slot = slot_u32;
                            }
                            asset_material::runtime::uber::UBER_TS_SPECULAR_MAP if spec_slot == none => {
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
            let rows = self.pack_uber_rows(uber_class, pass)?;
            let words: [[u32; 4]; 16] = bytemuck::cast(rows);
            return Ok(PassConstantBuffers {
                vertex: words[0..8].to_vec(),
                pixel: words[8..16].to_vec(),
            });
        }
        let seed = self.validated_constant_seed(pass)?;
        let mut vertex = seed.vertex.clone();
        let mut pixel = seed.pixel.clone();
        overlay_packed_code_on_banks(&mut vertex, &mut pixel, pass.code_constants)?;
        Ok(PassConstantBuffers { vertex, pixel })
    }

    fn validated_constant_seed<'a>(
        &self, pass: ExecutablePassView<'a>,
    ) -> Result<&'a asset_material::runtime::PackedLocalBanks, ConstantPackRefusal> {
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
            RuntimeShaderStage::Vertex, &self.abi.vertex_constants,
            &seed.written_vertex, pass.code_constants,
        )?;
        require_abi_rows_with_lanes(
            RuntimeShaderStage::Pixel, &self.abi.pixel_constants,
            &seed.written_pixel, pass.code_constants,
        )?;
        Ok(seed)
    }

    pub fn pack_hit_into(
        &self,
        pass: ExecutablePassView<'_>,
        out: &mut Vec<u8>,
    ) -> Result<(), ConstantPackRefusal> {
        if let Some(uber_class) = self.uber_class {
            let rows = self.pack_uber_rows(uber_class, pass)?;
            out.extend_from_slice(bytemuck::cast_slice(&rows));
            return Ok(());
        }
        let seed = self.validated_constant_seed(pass)?;
        let start = out.len();
        out.extend_from_slice(bytemuck::cast_slice(seed.vertex.as_slice()));
        out.extend_from_slice(bytemuck::cast_slice(seed.pixel.as_slice()));
        let result = overlay_packed_code_in_bytes(
            pass.code_constants, &mut out[start..], seed.vertex.len(), seed.pixel.len(),
        );
        if result.is_err() {
            out.truncate(start);
        }
        result
    }
}
