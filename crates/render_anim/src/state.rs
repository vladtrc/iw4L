use std::collections::HashSet;
use std::sync::Arc;

#[derive(Clone, Copy, Default)]
pub struct RenderAnimAssets<'a> {
    pub weapons: Option<&'a frame::Tracked<assets::PreparedWeapons>>,
    pub models: Option<&'a frame::Tracked<assets::PreparedModelContent>>,
    pub scene_models: Option<&'a frame::Tracked<assets::PreparedSceneModels>>,
    pub load: Option<&'a assets::LoadRuntime>,
}

pub struct RenderAnimState {
    // App-scoped
    pub pending_film_output: crate::PendingFilmOutputFrame,
    pub(crate) film_capture_state: crate::occupancy::film_capture::State,
    pub(crate) render_focus_select: crate::occupancy::script_model::RenderFocusSelect,

    // Timeline-scoped (cleared on exit_timeline_scope and exit_match_scope)
    pub fpv_present_cursor: crate::anim::fpv_host::FpvPresentCursor,
    pub pending_fpv_spawn: crate::anim::fpv_host::PendingFpvSpawn,
    pub pending_fpv_notetracks: crate::anim::fpv_host::PendingFpvNotetracks,
    pub fpv_held_settled: crate::anim::fpv_host::FpvHeldSettled,
    pub fpv_held_life: crate::anim::fpv_host::FpvHeldLife,
    pub session_viewmodel: crate::occupancy::fpv_present::SessionViewmodel,
    pub session_view_kick: crate::occupancy::view_kick::SessionViewKick,
    pub killcam_camera: crate::occupancy::killcam::KillcamCamera,
    pub remote_missile_view: crate::occupancy::third_person::RemoteMissileView,
    pub pending_view_hurt: crate::occupancy::view_kick::PendingViewHurt,
    pub remote_bodies: crate::occupancy::remote_body::RemoteBodies,
    pub missile_effects: crate::occupancy::missile::MissileEffectsStore,

    // Match-scoped (cleared on exit_match_scope)
    pub anim_dobj_scene_skels: crate::anim::scene_submission::AnimDObjSceneSkels,
    pub scene_submissions: frame::EventJournal<crate::anim::scene_submission::AnimDObjSceneSubmission>,
    pub fpv_bolt_targets: crate::anim::fpv_host::FpvBoltTargets,
    pub fpv_pose_product: crate::anim::fpv_host::FpvPoseProduct,
    pub fpv_draw_plan: crate::draw::FpvDrawPlan,
    pub script_model_draw_plan: crate::draw::ScriptModelDrawPlan,
    pub missile_draw_plan: crate::draw::MissileDrawPlan,
    pub item_draw_plan: crate::draw::ItemDrawPlan,
    pub dyn_ent_draw_plan: crate::draw::DynEntDrawPlan,
    pub fpv_placement_root: crate::occupancy::fpv_present::FpvPlacementRoot,
    pub prepared_fpv: crate::anim::fpv_prepared::PreparedFpv,
    pub prepared_model_materials: crate::anim::model_materials::PreparedModelMaterials,
    pub gun_offset: crate::occupancy::view_kick::GunOffset,
    pub fpv_status_gap: frame::Tracked<crate::occupancy::fpv_present::FpvStatusGap>,
    pub(crate) fpv_status_last_rev: u64,
    pub(crate) held_sync_life_ended_cursor: frame::JournalCursor,
    pub(crate) held_sync_life_started_cursor: frame::JournalCursor,
    pub(crate) view_kick_life_started_cursor: frame::JournalCursor,

