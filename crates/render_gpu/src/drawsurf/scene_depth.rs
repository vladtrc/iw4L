pub use render_contracts::scene_depth::{SCENE_DEPTH_FORMAT, SceneDepthTexture};
use wgpu::*;

pub(crate) fn stencil_state(bits: u32) -> StencilState {
    if bits & 0x40 == 0 {
        return StencilState::default();
    }
    let op = |value: u32| match value & 7 {
        0 => StencilOperation::Keep,
        1 => StencilOperation::Zero,
        2 => StencilOperation::Replace,
        3 => StencilOperation::IncrementClamp,
        4 => StencilOperation::DecrementClamp,
        5 => StencilOperation::Invert,
        6 => StencilOperation::IncrementWrap,
        _ => StencilOperation::DecrementWrap,
    };
    let face = |shift: u32| {
        let value = bits >> shift;
        StencilFaceState {
            pass_op: op(value),
            fail_op: op(value >> 3),
            depth_fail_op: op(value >> 6),
            compare: match (value >> 9) & 7 {
                0 => CompareFunction::Never,
                1 => CompareFunction::Less,
                2 => CompareFunction::Equal,
                3 => CompareFunction::LessEqual,
                4 => CompareFunction::Greater,
                5 => CompareFunction::NotEqual,
                6 => CompareFunction::GreaterEqual,
                _ => CompareFunction::Always,
            },
        }
    };
    let front = face(8);
    StencilState {
        front,
        back: if bits & 0x80 != 0 { face(20) } else { front },
        read_mask: 0xff,
        write_mask: 0xff,
    }
}
