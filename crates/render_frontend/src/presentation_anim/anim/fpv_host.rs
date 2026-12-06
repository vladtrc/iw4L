use std::sync::Arc;

use glam::{Mat4, Vec3};

use crate::presentation_anim::anim::fpv::{
    EquippedFpv, FpvAuthoritySample, FpvPresentState, tick_equipped_fpv_with_predicted_fire,
};
use crate::presentation_anim::anim::fpv_pose::{FpvBoltFrame, PosedClip};
use crate::presentation_anim::anim::fpv_prepared::FpvRigSet;
use crate::presentation_anim::anim::fpv_rig::{BorrowedAnimation, FpvHandPose, PreparedFpvRig};
use assets::FpvMeshIndex;

#[derive(Default)]
pub struct FpvPresentCursor(pub FpvPresentState);

#[derive(Default)]
pub struct PendingFpvSpawn(pub Option<PendingFpvSpawnRequest>);

#[derive(Clone, Debug)]
pub struct PendingFpvSpawnRequest {
    pub weapon_handle: asset_game::WeaponHandle,
    pub parent_handle: Option<asset_game::WeaponHandle>,
    pub gun_index: FpvMeshIndex,
    pub catalog_id: u64,
    pub weapon_id: u32,
    pub parent_weapon: u32,
}

#[derive(Default)]
pub struct PendingFpvNotetracks {
    pub batch: Option<audio::ViewmodelNotetracks>,
}

#[derive(Default)]
pub struct FpvHeldSettled {
    pub weapon: Option<u32>,
    pub visual_donor: Option<u32>,
    pub viewmodel: Option<String>,
}

#[derive(Default)]
pub struct FpvHeldLife(pub Option<u32>);

#[derive(Default)]
pub struct FpvBoltTargets {
    pub pose: [Option<FpvBoltFrame>; 2],
    pub tracker_screen: Option<[Vec3; 3]>,
    pub tracker_light: Option<fx::FxBoltTarget>,
    pub flash: [Option<fx::FxBoltTarget>; 2],
    pub brass: [Option<fx::FxBoltTarget>; 2],
    pub knife: [Option<fx::FxBoltTarget>; 2],
    pub laser: [Option<fx::FxBoltTarget>; 2],
}

impl FpvBoltTargets {
    pub fn clear(&mut self) {
        self.pose = [None, None];
        self.tracker_screen = None;
        self.tracker_light = None;
        self.flash = [None, None];
        self.brass = [None, None];
        self.knife = [None, None];
        self.laser = [None, None];
    }

    pub fn set_pose(&mut self, hand: usize, bolt: FpvBoltFrame) {
        self.pose[hand] = Some(bolt);
    }
}

#[derive(Default)]
#[expect(
    clippy::large_enum_variant,
    reason = "The frame pose is moved once into its consumer and stays inline."
)]
pub enum FpvPoseKind {
    #[default]
    Hide,
    Refuse(std::borrow::Cow<'static, str>),
    Posed(FpvPosedFrame),
}

/// What one frame asked of the rig: bones per hand, and the lens the right hand
/// carries. No geometry — the surfaces this rig draws were settled when it was
/// prepared, and the vertices are written straight into the published plan.
pub struct FpvPosedFrame {
    pub secondary_bolt: Option<FpvBoltFrame>,
    pub poses: [Option<FpvHandPose>; 2],
    pub lens: Mat4,
    pub idle_sampled: bool,
}

#[derive(Default)]
pub struct FpvPoseProduct {
    pub drawgun: Option<i32>,
    pub kind: FpvPoseKind,
    pub camo: u8,
}

pub struct FpvPoseGenerator<'a> {
    pub dt: f32,
    pub equipped: &'a mut EquippedFpv,
    pub rigs: &'a FpvRigSet,
    pub active: &'a mut Option<Arc<PreparedFpvRig>>,
    pub cursor: &'a mut FpvPresentState,
    pub rocket: bool,
    pub melee: bool,
    pub ads: bool,
    pub jammed: bool,
    pub sample: Option<FpvAuthoritySample>,
    pub predicted_fire: bool,
    pub dual: bool,
    pub dual_offset: Option<f32>,
}

