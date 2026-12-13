use std::sync::Arc;

use crate::contracts::CompiledPassWgsl;
use crate::contracts::WgpuPassLayout;
use asset_material::runtime::{ExecutablePassView, PassProgramAbi, PortId, RuntimeShaderStage};

use super::gpu_prepare::{
    ConstantPackRefusal, PassConstantBuffers, overlay_packed_code_in_bytes,
    overlay_packed_code_on_banks, require_abi_rows_with_lanes,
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

    pub fn pack_hit(
        &self,
        pass: ExecutablePassView<'_>,
    ) -> Result<PassConstantBuffers, ConstantPackRefusal> {
        let seed = self.validated_constant_seed(pass)?;
        let mut vertex = seed.vertex.clone();
        let mut pixel = seed.pixel.clone();
        overlay_packed_code_on_banks(&mut vertex, &mut pixel, pass.code_constants)?;
        Ok(PassConstantBuffers { vertex, pixel })
    }

    pub(super) fn validated_constant_seed<'a>(
        &self,
        pass: ExecutablePassView<'a>,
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
        Ok(seed)
    }

    pub fn pack_hit_into(
        &self,
        pass: ExecutablePassView<'_>,
        out: &mut Vec<u8>,
    ) -> Result<(), ConstantPackRefusal> {
        let seed = self.validated_constant_seed(pass)?;
        let start = out.len();
        out.extend_from_slice(bytemuck::cast_slice(seed.vertex.as_slice()));
        out.extend_from_slice(bytemuck::cast_slice(seed.pixel.as_slice()));
        let result = overlay_packed_code_in_bytes(
            pass.code_constants,
            &mut out[start..],
            seed.vertex.len(),
            seed.pixel.len(),
        );
        if result.is_err() {
            out.truncate(start);
        }
        result
    }
}