    pub remote_body_draw_plan: crate::draw::RemoteBodyDrawPlan,
    pub(crate) remote_geometry_revision: crate::anim::remote_body::RemoteGeometryRevision,
    pub(crate) remote_body_skinned_queue: crate::anim::remote_body::RemoteBodySkinnedQueue,
    pub(crate) remote_body_lighting_binds: crate::occupancy::remote_body::RemoteBodyLightingBinds,
    pub(crate) body_skin_shapes: crate::occupancy::remote_body::BodySkinShapes,
    pub(crate) prepared_remote_kits: crate::anim::remote_body::PreparedRemoteKits,
    pub(crate) remote_body_last_catalog: Option<Arc<render_material::RuntimeMaterialCatalog>>,
    pub host_dobj_pose_frame: crate::anim::dobj_pose::HostDObjPoseFrame,
    pub posed_player_frame: crate::anim::dobj_pose::PosedPlayerFrame,

    pub render_focus: crate::occupancy::script_model::RenderFocus,
    pub(crate) script_model_dobjs: crate::occupancy::script_model::ScriptModelDobjs,
    pub script_model_dobj_frame: crate::anim::dobj_pose::ScriptModelDObjFrame,
    pub script_model_bolt_demand: crate::anim::dobj_pose::ScriptModelBoltDemand,
    pub(crate) script_model_pose_product: crate::occupancy::script_model::ScriptModelPoseProduct,
    pub(crate) script_model_gpu_skin_cache: crate::occupancy::script_model::gpu_skin::Cache,
    pub(crate) script_model_pose_locals: crate::occupancy::script_model::ScriptModelPoseLocals,
    pub(crate) script_model_tess_locals: crate::occupancy::script_model::ScriptModelTessLocals,
    pub(crate) script_model_undrawable: HashSet<String>,

    pub missile_occupancy: crate::occupancy::missile::MissileOccupancy,
    pub(crate) missile_pose_product: crate::occupancy::missile::MissilePoseProduct,
    pub(crate) missile_draw_locals: crate::occupancy::missile::MissileDrawLocals,

    pub(crate) item_occupancy: crate::occupancy::item::ItemOccupancy,
    pub(crate) prepared_item_compositions: crate::anim::world_weapon::PreparedItemCompositions,
    pub(crate) item_pose_product: crate::occupancy::item::ItemPoseProduct,
    pub(crate) item_draw_locals: crate::occupancy::item::ItemDrawLocals,

    pub dyn_ent_cell_bits: crate::occupancy::dyn_ent::DynEntCellBits,
    pub dyn_ent_primary_light_vis: crate::occupancy::dyn_ent::DynEntPrimaryLightVis,
    pub(crate) dyn_ent_pose_product: crate::occupancy::dyn_ent::DynEntPoseProduct,
    pub(crate) dyn_ent_draw_locals: crate::occupancy::dyn_ent::DynEntDrawLocals,

    // Staged match resources
    pub dyn_ent_phys_clip: crate::occupancy::dyn_ent_phys::DynEntPhysClip,
    pub staged_dyn_ent_phys_clip: Option<crate::occupancy::dyn_ent_phys::DynEntPhysClip>,
    pub dyn_ent_phys_world: crate::occupancy::dyn_ent_phys::DynEntPhysWorld,
    pub staged_dyn_ent_phys_world: Option<crate::occupancy::dyn_ent_phys::DynEntPhysWorld>,
    pub atlas_clips: Option<crate::occupancy::killcam::AtlasClips>,
    pub staged_atlas_clips: Option<crate::occupancy::killcam::AtlasClips>,
    pub dyn_ent_phys_impulses: frame::EventJournal<crate::occupancy::dyn_ent_phys::DynEntPhysImpulse>,
    pub(crate) dyn_ent_impulses_cursor: frame::JournalCursor,
}

