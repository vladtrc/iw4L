use super::{MaterialProgramCompile, RuntimeProgramRegistry};

#[derive(Default)]
pub struct MaterialProgramAdmit {
    armed: bool,
    registry: RuntimeProgramRegistry,
    stage: Option<asset_transport::StageHandle>,
}

impl MaterialProgramAdmit {
    pub fn armed(&self) -> bool {
        self.armed
    }

    pub fn port_count(&self) -> usize {
        self.registry.ports().len()
    }

    pub fn take_generation(&mut self) -> RuntimeProgramRegistry {
        std::mem::take(&mut self.registry)
    }

    pub fn take_stage(&mut self) -> Option<asset_transport::StageHandle> {
        self.stage.take()
    }

    pub fn arm(
        &mut self,
        compile: &mut MaterialProgramCompile,
        progress: Option<&asset_transport::LoadProgress>,
    ) {
        // Admission is its own operation: what the compiler produced is one
        // thing, what this generation accepts into the registry is another.
        if let Some(stage) = self.stage.take() {
            stage.cancel();
        }
        if let Some(progress) = progress {
            self.stage = Some(progress.begin(asset_transport::StageId::Shaders, None));
        }
        let ports = compile.take_ports();
        let world_port_count = ports
            .iter()
            .filter(|port| {
                let vertex_type = port.abi().vertex_type;
                vertex_type != asset_iw4::vertex_decl::PACKED_VERTEX_TYPE
                    && vertex_type != asset_iw4::vertex_decl::POS_TEX_VERTEX_TYPE
                    && !compile.is_postfx(port.id())
            })
            .count();
        let packed_port_count = ports
            .iter()
            .filter(|port| port.abi().vertex_type == asset_iw4::vertex_decl::PACKED_VERTEX_TYPE)
            .count();
        let pos_tex_port_count = ports
            .iter()
            .filter(|port| port.abi().vertex_type == asset_iw4::vertex_decl::POS_TEX_VERTEX_TYPE)
            .count();
        let postfx_port_count = ports
            .iter()
            .filter(|port| compile.is_postfx(port.id()))
            .count();
        self.registry = match RuntimeProgramRegistry::from_ports(ports) {
            Ok(programs) => {
                diag::info!(
                    World,
                    "drawsurf production exact ports: READY count={} world={} packed={} pos_tex={} postfx={} refused_world={} refused_packed={} refused_pos_tex={} refused_postfx={} causes_world={:?} causes_packed={:?} causes_pos_tex={:?} causes_postfx={:?}",
                    programs.ports().len(),
                    world_port_count,
                    packed_port_count,
                    pos_tex_port_count,
                    postfx_port_count,
                    compile.refused_world,
                    compile.refused_packed,
                    compile.refused_pos_tex,
                    compile.refused_postfx,
                    compile.world_causes,
                    compile.packed_causes,
                    compile.pos_tex_causes,
                    compile.postfx_causes,
                );
                programs
            }
            Err(cause) => {
                diag::warn!(
                    World,
                    "drawsurf production exact ports: RED from_ports cause={cause:?} refused_world={} refused_packed={} refused_pos_tex={} refused_postfx={} causes_world={:?} causes_packed={:?} causes_pos_tex={:?} causes_postfx={:?}",
                    compile.refused_world,
                    compile.refused_packed,
                    compile.refused_pos_tex,
                    compile.refused_postfx,
                    compile.world_causes,
                    compile.packed_causes,
                    compile.pos_tex_causes,
                    compile.postfx_causes,
                );
                RuntimeProgramRegistry::default()
            }
        };
        self.armed = true;
        if let Some(stage) = &self.stage {
            stage.set_total(self.registry.ports().len() as u64);
            stage.set_completed(self.registry.ports().len() as u64);
        }
    }
}