impl FpvPoseGenerator<'_> {
    pub fn generate(self) -> (FpvPoseKind, crate::presentation_anim::anim::fpv::FpvNotetracks) {
        self.generate_with_animation(&mut None)
    }

    pub(crate) fn generate_with_animation(
        mut self,
        playback: &mut Option<BorrowedAnimation>,
    ) -> (FpvPoseKind, crate::presentation_anim::anim::fpv::FpvNotetracks) {
        let (_pose, notifies) = tick_equipped_fpv_with_predicted_fire(
            self.equipped,
            self.cursor,
            self.sample,
            self.predicted_fire,
            self.dt,
        );
        let kind = self.pose_equipped(playback);
        (kind, notifies)
    }

    fn pose_equipped(&mut self, playback: &mut Option<BorrowedAnimation>) -> FpvPoseKind {
        let right: Vec<PosedClip<'_>> = self
            .equipped
            .controller
            .active_anims()
            .map(|a| PosedClip {
                node: a.node,
                clip: a.clip,
                time: a.time,
                weight: a.weight,
            })
            .collect();
        if right.is_empty() && playback.is_none() {
            return FpvPoseKind::Refuse(std::borrow::Cow::Borrowed(
                "FPV no active clips this frame",
            ));
        }
        let left: Vec<PosedClip<'_>> = match (self.dual, self.equipped.left.as_ref()) {
            (true, Some(left)) => left
                .active_anims()
                .map(|a| PosedClip {
                    node: a.node,
                    clip: a.clip,
                    time: a.time,
                    weight: a.weight,
                })
                .collect(),
            _ => Vec::new(),
        };
        let dual_drawn = !left.is_empty();

        let Some(prepared) =
            self.rigs
                .pick(self.rocket, dual_drawn, self.melee, self.ads, self.jammed)
        else {
            *self.active = None;
            return FpvPoseKind::Refuse(std::borrow::Cow::<'static, str>::Owned(format!(
                "FPV rig unavailable for `{gun_xmodel}`",
                gun_xmodel = (self.equipped.gun_xmodel.clone())
            )));
        };
        if self
            .active
            .as_ref()
            .is_none_or(|current| current.generation() != prepared.generation())
        {
            *self.active = Some(Arc::clone(prepared));
        }

        let combined = prepared.combines_hands();
        let pose = BorrowedAnimation::advance(
            playback,
            prepared,
            self.dt,
            &right,
            if combined { &left } else { &[] },
        )
        .unwrap_or_else(|| {
            if combined {
                prepared.pose_combined(&right, &left)
            } else {
                prepared.pose_hand(0, &right, Vec3::ZERO)
            }
        });
        let right_pose = match pose {
            Ok(pose) => pose,
            Err(cause) => {
                return FpvPoseKind::Refuse(
                    format!(
                        "FPV pose failed for `{}`: {cause}",
                        self.equipped.gun_xmodel
                    )
                    .into(),
                );
            }
        };
        let lens = right_pose.lens;
        let left_pose = if dual_drawn && !combined {
            let offset = self
                .dual_offset
                .filter(|offset| *offset != 0.0)
                .map(|offset| {
                    Vec3::from_array(weapon_iw4::dual_wield_view_model_origin_add(
                        1,
                        [-1.0, 0.0, 0.0],
                        offset,
                    ))
                })
                .unwrap_or(Vec3::ZERO);
            let pose = match prepared.pose_hand(1, &left, offset) {
                Ok(pose) => pose,
                Err(cause) => {
                    return FpvPoseKind::Refuse(
                        format!(
                            "FPV left pose failed for `{}`: {cause}",
                            self.equipped.gun_xmodel
                        )
                        .into(),
                    );
                }
            };
            Some(pose)
        } else {
            None
        };

        let secondary_bolt = prepared.secondary_bolt(&right_pose);
        let poses = [Some(right_pose), left_pose];
        FpvPoseKind::Posed(FpvPosedFrame {
            poses,
            secondary_bolt,
            lens,
            idle_sampled: true,
        })
    }
}