impl Default for RenderAnimState {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderAnimState {
    pub fn new() -> Self {
        let render_focus_select = crate::occupancy::script_model::RenderFocusSelect::from_env()
            .unwrap_or_else(|error| panic!("focused render observation refused: {error}"));
        Self {
            pending_film_output: Default::default(),
            film_capture_state: Default::default(),
            render_focus_select,
            fpv_present_cursor: Default::default(),
            pending_fpv_spawn: Default::default(),
            pending_fpv_notetracks: Default::default(),
            fpv_held_settled: Default::default(),
            fpv_held_life: Default::default(),
            session_viewmodel: Default::default(),
            session_view_kick: Default::default(),
            killcam_camera: Default::default(),
            remote_missile_view: Default::default(),
            pending_view_hurt: Default::default(),
            remote_bodies: Default::default(),
            missile_effects: Default::default(),
            anim_dobj_scene_skels: Default::default(),
            scene_submissions: Default::default(),
            fpv_bolt_targets: Default::default(),
            fpv_pose_product: Default::default(),
            fpv_draw_plan: Default::default(),
            script_model_draw_plan: Default::default(),
            missile_draw_plan: Default::default(),
            item_draw_plan: Default::default(),
            dyn_ent_draw_plan: Default::default(),
            fpv_placement_root: Default::default(),
            prepared_fpv: Default::default(),
            prepared_model_materials: Default::default(),
            gun_offset: Default::default(),
            fpv_status_gap: Default::default(),
            fpv_status_last_rev: 0,
            held_sync_life_ended_cursor: Default::default(),
            held_sync_life_started_cursor: Default::default(),
            view_kick_life_started_cursor: Default::default(),
            remote_body_draw_plan: Default::default(),
            remote_geometry_revision: Default::default(),
            remote_body_skinned_queue: Default::default(),
            remote_body_lighting_binds: Default::default(),
            body_skin_shapes: Default::default(),
            prepared_remote_kits: Default::default(),
            remote_body_last_catalog: None,
            host_dobj_pose_frame: Default::default(),
            posed_player_frame: Default::default(),
            render_focus: Default::default(),
            script_model_dobjs: Default::default(),
            script_model_dobj_frame: Default::default(),
            script_model_bolt_demand: Default::default(),
            script_model_pose_product: Default::default(),
            script_model_gpu_skin_cache: Default::default(),
            script_model_pose_locals: Default::default(),
            script_model_tess_locals: Default::default(),
            script_model_undrawable: HashSet::new(),
            missile_occupancy: Default::default(),
            missile_pose_product: Default::default(),
            missile_draw_locals: Default::default(),
            item_occupancy: Default::default(),
            prepared_item_compositions: Default::default(),
            item_pose_product: Default::default(),
            item_draw_locals: Default::default(),
            dyn_ent_cell_bits: Default::default(),
            dyn_ent_primary_light_vis: Default::default(),
            dyn_ent_pose_product: Default::default(),
            dyn_ent_draw_locals: Default::default(),
            dyn_ent_phys_clip: Default::default(),
            staged_dyn_ent_phys_clip: None,
            dyn_ent_phys_world: Default::default(),
            staged_dyn_ent_phys_world: None,
            atlas_clips: None,
            staged_atlas_clips: None,
            dyn_ent_phys_impulses: Default::default(),
            dyn_ent_impulses_cursor: Default::default(),
        }
    }

    pub fn advance_journals(&mut self) {
        self.scene_submissions.advance();
        self.dyn_ent_phys_impulses.advance();
    }

    pub fn stage_dyn_ent_phys(
        &mut self,
        clip: crate::occupancy::dyn_ent_phys::DynEntPhysClip,
        world: crate::occupancy::dyn_ent_phys::DynEntPhysWorld,
    ) {
        self.staged_dyn_ent_phys_clip = Some(clip);
        self.staged_dyn_ent_phys_world = Some(world);
    }

    pub fn stage_atlas_clips(&mut self, clips: crate::occupancy::killcam::AtlasClips) {
        self.staged_atlas_clips = Some(clips);
    }

    pub fn enter_match_scope(&mut self) {
        if let Some(clip) = self.staged_dyn_ent_phys_clip.take() {
            self.dyn_ent_phys_clip = clip;
        }
        if let Some(world) = self.staged_dyn_ent_phys_world.take() {
            self.dyn_ent_phys_world = world;
        }
        if let Some(clips) = self.staged_atlas_clips.take() {
            self.atlas_clips = Some(clips);
        }
    }

    pub fn discard_staging(&mut self, retiring: &mut frame::Retiring) {
        if let Some(clip) = self.staged_dyn_ent_phys_clip.take() {
            retiring.hand_over(clip);
        }
        if let Some(world) = self.staged_dyn_ent_phys_world.take() {
            retiring.hand_over(world);
        }
        if let Some(clips) = self.staged_atlas_clips.take() {
            retiring.hand_over(clips);
        }
    }

    pub fn exit_timeline_scope(&mut self) {
        self.fpv_present_cursor = Default::default();
        self.pending_fpv_spawn = Default::default();
        self.pending_fpv_notetracks = Default::default();
        self.fpv_held_settled = Default::default();
        self.fpv_held_life = Default::default();
        self.session_viewmodel = Default::default();
        self.session_view_kick = Default::default();
        self.killcam_camera = Default::default();
        self.remote_missile_view = Default::default();
        self.pending_view_hurt = Default::default();
        self.remote_bodies = Default::default();
        self.missile_effects = Default::default();
    }

    pub fn exit_match_scope(&mut self, retiring: &mut frame::Retiring) {
        self.exit_timeline_scope();
        self.discard_staging(retiring);
        let prev_clip = std::mem::take(&mut self.dyn_ent_phys_clip);
        retiring.hand_over(prev_clip);
        let prev_world = std::mem::take(&mut self.dyn_ent_phys_world);
        retiring.hand_over(prev_world);
        if let Some(prev_clips) = self.atlas_clips.take() {
            retiring.hand_over(prev_clips);
        }
        self.anim_dobj_scene_skels = Default::default();
        self.scene_submissions.clear();
        self.fpv_bolt_targets = Default::default();
        self.fpv_pose_product = Default::default();
        self.fpv_draw_plan = Default::default();
        self.script_model_draw_plan = Default::default();
        self.missile_draw_plan = Default::default();
        self.item_draw_plan = Default::default();
        self.dyn_ent_draw_plan = Default::default();
        self.fpv_placement_root = Default::default();
        self.prepared_fpv.clear();
        self.prepared_model_materials.clear();
        self.gun_offset = Default::default();
        self.fpv_status_gap = Default::default();
        self.fpv_status_last_rev = 0;
        self.remote_body_draw_plan = Default::default();
        self.remote_geometry_revision = Default::default();
        self.remote_body_skinned_queue = Default::default();
        self.remote_body_lighting_binds = Default::default();
        self.body_skin_shapes = Default::default();
        self.prepared_remote_kits = Default::default();
        self.remote_body_last_catalog = None;
        self.host_dobj_pose_frame = Default::default();
        self.posed_player_frame = Default::default();
        self.render_focus = Default::default();
        self.script_model_dobjs = Default::default();
        self.script_model_dobj_frame = Default::default();
        self.script_model_bolt_demand = Default::default();
        self.script_model_pose_product = Default::default();
        self.script_model_gpu_skin_cache = Default::default();
        self.script_model_pose_locals = Default::default();
        self.script_model_tess_locals = Default::default();
        self.script_model_undrawable.clear();
        self.missile_occupancy = Default::default();
        self.missile_pose_product = Default::default();
        self.missile_draw_locals = Default::default();
        self.item_occupancy = Default::default();
        self.prepared_item_compositions = Default::default();
        self.item_pose_product = Default::default();
        self.item_draw_locals = Default::default();
        self.dyn_ent_cell_bits = Default::default();
        self.dyn_ent_primary_light_vis = Default::default();
        self.dyn_ent_pose_product = Default::default();
        self.dyn_ent_draw_locals = Default::default();
        self.dyn_ent_phys_impulses.clear();
        self.dyn_ent_impulses_cursor = Default::default();
    }
}
