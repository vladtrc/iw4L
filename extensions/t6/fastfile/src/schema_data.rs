use super::{
    ArrayFn, AssetSchema, BinOp, Eval::*, LoadFn, Op::*, PtrArrayFn, ScalarKind, Schema, StartLoad,
};
macro_rules! v {
    ($var:expr, $off:expr, $size:expr, u) => {
        Var {
            var: $var,
            steps: &[($off, false)],
            indices: &[],
            size: $size,
            kind: ScalarKind::Unsigned,
        }
    };
    ($var:expr, $off:expr, $size:expr, s) => {
        Var {
            var: $var,
            steps: &[($off, false)],
            indices: &[],
            size: $size,
            kind: ScalarKind::Signed,
        }
    };
    ($var:expr, $off:expr, $size:expr, f) => {
        Var {
            var: $var,
            steps: &[($off, false)],
            indices: &[],
            size: $size,
            kind: ScalarKind::Float,
        }
    };
}
macro_rules! raw {
    ($off:expr, $elem:expr, $count:expr) => {
        Raw {
            off: $off,
            deref: true,
            elem: $elem,
            count: $count,
        }
    };
    ($off:expr, $deref:expr, $elem:expr, $count:expr) => {
        Raw {
            off: $off,
            deref: $deref,
            elem: $elem,
            count: $count,
        }
    };
}
macro_rules! arr {
    ($off:expr, $func:expr, $count:expr) => {
        Array {
            off: $off,
            deref: true,
            func: $func,
            start: true,
            count: $count,
        }
    };
    ($off:expr, $deref:expr, $func:expr, $start:expr, $count:expr) => {
        Array {
            off: $off,
            deref: $deref,
            func: $func,
            start: $start,
            count: $count,
        }
    };
}
macro_rules! parr {
    ($off:expr, $deref:expr, $func:expr, $start:expr, $count:expr) => {
        PtrArray {
            off: $off,
            deref: $deref,
            func: $func,
            start: $start,
            count: $count,
        }
    };
}
macro_rules! xsa {
    ($off:expr, $deref:expr, $start:expr, $count:expr) => {
        XStringArray {
            off: $off,
            deref: $deref,
            start: $start,
            count: $count,
        }
    };
}
macro_rules! sng {
    ($off:expr, $load:expr) => {
        Single {
            off: $off,
            load: $load,
        }
    };
}
macro_rules! emb {
    ($off:expr, $load:expr) => {
        Embedded {
            off: $off,
            load: $load,
            start: false,
        }
    };
    ($off:expr, $load:expr, $start:expr) => {
        Embedded {
            off: $off,
            load: $load,
            start: $start,
        }
    };
}
macro_rules! al {
    ($off:expr, $asset:expr) => {
        IfNonZero(
            $off,
            &[AssetLoad {
                off: $off,
                asset: $asset,
            }],
        )
    };
}
macro_rules! nz_ra {
    ($off:expr, $align:expr, raw $elem:expr, $count:expr) => {
        IfNonZero(
            $off,
            &[Reuse {
                off: $off,
                temp: false,
                body: &[Alloc {
                    off: $off,
                    align: Num($align),
                    temp: false,
                    body: &[raw!($off, $elem, $count)],
                }],
            }],
        )
    };
    ($off:expr, $align:expr, arr $func:expr, $count:expr) => {
        IfNonZero(
            $off,
            &[Reuse {
                off: $off,
                temp: false,
                body: &[Alloc {
                    off: $off,
                    align: Num($align),
                    temp: false,
                    body: &[arr!($off, $func, $count)],
                }],
            }],
        )
    };
    ($off:expr, $align:expr, sng $load:expr) => {
        IfNonZero(
            $off,
            &[Reuse {
                off: $off,
                temp: false,
                body: &[Alloc {
                    off: $off,
                    align: Num($align),
                    temp: false,
                    body: &[sng!($off, $load)],
                }],
            }],
        )
    };
    ($off:expr, $align:expr, $inner:expr) => {
        IfNonZero(
            $off,
            &[Reuse {
                off: $off,
                temp: false,
                body: &[Alloc {
                    off: $off,
                    align: $align,
                    temp: false,
                    body: &[$inner],
                }],
            }],
        )
    };
    ($off:expr, $rtemp:expr, $align:expr, $atemp:expr, $inner:expr) => {
        IfNonZero(
            $off,
            &[Reuse {
                off: $off,
                temp: $rtemp,
                body: &[Alloc {
                    off: $off,
                    align: $align,
                    temp: $atemp,
                    body: &[$inner],
                }],
            }],
        )
    };
}
macro_rules! nz_a {
    ($off:expr, $align:expr, raw $elem:expr, $count:expr) => {
        IfNonZero(
            $off,
            &[Alloc {
                off: $off,
                align: Num($align),
                temp: false,
                body: &[raw!($off, $elem, $count)],
            }],
        )
    };
    ($off:expr, $align:expr, arr $func:expr, $count:expr) => {
        IfNonZero(
            $off,
            &[Alloc {
                off: $off,
                align: Num($align),
                temp: false,
                body: &[arr!($off, $func, $count)],
            }],
        )
    };
    ($off:expr, $align:expr, sng $load:expr) => {
        IfNonZero(
            $off,
            &[Alloc {
                off: $off,
                align: Num($align),
                temp: false,
                body: &[sng!($off, $load)],
            }],
        )
    };
    ($off:expr, $align:expr, $inner:expr) => {
        IfNonZero(
            $off,
            &[Alloc {
                off: $off,
                align: $align,
                temp: false,
                body: &[$inner],
            }],
        )
    };
    ($off:expr, $align:expr, $atemp:expr, $inner:expr) => {
        IfNonZero(
            $off,
            &[Alloc {
                off: $off,
                align: $align,
                temp: $atemp,
                body: &[$inner],
            }],
        )
    };
}
macro_rules! pf {
    (asset $a:expr, $sz:expr, $reus:expr, $al:expr) => {
        PtrArrayFn {
            size: $sz,
            load: None,
            reusable: $reus,
            asset: Some($a),
            align: Num($al),
        }
    };
    (load $l:expr, $sz:expr, $reus:expr, $al:expr) => {
        PtrArrayFn {
            size: $sz,
            load: Some($l),
            reusable: $reus,
            asset: None,
            align: Num($al),
        }
    };
}
macro_rules! lf {
    ($name:expr, $size:expr, $var:expr, [$($op:expr),* $(,)?]) => { LoadFn { name: $name, size: $size, start: StartLoad::Full, var: $var, body: &[$($op),*] } };
    ($name:expr, $size:expr, $start:expr, $var:expr, [$($op:expr),* $(,)?]) => { LoadFn { name: $name, size: $size, start: $start, var: $var, body: &[$($op),*] } };
}
macro_rules! t6_asset {
    ($($schema:tt)*) => { asset_core::zone_struct!(#[family(t6)] compiled $($schema)*) };
}
pub(super) static SCHEMA: Schema = Schema {
    assets: &[
        t6_asset!("AddonMapEnts", root: 9, align: 4, vars: 10, loads: [
        lf!("ClipMaterial", 12, 2, [XString(0)]),
        lf!("cbrushside_t", 12, 3, [nz_ra!(0, 4, raw 20, Num(1))]),
        lf!("cLeafBrushNode_s", 20, 4, [emb!(8, 7)]),
        lf!("cbrush_t", 96, 7, [nz_ra!(32, 4, sng 1), nz_ra!(88, 4, raw 12, Num(1))]),
        lf!("cmodel_t2", 76, 8, [nz_ra!(28, 4, sng 6)]),
        lf!("MapTriggers", 24, 0, [
            nz_ra!(4, 4, raw 8, v!(0, 0, 4, u)),
            nz_ra!(12, 4, raw 32, v!(0, 8, 4, u)),
            nz_ra!(20, 4, raw 20, v!(0, 16, 4, u)),
        ]),
        lf!("ClipInfo", 72, 1, [
            nz_ra!(4, 4, raw 20, v!(1, 0, 4, s)), nz_ra!(12, 4, arr 0, v!(1, 8, 4, u)),
            nz_ra!(20, 4, arr 1, v!(1, 16, 4, u)),
            nz_ra!(28, 4, arr 2, v!(1, 24, 4, u)),
            nz_ra!(36, 2, raw 2, v!(1, 32, 4, u)),
            nz_a!(44, 4, raw 12, v!(1, 40, 4, u)),
            nz_a!(52, 2, raw 2, v!(1, 48, 4, u)),
            nz_ra!(60, 128, arr 3, v!(1, 56, 2, u)),
            nz_ra!(64, 128, raw 24, v!(1, 56, 2, u)),
            nz_ra!(68, 4, raw 4, v!(1, 56, 2, u)),
        ]),
        lf!("cLeafBrushNodeData_t", 12, 5, [Chain(&[(Some(Bin(BinOp::Gt, &v!(4, 2, 2, s), &Num(0))), &[ emb!(0, 8), ])])]),
        lf!("cLeafBrushNodeLeaf_t", 4, 6, [nz_ra!(0, 2, raw 2, v!(4, 2, 2, s))]),
        lf!("AddonMapEnts", 52, 9, [
            Push(5), XString(0), nz_a!(4, 1, raw 1, v!(9, 8, 4, s)), emb!(12, 5), nz_ra!(36, 4, sng 6),
            nz_a!(44, 4, arr 4, v!(9, 40, 4, u)),
            nz_a!(48, 16, raw 64, v!(9, 40, 4, u)),
            Pop,
        ]),
    ], arrays: [(12, 0), (12, 1), (20, 2), (96, 3), (76, 4)]),
        t6_asset!("clipMap_t", root: 14, align: 4, vars: 15, loads: [
        lf!("ClipMaterial", 12, 1, [XString(0)]),
        lf!("cbrushside_t", 12, 2, [nz_ra!(0, 4, raw 20, Num(1))]),
        lf!("cLeafBrushNode_s", 20, 3, [emb!(8, 11)]),
        lf!("cbrush_t", 96, 6, [nz_ra!(32, 4, sng 1), nz_ra!(88, 4, raw 12, Num(1))]),
        lf!("cStaticModel_s", 84, 7, [al!(4, 46)]),
        lf!("cNode_t", 8, 8, [nz_ra!(0, 4, raw 20, Num(1))]),
        lf!("cmodel_t", 76, 9, [Block(0, &[nz_ra!(28, true, Num(4), true, sng!(28, 10))])]),
        lf!("DynEntityDef", 84, 10, [al!(32, 46), al!(36, 46), al!(44, 10), nz_ra!(52, 4, sng 13), al!(56, 28)]),
        lf!("XModelPiece", 16, 12, [al!(0, 46)]),
        lf!("PhysConstraint", 168, 13, [XString(20), XString(36), al!(140, 22)]),
        lf!("ClipInfo", 72, 0, [
            nz_ra!(4, 4, raw 20, v!(0, 0, 4, s)), nz_ra!(12, 4, arr 0, v!(0, 8, 4, u)),
            nz_ra!(20, 4, arr 1, v!(0, 16, 4, u)),
            nz_ra!(28, 4, arr 2, v!(0, 24, 4, u)),
            nz_ra!(36, 2, raw 2, v!(0, 32, 4, u)),
            nz_a!(44, 4, raw 12, v!(0, 40, 4, u)),
            nz_a!(52, 2, raw 2, v!(0, 48, 4, u)),
            nz_ra!(60, 128, arr 3, v!(0, 56, 2, u)),
            nz_ra!(64, 128, raw 24, v!(0, 56, 2, u)),
            nz_ra!(68, 4, raw 4, v!(0, 56, 2, u)),
        ]),
        lf!("cLeafBrushNodeData_t", 12, 4, [Chain(&[(Some(Bin(BinOp::Gt, &v!(3, 2, 2, s), &Num(0))), &[ emb!(0, 12), ])])]),
        lf!("cLeafBrushNodeLeaf_t", 4, 5, [nz_ra!(0, 2, raw 2, v!(3, 2, 2, s))]),
        lf!("XModelPieces", 12, 11, [XString(0), nz_a!(8, 4, arr 8, v!(11, 4, 4, s))]),
        lf!("clipMap_t", 332, 14, [
            Push(5), XString(0), emb!(8, 10),
            Block(0, &[nz_ra!(80, true, Num(4), true, sng!(80, 10))]),
            nz_a!(88, 4, arr 4, v!(14, 84, 4, u)),
            nz_a!(96, 4, arr 5, v!(14, 92, 4, u)),
            nz_a!(104, 4, raw 44, v!(14, 100, 4, u)),
            nz_a!(112, 4, raw 12, v!(14, 108, 4, u)),
            nz_a!(120, 2, raw 6, v!(14, 116, 4, s)),
            nz_a!(124, 1, raw 1, Bin(BinOp::Mul, &Bin(BinOp::Div, &Bin(BinOp::Add, &Bin(BinOp::Mul, &Num(3), &v!(14, 116, 4, s)), &Num(31)), &Num(32)), &Num(4))),
            nz_a!(132, 4, raw 16, v!(14, 128, 4, s)),
            nz_a!(140, 16, raw 32, v!(14, 136, 4, s)),
            nz_a!(148, 4, arr 6, v!(14, 144, 4, u)),
            nz_a!(160, 1, raw 1, Bin(BinOp::Mul, &v!(14, 152, 4, s), &v!(14, 156, 4, s))),
            al!(168, 21), nz_ra!(172, 16, sng 3), emb!(176, 6),
            nz_a!(264, 4, arr 7, Var { var: 14, steps: &[(254, false)], indices: &[(Num(0), 2)], size: 2, kind: ScalarKind::Unsigned }),
            nz_a!(268, 4, arr 7, Var { var: 14, steps: &[(254, false)], indices: &[(Num(1), 2)], size: 2, kind: ScalarKind::Unsigned }),
            Block(1, &[nz_a!(272, 4, raw 32, Var { var: 14, steps: &[(254, false)], indices: &[(Num(0), 2)], size: 2, kind: ScalarKind::Unsigned })]),
            Block(1, &[nz_a!(276, 4, raw 32, Var { var: 14, steps: &[(254, false)], indices: &[(Num(1), 2)], size: 2, kind: ScalarKind::Unsigned })]),
            Block(1, &[nz_a!(280, 4, raw 20, Var { var: 14, steps: &[(254, false)], indices: &[(Num(0), 2)], size: 2, kind: ScalarKind::Unsigned })]),
            Block(1, &[nz_a!(284, 4, raw 20, Var { var: 14, steps: &[(254, false)], indices: &[(Num(1), 2)], size: 2, kind: ScalarKind::Unsigned })]),
            Block(1, &[nz_a!(288, 4, raw 8, Var { var: 14, steps: &[(254, false)], indices: &[(Num(2), 2)], size: 2, kind: ScalarKind::Unsigned })]),
            Block(1, &[nz_a!(292, 4, raw 8, Var { var: 14, steps: &[(254, false)], indices: &[(Num(3), 2)], size: 2, kind: ScalarKind::Unsigned })]),
            Block(1, &[nz_a!(296, 4, raw 32, Var { var: 14, steps: &[(254, false)], indices: &[(Num(0), 2)], size: 2, kind: ScalarKind::Unsigned })]),
            Block(1, &[nz_a!(300, 4, raw 32, Var { var: 14, steps: &[(254, false)], indices: &[(Num(1), 2)], size: 2, kind: ScalarKind::Unsigned })]),
            Block(1, &[nz_a!(304, 4, raw 32, Var { var: 14, steps: &[(254, false)], indices: &[(Num(2), 2)], size: 2, kind: ScalarKind::Unsigned })]),
            Block(1, &[nz_a!(308, 4, raw 32, Var { var: 14, steps: &[(254, false)], indices: &[(Num(3), 2)], size: 2, kind: ScalarKind::Unsigned })]),
            nz_a!(316, 4, arr 9, v!(14, 312, 4, s)),
            Block(1, &[nz_a!(324, 4, raw 3188, v!(14, 320, 4, s))]),
            Pop,
        ]),
    ], arrays: [(12, 0), (12, 1), (20, 2), (96, 3), (84, 4), (8, 5), (76, 6), (84, 7), (16, 8), (168, 9)]),
        t6_asset!("ComWorld", root: 1, align: 4, vars: 2, loads: [
        lf!("ComPrimaryLight", 196, 0, [XString(192)]),
        lf!("ComWorld", 16, 1, [Push(5), XString(0), nz_a!(12, 4, arr 0, v!(1, 8, 4, u)), Pop]),
    ], arrays: [(196, 0)]),
        t6_asset!("ddlRoot_t", root: 4, align: 4, vars: 5, loads: [
        lf!("ddlStructDef_t", 20, 1, [XString(0), nz_a!(12, 4, arr 1, v!(1, 8, 4, s)), nz_a!(16, 4, raw 8, v!(1, 8, 4, s))]),
        lf!("ddlMemberDef_t", 44, 2, [XString(0)]),
        lf!("ddlEnumDef_t", 16, 3, [
            XString(0),
            nz_a!(8, Num(4), xsa!(8, true, true, v!(3, 4, 4, s))),
            nz_a!(12, 4, raw 8, v!(3, 4, 4, s)),
        ]),
        lf!("ddlDef_t", 28, 0, [nz_a!(8, 4, arr 0, v!(0, 12, 4, s)), nz_a!(16, 4, arr 2, v!(0, 20, 4, s)), nz_a!(24, 4, sng 3)]),
        lf!("ddlRoot_t", 8, 4, [Push(5), XString(0), nz_a!(4, 4, sng 3), Pop]),
    ], arrays: [(20, 0), (44, 1), (16, 2)]),
        t6_asset!("DestructibleDef", root: 2, align: 4, vars: 3, loads: [
        lf!("DestructiblePiece", 312, 0, [arr!(0, false, 1, false, Num(5)), al!(268, 27), XString(276), al!(280, 10), XString(284)]),
        lf!("DestructibleStage", 48, 1, [
            al!(16, 10), XString(20), XString(24), XString(28), parr!(32, false, 0, false, Num(3)), al!(44, 28),
        ]),
        lf!("DestructibleDef", 24, 2, [Push(5), XString(0), al!(4, 46), al!(8, 46), nz_a!(16, 4, arr 0, v!(2, 12, 4, s)), Pop]),
    ], arrays: [(312, 0), (48, 1)], ptrs: [pf!(asset 46, 248, false, 4)]),
        t6_asset!("EmblemSet", root: 5, align: 4, vars: 6, loads: [
        lf!("EmblemCategory", 8, 0, [XString(0), XString(4)]),
        lf!("EmblemIconType", 8, 1, [XString(0), XString(4)]),
        lf!("EmblemBGCategory", 8, 2, [XString(0), XString(4)]),
        lf!("EmblemIcon", 36, 3, [al!(0, 14), XString(4)]),
        lf!("EmblemBackground", 36, 4, [al!(0, 22), XString(4)]),
        lf!("EmblemSet", 60, 5, [
            Push(5), nz_a!(8, 4, raw 12, v!(5, 4, 4, s)), nz_a!(16, 4, arr 0, v!(5, 12, 4, s)),
            nz_a!(24, 4, arr 1, v!(5, 20, 4, s)), nz_a!(32, 4, arr 2, v!(5, 20, 4, s)),
            nz_a!(40, 4, arr 3, v!(5, 20, 4, s)), nz_a!(48, 4, arr 4, v!(5, 44, 4, s)),
            nz_a!(56, 2, raw 2, v!(5, 52, 4, s)), Pop,
        ]),
    ], arrays: [(8, 0), (8, 1), (8, 2), (36, 3), (36, 4)]),
        t6_asset!("FontIcon", root: 2, align: 4, vars: 3, loads: [
        lf!("FontIconEntry", 24, 0, [emb!(0, 1), al!(8, 22)]),
        lf!("FontIconName", 8, 1, [XString(0)]),
        lf!("FontIcon", 20, 2, [
            Push(5), XString(0), nz_ra!(12, 4, arr 0, v!(2, 4, 4, u)), nz_ra!(16, 4, raw 8, v!(2, 8, 4, u)), Pop,
        ]),
    ], arrays: [(24, 0)]),
        t6_asset!("Font_s", root: 0, align: 4, vars: 1, loads: [
            lf!("Font_s", 36, 0, [
                Push(5), XString(0), al!(20, 22), al!(24, 22),
                nz_ra!(28, 4, raw 24, v!(0, 12, 4, s)),
                nz_ra!(32, 4, raw 8, v!(0, 16, 4, s)),
                Pop,
            ]),
        ]),
        t6_asset!("FootstepFXTableDef", root: 0, align: 4, vars: 1, loads: [
        lf!("FootstepFXTableDef", 132, 0, [Push(5), XString(0), parr!(4, false, 0, false, Num(32)), Pop]),
    ], ptrs: [pf!(asset 10, 76, false, 4)]),
        t6_asset!("FootstepTableDef", root: 0, align: 4, vars: 1, loads: [
            lf!("FootstepTableDef", 900, 0, [Push(5), XString(0), Pop]),
        ]),
        t6_asset!("FxEffectDef", root: 8, align: 4, vars: 9, loads: [
        lf!("FxElemDef", 292, 0, [
            nz_a!(188, 4, raw 96, Bin(BinOp::Add, &v!(0, 186, 1, s), &Num(1))),
            nz_a!(192, 4, raw 48, Bin(BinOp::Add, &v!(0, 187, 1, s), &Num(1))),
            emb!(196, 3), emb!(224, 4), emb!(228, 4), emb!(232, 4), emb!(252, 4), emb!(256, 5), emb!(280, 6),
        ]),
        lf!("FxElemMarkVisuals", 8, 2, [parr!(0, false, 0, false, Num(2))]),
        lf!("FxElemVisuals", 4, 3, [
            Chain(&[(Some(Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(0)), &Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(1))), &Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(2))), &Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(3))), &Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(4))), &Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(5))), &Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(6)))), &[
                al!(0, 22),
                ]), (Some(Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(7))), &[
                al!(0, 46),
                ]), (Some(Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(12))), &[
                emb!(0, 4),
                ]), (Some(Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(10))), &[
                XString(0),
                ]), (Some(Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(9))), &[
                al!(0, 15),
            ])]),
        ]),
        lf!("FxElemDefVisuals", 4, 1, [
            Chain(&[(Some(Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(11))), &[
                nz_a!(0, 4, arr 1, v!(0, 185, 1, s)),
                ]), (Some(Bin(BinOp::Gt, &v!(0, 185, 1, s), &Num(1))), &[
                nz_a!(0, 4, arr 2, v!(0, 185, 1, s)),
                ]), (None, &[
                emb!(0, 2),
            ])]),
        ]),
        lf!("FxEffectDefRef", 4, 4, [Chain(&[(None, &[ XString(0), ])])]),
        lf!("FxElemExtendedDefPtr", 4, 5, [
            Chain(&[(Some(Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(5))), &[
                nz_a!(0, 4, sng 7),
                ]), (Some(Bin(BinOp::Eq, &v!(0, 184, 1, s), &Num(9))), &[
                nz_a!(0, 4, raw 12, Num(1)),
                ]), (None, &[
                nz_a!(0, 1, raw 1, Num(1)),
            ])]),
        ]),
        lf!("FxElemSpawnSound", 4, 7, [XString(0)]),
        lf!("FxTrailDef", 28, 6, [nz_a!(16, 4, raw 20, v!(6, 12, 4, s)), nz_a!(24, 2, raw 2, v!(6, 20, 4, s))]),
        lf!("FxEffectDef", 76, 8, [
            Push(5), XString(0),
            nz_a!(28, 4, arr 0, Bin(BinOp::Add, &Bin(BinOp::Add, &v!(8, 8, 2, s), &v!(8, 10, 2, s)), &v!(8, 12, 2, s))),
            Pop,
        ]),
    ], arrays: [(292, 0), (8, 1), (4, 2)], ptrs: [pf!(asset 22, 112, false, 4)]),
        t6_asset!("FxImpactTable", root: 1, align: 4, vars: 2, loads: [
        lf!("FxImpactEntry", 144, 0, [parr!(0, false, 0, false, Num(32)), parr!(128, false, 0, false, Num(4))]),
        lf!("FxImpactTable", 8, 1, [Push(5), XString(0), nz_a!(4, 4, arr 0, Num(21)), Pop]),
    ], arrays: [(144, 0)], ptrs: [pf!(asset 10, 76, false, 4)]),
        t6_asset!("GameWorldMp", root: 6, align: 4, vars: 7, loads: [
        lf!("pathnode_tree_t", 16, 3, [emb!(8, 4)]),
        lf!("pathnode_t", 144, 1, [emb!(0, 3)]),
        lf!("PathData", 40, 0, [
            nz_a!(8, 4, arr 0, Bin(BinOp::Add, &v!(0, 0, 4, u), &Num(128))),
            Block(1, &[nz_a!(12, 16, raw 16, Bin(BinOp::Add, &v!(0, 0, 4, u), &Num(128)))]),
            nz_a!(20, 1, raw 1, v!(0, 16, 4, s)), nz_a!(28, 1, raw 1, v!(0, 24, 4, s)),
            nz_a!(36, 4, arr 1, v!(0, 32, 4, s)),
        ]),
        lf!("pathnode_constant_t", 68, 2, [nz_a!(64, 4, raw 16, v!(2, 60, 2, u))]),
        lf!("pathnode_tree_info_t", 8, 4, [
            Chain(&[(Some(Bin(BinOp::Lt, &v!(3, 0, 4, s), &Num(0))), &[
                emb!(0, 5),
                ]), (None, &[
                parr!(0, false, 0, false, Num(2)),
            ])]),
        ]),
        lf!("pathnode_tree_nodes_t", 8, 5, [nz_a!(4, 2, raw 2, v!(5, 0, 4, s))]),
        lf!("GameWorldMp", 44, 6, [Push(5), XString(0), emb!(4, 2), Pop]),
    ], arrays: [(144, 1), (16, 0)], ptrs: [pf!(load 0, 16, true, 4)]),
        t6_asset!("GameWorldSp", root: 6, align: 4, vars: 7, loads: [
        lf!("pathnode_tree_t", 16, 3, [emb!(8, 4)]),
        lf!("pathnode_t", 144, 1, [emb!(0, 3)]),
        lf!("PathData", 40, 0, [
            nz_a!(8, 4, arr 0, Bin(BinOp::Add, &v!(0, 0, 4, u), &Num(128))),
            Block(1, &[nz_a!(12, 16, raw 16, Bin(BinOp::Add, &v!(0, 0, 4, u), &Num(128)))]),
            nz_a!(20, 1, raw 1, v!(0, 16, 4, s)), nz_a!(28, 1, raw 1, v!(0, 24, 4, s)),
            nz_a!(36, 4, arr 1, v!(0, 32, 4, s)),
        ]),
        lf!("pathnode_constant_t", 68, 2, [nz_a!(64, 4, raw 16, v!(2, 60, 2, u))]),
        lf!("pathnode_tree_info_t", 8, 4, [
            Chain(&[(Some(Bin(BinOp::Lt, &v!(3, 0, 4, s), &Num(0))), &[
                emb!(0, 5),
                ]), (None, &[
                parr!(0, false, 0, false, Num(2)),
            ])]),
        ]),
        lf!("pathnode_tree_nodes_t", 8, 5, [nz_a!(4, 2, raw 2, v!(5, 0, 4, s))]),
        lf!("GameWorldSp", 44, 6, [Push(5), XString(0), emb!(4, 2), Pop]),
    ], arrays: [(144, 1), (16, 0)], ptrs: [pf!(load 0, 16, true, 4)]),
        t6_asset!("GfxImage", root: 2, align: 4, vars: 3, loads: [
            lf!("GfxTexture", 4, 0, [Chain(&[(None, &[ Block(0, &[nz_ra!(0, true, Num(4), true, sng!(0, 1))]), ])])]),
            lf!("GfxImageLoadDef", 16, StartLoad::Partial(12), 1, [raw!(12, false, 1, v!(1, 8, 4, s))]),
            lf!("GfxImage", 80, 2, [Push(5), XString(72), emb!(0, 0), Pop]),
        ]),
        t6_asset!("GfxLightDef", root: 1, align: 4, vars: 2, loads: [
            lf!("GfxLightImage", 8, 0, [al!(0, 14)]),
            lf!("GfxLightDef", 16, 1, [Push(5), XString(0), emb!(4, 0), Pop]),
        ]),
        t6_asset!("GfxWorld", root: 27, align: 4, vars: 28, loads: [
        lf!("GfxCell", 48, 4, [
            nz_a!(28, 4, arr 1, v!(4, 24, 4, s)), nz_a!(36, 4, arr 2, v!(4, 32, 4, s)),
            nz_a!(44, 1, raw 1, v!(4, 40, 1, s)),
        ]),
        lf!("GfxAabbTree", 40, 5, [nz_ra!(32, 2, raw 2, v!(5, 30, 2, u))]),
        lf!("GfxPortal", 92, 6, [nz_ra!(32, 4, sng 0), nz_a!(36, 4, raw 12, v!(6, 40, 1, s))]),
        lf!("GfxReflectionProbe", 76, 8, [al!(60, 14), nz_a!(64, 4, raw 96, v!(8, 68, 4, u))]),
        lf!("GfxLightmapArray", 8, 9, [al!(0, 14), al!(4, 14)]),
        lf!("MaterialMemory", 8, 13, [al!(0, 22)]),
        lf!("SSkinInstance", 96, 15, [
            nz_ra!(64, 4, sng 22), nz_ra!(68, 4, sng 23), nz_ra!(72, 4, sng 24),
            nz_a!(76, 4, raw 16, Var { var: 15, steps: &[(68, true), (0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }),
        ]),
        lf!("GfxShadowGeometry", 12, 19, [nz_a!(4, 2, raw 2, v!(19, 0, 2, u)), nz_a!(8, 2, raw 2, v!(19, 2, 2, u))]),
        lf!("GfxLightRegion", 8, 20, [nz_a!(4, 4, arr 9, v!(20, 0, 4, u))]),
        lf!("GfxLightRegionHull", 80, 21, [nz_a!(76, 4, raw 20, v!(21, 72, 4, u))]),
        lf!("GfxSurface", 80, 23, [al!(48, 22)]),
        lf!("GfxStaticModelDrawInst", 152, 24, [al!(56, 46), arr!(104, false, 12, false, Num(4))]),
        lf!("GfxStaticModelLmapVertexInfo", 12, 25, [nz_a!(0, 4, raw 4, v!(25, 8, 2, u))]),
        lf!("GfxWaterBuffer", 8, 27, [nz_a!(4, 4, raw 16, Bin(BinOp::Div, &v!(27, 0, 4, u), &Num(16)))]),
        lf!("GfxWorldStreamInfo", 16, 0, [nz_a!(4, 16, raw 48, v!(0, 0, 4, s)), nz_a!(12, 4, raw 4, v!(0, 8, 4, s))]),
        lf!("GfxLight", 352, 1, [al!(336, 15)]),
        lf!("GfxWorldDpvsPlanes", 16, 2, [
            nz_ra!(4, 4, raw 20, v!(3, 8, 4, s)), nz_a!(8, 2, raw 2, v!(3, 12, 4, s)),
            Block(1, &[nz_a!(12, 4, raw 4, Bin(BinOp::Mul, &v!(2, 0, 4, s), &Num(512)))]),
        ]),
        lf!("GfxWorldDraw", 68, 7, [
            nz_a!(4, 4, arr 3, v!(7, 0, 4, u)),
            Block(1, &[nz_a!(8, 4, raw 4, v!(7, 0, 4, u))]),
            nz_a!(16, 4, arr 4, v!(7, 12, 4, s)),
            Block(1, &[nz_a!(20, 4, raw 4, v!(7, 12, 4, s))]),
            Block(1, &[nz_a!(24, 4, raw 4, v!(7, 12, 4, s))]),
            emb!(36, 18), emb!(48, 19), nz_a!(60, 2, raw 2, v!(7, 56, 4, s)),
        ]),
        lf!("GfxWorldVertexData0", 8, 10, [nz_a!(0, 128, raw 1, v!(7, 32, 4, u))]),
        lf!("GfxWorldVertexData1", 8, 11, [nz_a!(0, 128, raw 1, v!(7, 44, 4, u))]),
        lf!("GfxLightGrid", 72, 12, [
            nz_a!(28, 2, raw 2, Bin(BinOp::Add, &Bin(BinOp::Sub, &Var { var: 12, steps: &[(10, false)], indices: &[(v!(12, 20, 4, u), 2)], size: 2, kind: ScalarKind::Unsigned }, &Var { var: 12, steps: &[(4, false)], indices: &[(v!(12, 20, 4, u), 2)], size: 2, kind: ScalarKind::Unsigned }), &Num(1))),
            nz_a!(36, 4, raw 1, v!(12, 32, 4, u)),
            nz_a!(44, 4, raw 4, v!(12, 40, 4, u)),
            nz_a!(52, 4, raw 168, v!(12, 48, 4, u)),
            nz_a!(60, 4, raw 54, v!(12, 56, 4, u)),
            nz_a!(68, 4, raw 40, v!(12, 64, 4, u)),
        ]),
        lf!("sunflare_t", 96, 14, [al!(4, 22), al!(8, 22)]),
        lf!("SSkinShaders", 20, 16, [
            nz_a!(0, 128, raw 1, v!(16, 12, 4, s)),
            nz_a!(4, 4, raw 1, v!(16, 12, 4, s)), nz_a!(8, 4, raw 1, v!(16, 16, 4, s)),
        ]),
        lf!("SSkinModel", 16, 17, [nz_a!(8, 4, raw 16, v!(17, 0, 4, s)), nz_a!(12, 2, raw 2, v!(17, 4, 4, s))]),
        lf!("SSkinAnim", 16, 18, [
            nz_a!(12, 128, raw 4, Bin(BinOp::Mul, &Bin(BinOp::Mul, &Num(4), &v!(18, 4, 4, s)), &v!(18, 8, 4, s))),
        ]),
        lf!("GfxWorldDpvsStatic", 116, 22, [
            Block(1, &[nz_a!(48, 128, raw 1, v!(22, 40, 4, u))]),
            Block(1, &[nz_a!(52, 128, raw 1, v!(22, 40, 4, u))]),
            Block(1, &[nz_a!(56, 128, raw 1, v!(22, 40, 4, u))]),
            Block(1, &[nz_a!(60, 128, raw 1, v!(22, 44, 4, u))]),
            Block(1, &[nz_a!(64, 128, raw 1, v!(22, 44, 4, u))]),
            Block(1, &[nz_a!(68, 128, raw 1, v!(22, 44, 4, u))]),
            Block(1, &[nz_a!(72, 128, raw 1, v!(22, 40, 4, u))]),
            Block(1, &[nz_a!(76, 128, raw 1, v!(22, 44, 4, u))]),
            Block(1, &[nz_a!(100, 128, raw 1, v!(22, 44, 4, u))]),
            Block(1, &[nz_a!(104, 128, raw 1, v!(22, 44, 4, u))]),
            nz_a!(108, 128, raw 1, v!(22, 40, 4, u)),
            nz_a!(80, 2, raw 2, v!(22, 4, 4, u)),
            nz_a!(84, 4, raw 36, v!(22, 0, 4, u)),
            nz_a!(88, 16, arr 10, v!(3, 16, 4, s)),
            nz_a!(92, 4, arr 11, v!(22, 0, 4, u)),
            Block(1, &[nz_a!(96, 4, raw 8, v!(22, 4, 4, u))]),
        ]),
        lf!("GfxWorldDpvsDynamic", 52, 26, [
            Block(1, &[nz_a!(16, 4, raw 4, Bin(BinOp::Mul, &Var { var: 26, steps: &[(0, false)], indices: &[(Num(0), 4)], size: 4, kind: ScalarKind::Unsigned }, &Var { var: 3, steps: &[(372, false), (0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }))]),
            Block(1, &[nz_a!(20, 4, raw 4, Bin(BinOp::Mul, &Var { var: 26, steps: &[(0, false)], indices: &[(Num(1), 4)], size: 4, kind: ScalarKind::Unsigned }, &Var { var: 3, steps: &[(372, false), (0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }))]),
            Block(1, &[nz_a!(24, 16, raw 1, Bin(BinOp::Mul, &Num(32), &Var { var: 26, steps: &[(0, false)], indices: &[(Num(0), 4)], size: 4, kind: ScalarKind::Unsigned }))]),
            Block(1, &[nz_a!(28, 16, raw 1, Bin(BinOp::Mul, &Num(32), &Var { var: 26, steps: &[(0, false)], indices: &[(Num(0), 4)], size: 4, kind: ScalarKind::Unsigned }))]),
            Block(1, &[nz_a!(32, 16, raw 1, Bin(BinOp::Mul, &Num(32), &Var { var: 26, steps: &[(0, false)], indices: &[(Num(0), 4)], size: 4, kind: ScalarKind::Unsigned }))]),
            Block(1, &[nz_a!(36, 16, raw 1, Bin(BinOp::Mul, &Num(32), &Var { var: 26, steps: &[(0, false)], indices: &[(Num(1), 4)], size: 4, kind: ScalarKind::Unsigned }))]),
            Block(1, &[nz_a!(40, 16, raw 1, Bin(BinOp::Mul, &Num(32), &Var { var: 26, steps: &[(0, false)], indices: &[(Num(1), 4)], size: 4, kind: ScalarKind::Unsigned }))]),
            Block(1, &[nz_a!(44, 16, raw 1, Bin(BinOp::Mul, &Num(32), &Var { var: 26, steps: &[(0, false)], indices: &[(Num(1), 4)], size: 4, kind: ScalarKind::Unsigned }))]),
        ]),
        lf!("GfxWorld", 1028, 3, [
            Push(5), XString(0), XString(4), emb!(20, 14), XString(36), nz_ra!(256, 16, sng 15),
            nz_a!(272, 4, raw 32, v!(3, 268, 4, u)),
            nz_a!(280, 4, raw 16, v!(3, 276, 4, u)),
            nz_a!(288, 4, raw 16, v!(3, 284, 4, u)),
            nz_a!(296, 4, raw 24, v!(3, 292, 4, u)),
            nz_a!(304, 4, raw 16, v!(3, 300, 4, u)),
            nz_a!(312, 4, raw 100, v!(3, 308, 4, u)),
            nz_a!(320, 4, raw 16, v!(3, 316, 4, u)),
            nz_a!(328, 4, raw 48, v!(3, 324, 4, u)),
            nz_a!(336, 4, raw 16, v!(3, 332, 4, u)),
            nz_a!(344, 4, raw 36, v!(3, 340, 4, u)),
            nz_a!(352, 4, raw 16, v!(3, 348, 4, u)),
            emb!(372, 16),
            nz_a!(392, 4, arr 0, Var { var: 3, steps: &[(372, false), (0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }),
            emb!(396, 17), emb!(464, 20),
            nz_a!(540, 16, raw 64, v!(3, 536, 4, s)),
            nz_a!(576, 4, arr 5, v!(3, 572, 4, s)),
            emb!(580, 21), al!(740, 14),
            Block(1, &[nz_a!(744, 4, raw 4, Bin(BinOp::Mul, &Var { var: 3, steps: &[(372, false), (0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Bin(BinOp::Div, &Bin(BinOp::Add, &Var { var: 3, steps: &[(372, false), (0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(31)), &Num(32))))]),
            Block(1, &[nz_a!(748, 4, raw 8, Var { var: 3, steps: &[(900, false), (8, false)], indices: &[(Num(0), 4)], size: 4, kind: ScalarKind::Unsigned })]),
            Block(1, &[nz_a!(752, 4, raw 4, Var { var: 3, steps: &[(900, false), (8, false)], indices: &[(Num(1), 4)], size: 4, kind: ScalarKind::Unsigned })]),
            Block(1, &[nz_a!(756, 4, raw 4, Bin(BinOp::Mul, &Bin(BinOp::Sub, &Bin(BinOp::Sub, &v!(3, 264, 4, u), &v!(3, 260, 4, u)), &Num(1)), &Num(8192)))]),
            Block(1, &[nz_a!(760, 4, raw 4, Bin(BinOp::Mul, &Var { var: 3, steps: &[(900, false), (8, false)], indices: &[(Num(0), 4)], size: 4, kind: ScalarKind::Unsigned }, &Bin(BinOp::Sub, &Bin(BinOp::Sub, &v!(3, 264, 4, u), &v!(3, 260, 4, u)), &Num(1))))]),
            Block(1, &[nz_a!(764, 4, raw 4, Bin(BinOp::Mul, &Var { var: 3, steps: &[(900, false), (8, false)], indices: &[(Num(1), 4)], size: 4, kind: ScalarKind::Unsigned }, &Bin(BinOp::Sub, &Bin(BinOp::Sub, &v!(3, 264, 4, u), &v!(3, 260, 4, u)), &Num(1))))]),
            nz_a!(772, 16, arr 6, v!(3, 768, 4, u)),
            nz_a!(776, 4, arr 7, v!(3, 264, 4, u)),
            nz_a!(780, 4, arr 8, v!(3, 264, 4, u)),
            emb!(784, 25), emb!(900, 26), arr!(956, false, 13, false, Num(2)), al!(972, 22), al!(976, 22),
            al!(980, 22), al!(984, 22),
            nz_a!(992, 4, raw 68, v!(3, 988, 4, u)),
            nz_a!(1000, 4, raw 24, v!(3, 996, 4, u)),
            nz_a!(1012, 4, raw 56, v!(3, 1004, 4, u)),
            nz_a!(1016, 4, raw 32, v!(3, 1008, 4, u)),
            Pop,
        ]),
    ], arrays: [(48, 0), (40, 1), (92, 2), (76, 3), (8, 4), (8, 5), (96, 6), (12, 7), (8, 8), (80, 9), (80, 10), (152, 11), (12, 12), (8, 13)]),
        t6_asset!("Glasses", root: 2, align: 4, vars: 3, loads: [
        lf!("Glass", 140, 0, [nz_ra!(16, 4, sng 1), nz_a!(80, 4, raw 8, v!(0, 77, 1, s))]),
        lf!("GlassDef", 60, 1, [
            XString(0), al!(28, 22), al!(32, 22), al!(36, 22), XString(40), XString(44), XString(48), al!(52, 10),
            al!(56, 10),
        ]),
        lf!("Glasses", 56, 2, [Push(5), XString(0), nz_a!(8, 4, arr 0, v!(2, 4, 4, u)), Pop]),
    ], arrays: [(140, 0)]),
        t6_asset!("KeyValuePairs", root: 1, align: 4, vars: 2, loads: [
        lf!("KeyValuePair", 12, 0, [XString(8)]),
        lf!("KeyValuePairs", 12, 1, [Push(5), XString(0), nz_a!(8, 4, arr 0, v!(1, 4, 4, u)), Pop]),
    ], arrays: [(12, 0)]),
        t6_asset!("LeaderboardDef", root: 1, align: 4, vars: 2, loads: [
        lf!("LbColumnDef", 44, 0, [XString(0), XString(16), XString(32)]),
        lf!("LeaderboardDef", 36, 1, [Push(5), XString(0), nz_a!(24, 4, arr 0, v!(1, 8, 4, s)), Pop]),
    ], arrays: [(44, 0)]),
        t6_asset!("LocalizeEntry", root: 0, align: 4, vars: 1, loads: [
            lf!("LocalizeEntry", 8, 0, [Push(5), XString(0), XString(4), Pop]),
        ]),
        t6_asset!("MapEnts", root: 1, align: 4, vars: 2, loads: [
            lf!("MapTriggers", 24, 0, [
                nz_ra!(4, 4, raw 8, v!(0, 0, 4, u)),
                nz_ra!(12, 4, raw 32, v!(0, 8, 4, u)),
                nz_ra!(20, 4, raw 20, v!(0, 16, 4, u)),
            ]),
            lf!("MapEnts", 36, 1, [Push(5), XString(0), nz_a!(4, 1, raw 1, v!(1, 8, 4, s)), emb!(12, 0), Pop]),
        ]),
        t6_asset!("Material", root: 2, align: 4, vars: 3, loads: [
        lf!("MaterialTextureDef", 16, 1, [al!(12, 14)]),
        lf!("MaterialInfo", 48, 0, [XString(0)]),
        lf!("Material", 112, 2, [
            Push(5), emb!(0, 1), al!(92, 23),
            nz_ra!(96, 4, arr 0, v!(2, 84, 1, u)),
            nz_ra!(100, 16, raw 32, v!(2, 85, 1, u)),
            nz_ra!(104, 8, raw 20, v!(2, 86, 1, u)),
            al!(108, 22), Pop,
        ]),
    ], arrays: [(16, 0)]),
        t6_asset!("MaterialTechniqueSet", root: 10, align: 4, vars: 11, loads: [
        lf!("MaterialTechnique", 32, StartLoad::Partial(8), 0, [arr!(8, false, 0, true, v!(0, 6, 2, u)), XString(0)]),
        lf!("MaterialPass", 24, 1, [
            nz_ra!(4, 4, sng 3), nz_ra!(0, 4, raw 116, Num(1)), nz_ra!(8, 4, sng 4),
            nz_a!(20, 4, arr 1, Bin(BinOp::Add, &Bin(BinOp::Add, &v!(1, 12, 1, u), &v!(1, 13, 1, u)), &v!(1, 14, 1, u))),
        ]),
        lf!("MaterialShaderArgument", 12, 8, [emb!(8, 9)]),
        lf!("MaterialVertexShader", 16, 2, [XString(0), emb!(4, 5)]),
        lf!("MaterialPixelShader", 16, 5, [XString(0), emb!(4, 7)]),
        lf!("MaterialVertexShaderProgram", 12, 3, [emb!(4, 6)]),
        lf!("GfxVertexShaderLoadDef", 8, 4, [nz_a!(0, 1, raw 1, v!(4, 4, 4, u))]),
        lf!("MaterialPixelShaderProgram", 12, 6, [emb!(4, 8)]),
        lf!("GfxPixelShaderLoadDef", 8, 7, [nz_a!(0, 1, raw 1, v!(7, 4, 4, u))]),
        lf!("MaterialArgumentDef", 4, 9, [
            Chain(&[(Some(Bin(BinOp::LogicOr, &Bin(BinOp::Eq, &v!(8, 0, 2, s), &Num(1)), &Bin(BinOp::Eq, &v!(8, 0, 2, s), &Num(7)))), &[
                nz_ra!(0, 4, raw 16, Num(1)),
            ])]),
        ]),
        lf!("MaterialTechniqueSet", 152, 10, [Push(5), XString(0), parr!(8, false, 0, false, Num(36)), Pop]),
    ], arrays: [(24, 1), (12, 2)], ptrs: [pf!(load 0, 32, true, 4)]),
        t6_asset!("MemoryBlock", root: 1, align: 4, vars: 2, loads: [
            lf!("MemoryBlockData", 4, 0, [
                Chain(&[(Some(v!(1, 4, 1, u)), &[
                    Block(1, &[
                    IfNonZero(0, &[
                    Alloc { off: 0, align: v!(1, 12, 4, u), temp: false, body: &[
                    raw!(0, 1, v!(1, 8, 4, u)),
                    ] },
                    ]),
                    ]),
                    ]), (Some(v!(1, 5, 1, u)), &[
                    Block(2, &[
                    IfNonZero(0, &[
                    Alloc { off: 0, align: v!(1, 12, 4, u), temp: false, body: &[
                    raw!(0, 1, v!(1, 8, 4, u)),
                    ] },
                    ]),
                    ]),
                    ]), (Some(v!(1, 6, 1, u)), &[
                    Block(7, &[
                    IfNonZero(0, &[
                    Alloc { off: 0, align: v!(1, 12, 4, u), temp: false, body: &[
                    raw!(0, 1, v!(1, 8, 4, u)),
                    ] },
                    ]),
                    ]),
                ])]),
            ]),
            lf!("MemoryBlock", 20, 1, [Push(5), XString(0), emb!(16, 0), Pop]),
        ]),
        t6_asset!("menuDef_t", root: 28, align: 8, vars: 29, loads: [
        lf!("itemDef_s", 272, 10, [
            emb!(0, 5), XString(176), XString(180), XString(184), XString(188), emb!(196, 14),
            nz_a!(204, 4, sng 15), emb!(208, 9), emb!(240, 9), nz_a!(260, 4, sng 6), nz_a!(264, 4, sng 16),
        ]),
        lf!("animParamsDef_t", 108, 27, [XString(0), nz_a!(104, 4, sng 6)]),
        lf!("expressionRpn", 12, 5, [emb!(4, 10)]),
        lf!("MenuRow", 24, 18, [nz_a!(0, 4, arr 2, v!(17, 28, 4, s)), nz_a!(4, 1, raw 1, Num(32)), nz_a!(8, 1, raw 1, Num(32))]),
        lf!("MenuCell", 12, 19, [nz_a!(8, 1, raw 1, v!(19, 4, 4, s))]),
        lf!("windowDef_t", 164, 0, [XString(0), XString(52), al!(160, 22)]),
        lf!("GenericEventHandler", 12, 1, [XString(0), nz_a!(4, 4, sng 7), nz_a!(8, 4, sng 6)]),
        lf!("GenericEventScript", 44, 2, [nz_a!(0, 4, sng 8), emb!(4, 9), XString(28), nz_a!(40, 4, sng 7)]),
        lf!("ScriptCondition", 16, 3, [nz_a!(12, 4, sng 8)]),
        lf!("ExpressionStatement", 16, 4, [XString(0), nz_ra!(12, 4, arr 0, v!(4, 8, 4, s))]),
        lf!("expressionRpnDataUnion", 8, 6, [Chain(&[(Some(Bin(BinOp::Eq, &v!(5, 0, 4, s), &Num(0))), &[ emb!(0, 11), ])])]),
        lf!("Operand", 8, 7, [emb!(4, 12)]),
        lf!("operandInternalDataUnion", 4, 8, [Chain(&[(Some(Bin(BinOp::Eq, &v!(7, 0, 4, s), &Num(2))), &[ XString(0), ])])]),
        lf!("ItemKeyHandler", 12, 9, [nz_a!(4, 4, sng 7), nz_a!(8, 4, sng 13)]),
        lf!("itemDefData_t", 4, 11, [
            Chain(&[(Some(Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(1)), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(3))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(4))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(5))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(7))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(8))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(9))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(10))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(11))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(12))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(13))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(14))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(15))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(16))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(18))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(20))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(22)))), &[
                nz_a!(0, 4, sng 17),
                ]), (Some(Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(2))), &[
                nz_a!(0, 4, sng 18),
                ]), (Some(Bin(BinOp::LogicOr, &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(19)), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(21)))), &[
                nz_a!(0, 4, sng 19),
                ]), (Some(Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(6))), &[
                nz_a!(0, 4, sng 20),
            ])]),
        ]),
        lf!("rectData_s", 64, 25, [emb!(0, 9), emb!(16, 9), emb!(32, 9), emb!(48, 9)]),
        lf!("UIAnimInfo", 236, 26, [nz_a!(4, Num(4), parr!(4, true, 1, true, v!(26, 0, 4, s)))]),
        lf!("textDef_s", 140, 12, [XString(128), nz_a!(132, 4, sng 21), emb!(136, 22)]),
        lf!("imageDef_s", 16, 23, [emb!(0, 9)]),
        lf!("focusItemDef_s", 24, 15, [XString(0), XString(4), XString(8), XString(12), nz_a!(16, 4, sng 13), emb!(20, 23)]),
        lf!("ownerDrawDef_s", 16, 24, [emb!(0, 9)]),
        lf!("textExp_s", 16, 13, [emb!(0, 9)]),
        lf!("textDefData_t", 4, 14, [
            Chain(&[(Some(Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(3)), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(4))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(5))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(7))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(8))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(9))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(10))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(11))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(12))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(13))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(14))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(16))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(20))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(21))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(22))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(30)))), &[
                nz_a!(0, 4, sng 19),
                ]), (Some(Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(15))), &[
                nz_a!(0, 4, raw 8, Num(1)),
            ])]),
        ]),
        lf!("focusDefData_t", 4, 16, [
            Chain(&[(Some(Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(4))), &[
                nz_a!(0, 4, sng 24),
                ]), (Some(Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(10))), &[
                nz_a!(0, 4, sng 25),
                ]), (Some(Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(22))), &[
                nz_a!(0, 4, sng 26),
                ]), (Some(Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(5)), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(7))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(8))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(9))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(12))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(13))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(14))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(16))), &Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(30)))), &[
                nz_a!(0, 4, raw 36, Num(1)),
                ]), (Some(Bin(BinOp::Eq, &v!(10, 164, 4, s), &Num(11))), &[
                nz_a!(0, 4, sng 27),
            ])]),
        ]),
        lf!("listBoxDef_s", 668, 17, [al!(640, 22), al!(644, 22), al!(648, 22), nz_a!(656, 4, arr 1, v!(17, 660, 4, s))]),
        lf!("multiDef_s", 396, 20, [xsa!(0, false, false, Num(32)), xsa!(128, false, false, Num(32))]),
        lf!("profileMultiDef_s", 396, 21, [xsa!(0, false, false, Num(32)), xsa!(128, false, false, Num(32))]),
        lf!("enumDvarDef_s", 4, 22, [XString(0)]),
        lf!("menuDef_t", 400, 28, [
            Push(5), emb!(0, 5), XString(164), nz_a!(268, 4, sng 6), nz_a!(272, 4, sng 13), emb!(276, 9),
            XString(312), XString(316), emb!(360, 9), emb!(376, 9),
            nz_a!(392, Num(4), parr!(392, true, 0, true, v!(28, 176, 4, s))),
            Pop,
        ]),
    ], arrays: [(12, 2), (24, 3), (12, 4)], ptrs: [pf!(load 0, 272, false, 8), pf!(load 1, 108, false, 4)]),
        t6_asset!("MenuList", root: 0, align: 4, vars: 1, loads: [
        lf!("MenuList", 12, 0, [Push(5), XString(0), nz_a!(8, Num(4), parr!(8, true, 0, true, v!(0, 4, 4, s))), Pop]),
    ], ptrs: [pf!(asset 25, 400, false, 8)]),
        t6_asset!("PhysConstraints", root: 1, align: 4, vars: 2, loads: [
        lf!("PhysConstraint", 168, 0, [XString(20), XString(36), al!(140, 22)]),
        lf!("PhysConstraints", 2696, 1, [Push(5), XString(0), arr!(8, false, 0, false, Num(16)), Pop]),
    ], arrays: [(168, 0)]),
        t6_asset!("PhysPreset", root: 0, align: 4, vars: 1, loads: [
            lf!("PhysPreset", 84, 0, [Push(5), XString(0), XString(28), Pop]),
        ]),
        t6_asset!("Qdb", root: 0, align: 4, vars: 1, loads: [
            lf!("Qdb", 12, 0, [Push(5), XString(0), nz_a!(8, 32, raw 1, Bin(BinOp::Add, &v!(0, 4, 4, s), &Num(1))), Pop]),
        ]),
        t6_asset!("RawFile", root: 0, align: 4, vars: 1, loads: [
            lf!("RawFile", 12, 0, [Push(5), XString(0), nz_a!(8, 16, raw 1, Bin(BinOp::Add, &v!(0, 4, 4, s), &Num(1))), Pop]),
        ]),
        t6_asset!("ScriptParseTree", root: 0, align: 4, vars: 1, loads: [
            lf!("ScriptParseTree", 12, 0, [Push(5), XString(0), nz_a!(8, 32, raw 1, Bin(BinOp::Add, &v!(0, 4, 4, s), &Num(1))), Pop]),
        ]),
        t6_asset!("SkinnedVertsDef", root: 0, align: 4, vars: 1, loads: [
            lf!("SkinnedVertsDef", 8, 0, [Push(5), XString(0), Pop]),
        ]),
        t6_asset!("Slug", root: 0, align: 4, vars: 1, loads: [
            lf!("Slug", 12, 0, [Push(5), XString(0), nz_a!(8, 32, raw 1, Bin(BinOp::Add, &v!(0, 4, 4, s), &Num(1))), Pop]),
        ]),
        t6_asset!("SndBank", root: 5, align: 4, vars: 6, loads: [
        lf!("SndAliasList", 20, 0, [XString(0), nz_ra!(8, 4, arr 1, v!(0, 12, 4, s))]),
        lf!("SndAlias", 96, 1, [XString(0), XString(8), XString(12), XString(20)]),
        lf!("SndDuck", 76, 2, [nz_a!(64, 16, raw 4, Num(32)), nz_a!(68, 16, raw 4, Num(32))]),
        lf!("SndRuntimeAssetBank", 2338, 3, [XString(0), XString(4)]),
        lf!("SndLoadedAssets", 28, 4, [
            XString(0), XString(4),
            nz_a!(16, 4, raw 20, v!(4, 12, 4, u)),
            nz_a!(24, 2048, raw 1, v!(4, 20, 4, u)),
        ]),
        lf!("SndBank", 4756, 5, [
            Push(5), XString(0), nz_a!(8, 4, arr 0, v!(5, 4, 4, u)), nz_a!(12, 4, raw 4, v!(5, 4, 4, u)),
            nz_a!(20, 4, raw 100, v!(5, 16, 4, u)),
            nz_a!(28, 4, arr 2, v!(5, 24, 4, u)), emb!(32, 3), emb!(2370, 3), emb!(4708, 4),
            nz_a!(4740, 4, raw 8, v!(5, 4736, 4, u)),
            Pop,
        ]),
    ], arrays: [(20, 0), (96, 1), (76, 2)]),
        t6_asset!("SndDriverGlobals", root: 0, align: 4, vars: 1, loads: [
            lf!("SndDriverGlobals", 68, 0, [
                Push(5), XString(0), nz_a!(8, 4, raw 80, v!(0, 4, 4, u)),
                nz_a!(16, 4, raw 100, v!(0, 12, 4, u)),
                nz_a!(24, 4, raw 60, v!(0, 20, 4, u)),
                nz_a!(32, 4, raw 36, v!(0, 28, 4, u)),
                nz_a!(40, 4, raw 36, v!(0, 36, 4, u)),
                nz_a!(48, 4, raw 240, v!(0, 44, 4, u)),
                nz_a!(56, 4, raw 60, v!(0, 52, 4, u)),
                nz_a!(64, 4, raw 100, v!(0, 60, 4, u)),
                Pop,
            ]),
        ]),
        t6_asset!("SndPatch", root: 0, align: 4, vars: 1, loads: [
            lf!("SndPatch", 12, 0, [Push(5), XString(0), nz_a!(8, 4, raw 4, v!(0, 4, 4, u)), Pop]),
        ]),
        t6_asset!("StringTable", root: 1, align: 4, vars: 2, loads: [
        lf!("StringTableCell", 8, 0, [XString(0)]),
        lf!("StringTable", 20, 1, [
            Push(5), XString(0),
            nz_a!(12, 4, arr 0, Bin(BinOp::Mul, &v!(1, 4, 4, s), &v!(1, 8, 4, s))),
            nz_a!(16, 2, raw 2, Bin(BinOp::Mul, &v!(1, 4, 4, s), &v!(1, 8, 4, s))),
            Pop,
        ]),
    ], arrays: [(8, 0)]),
        t6_asset!("TracerDef", root: 0, align: 4, vars: 1, loads: [
            lf!("TracerDef", 128, 0, [Push(5), XString(0), al!(8, 22), Pop]),
        ]),
        t6_asset!("VehicleDef", root: 4, align: 4, vars: 5, loads: [
        lf!("VehicleDriveBySound", 12, 1, [XString(4)]),
        lf!("VehicleEngineSound", 28, 3, [XString(0)]),
        lf!("VehicleParameter", 252, 0, [XString(116)]),
        lf!("VehicleEngine", 456, 2, [arr!(48, false, 1, false, Num(5)), arr!(188, false, 1, false, Num(5))]),
        lf!("VehicleDef", 2604, 4, [
            Push(5), XString(0), XString(364), xsa!(412, false, false, Num(4)), xsa!(664, false, false, Num(2)),
            xsa!(680, false, false, Num(3)), XString(700), XString(712), parr!(748, false, 0, false, Num(4)),
            parr!(772, false, 0, false, Num(4)), al!(804, 46), al!(808, 46), al!(812, 46), al!(816, 46),
            al!(824, 10), parr!(832, false, 1, false, Num(32)), al!(960, 10), XString(968),
            parr!(972, false, 1, false, Num(4)), al!(996, 10), al!(1004, 10), XString(1024), XString(1028),
            XString(1044), XString(1104), al!(1108, 22), XString(1112), XString(1120), XString(1128),
            XString(1136), XString(1144), XString(1152), XString(1160), XString(1168), XString(1176),
            XString(1184), XString(1192), emb!(1340, 2), arr!(1600, false, 0, false, Num(40)), emb!(2088, 3),
            XString(2576), Pop,
        ]),
    ], arrays: [(12, 0), (28, 1)], ptrs: [pf!(asset 46, 248, false, 4), pf!(asset 10, 76, false, 4)]),
        t6_asset!("WeaponAttachment", root: 0, align: 4, vars: 1, loads: [
            lf!("WeaponAttachment", 284, 0, [Push(5), XString(0), XString(4), Pop]),
        ]),
        t6_asset!("WeaponAttachmentUnique", root: 0, align: 4, vars: 1, loads: [
            lf!("WeaponAttachmentUnique", 424, 0, [
                Push(5), XString(0), XString(20), XString(28), nz_ra!(36, 2, raw 2, Num(32)), al!(40, 46), al!(44, 46),
                al!(48, 46), al!(52, 46), al!(56, 46), XString(60), XString(64), al!(164, 42), al!(196, 22),
                al!(200, 22),
                nz_ra!(232, Num(4), xsa!(232, true, true, Num(88))),
                nz_ra!(248, 4, raw 4, Num(21)), XString(256), XString(260), XString(264), XString(268), XString(272),
                XString(276), XString(280), XString(284), XString(288), XString(292), XString(296), XString(300),
                XString(304), XString(308), al!(316, 10), al!(320, 10), al!(324, 38), al!(328, 38), Pop,
            ]),
        ]),
        t6_asset!("WeaponCamo", root: 3, align: 4, vars: 4, loads: [
        lf!("WeaponCamoSet", 20, 0, [al!(0, 14), al!(4, 14)]),
        lf!("WeaponCamoMaterialSet", 8, 1, [nz_a!(4, 4, arr 2, v!(1, 0, 4, u))]),
        lf!("WeaponCamoMaterial", 44, 2, [
            nz_a!(4, Num(4), parr!(4, true, 0, true, v!(2, 2, 2, u))),
            nz_a!(8, Num(4), parr!(8, true, 0, true, v!(2, 2, 2, u))),
        ]),
        lf!("WeaponCamo", 28, 3, [
            Push(5), XString(0), al!(4, 14), al!(8, 14), nz_a!(12, 4, arr 0, v!(3, 16, 4, u)),
            nz_a!(20, 4, arr 1, v!(3, 24, 4, u)), Pop,
        ]),
    ], arrays: [(20, 0), (8, 1), (44, 2)], ptrs: [pf!(asset 22, 112, false, 4)]),
        t6_asset!("WeaponVariantDef", root: 2, align: 4, vars: 3, loads: [
        lf!("WeaponDef", 2448, 0, [
            XString(0),
            nz_ra!(4, Num(4), parr!(4, true, 0, true, Num(16))),
            al!(8, 46), XString(12), nz_ra!(16, 2, raw 2, Num(20)), nz_ra!(20, 2, raw 2, Num(20)), XString(64),
            al!(108, 10), al!(112, 10), al!(116, 10), XString(148), XString(152), XString(156), XString(160),
            XString(164), XString(168), XString(172), XString(176), XString(180), XString(184), XString(188),
            XString(192), XString(196), XString(200), XString(204), XString(208), XString(212), XString(216),
            XString(220), XString(224), XString(228), XString(232), XString(236), XString(240), XString(244),
            XString(248), XString(252), XString(256), XString(260), XString(264), XString(268), XString(272),
            XString(276), XString(280), XString(284), XString(288), XString(292), XString(296), XString(300),
            XString(304), XString(308), XString(312), XString(316), XString(320), XString(324), XString(328),
            XString(332), XString(336), XString(340), XString(344), XString(348), XString(352), XString(356),
            XString(360), XString(364), XString(368), XString(372), XString(376), XString(380), XString(384),
            XString(388), XString(392), XString(396), XString(400), XString(404), XString(408), XString(412),
            XString(416), XString(420), XString(424), XString(428), XString(432),
            nz_ra!(436, Num(4), xsa!(436, true, true, Num(32))),
            XString(440), XString(444), XString(448), al!(464, 10), al!(468, 10), al!(472, 10), al!(476, 10),
            al!(528, 22), al!(532, 22),
            nz_ra!(916, Num(4), parr!(916, true, 0, true, Num(16))),
            al!(920, 46), al!(924, 46), al!(928, 46), al!(932, 46), al!(936, 22), al!(940, 22), al!(956, 22),
            XString(980), XString(1100), XString(1104), XString(1108), XString(1112), XString(1116), XString(1120),
            XString(1388), al!(1632, 22), al!(948, 22), XString(1652), XString(1656), al!(1768, 46), al!(1776, 10),
            al!(1784, 10), al!(1792, 10), al!(1800, 10), al!(1808, 10), al!(1816, 10), XString(1820),
            XString(1824), XString(1828), XString(1832), nz_ra!(1880, 4, raw 4, Num(32)),
            nz_ra!(1884, 4, raw 4, Num(32)), al!(1888, 10), al!(1916, 10), XString(1920), XString(2124),
            nz_ra!(2132, 4, raw 8, v!(0, 2148, 4, s)),
            nz_ra!(2140, 4, raw 8, v!(0, 2148, 4, s)),
            XString(2128),
            nz_ra!(2136, 4, raw 8, v!(0, 2152, 4, s)),
            nz_ra!(2144, 4, raw 8, v!(0, 2152, 4, s)),
            XString(2236), XString(2240), XString(2284), nz_ra!(2300, 4, raw 4, Num(21)), XString(2304),
            XString(2308), XString(2312), XString(2316), al!(2320, 38), al!(2324, 38), XString(2356),
            XString(2360), nz_ra!(2364, 4, sng 1), nz_ra!(2368, 4, sng 1), al!(2372, 10), al!(2376, 10),
            al!(2404, 10), al!(2408, 10), al!(2412, 10), XString(2416), al!(2420, 42),
        ]),
        lf!("FlameTable", 484, 1, [
            XString(432), al!(436, 22), al!(440, 22), al!(444, 22), al!(448, 22), al!(452, 22), al!(456, 22),
            al!(460, 22), al!(464, 22), XString(468), XString(472), XString(476), XString(480),
        ]),
        lf!("WeaponVariantDef", 716, 2, [
            Push(5), XString(0), nz_ra!(8, 4, sng 0), XString(12), XString(16), XString(20),
            nz_ra!(24, Num(4), parr!(24, true, 1, true, Num(63))),
            nz_ra!(28, Num(4), parr!(28, true, 2, true, Num(95))),
            nz_ra!(32, Num(4), xsa!(32, true, true, Num(88))),
            nz_ra!(36, 2, raw 2, Num(32)),
            nz_ra!(40, Num(4), parr!(40, true, 0, true, Num(8))),
            nz_ra!(44, Num(4), parr!(44, true, 0, true, Num(8))),
            nz_ra!(48, Num(4), xsa!(48, true, true, Num(8))),
            nz_ra!(52, Num(4), xsa!(52, true, true, Num(8))),
            XString(508), XString(512), XString(520), al!(596, 22), al!(600, 22), al!(604, 22), Pop,
        ]),
    ], ptrs: [pf!(asset 46, 248, true, 4), pf!(asset 40, 284, true, 4), pf!(asset 41, 424, true, 4)]),
        t6_asset!("XAnimParts", root: 16, align: 4, vars: 17, loads: [
        lf!("XAnimNotifyInfo", 8, 0, []),
        lf!("XAnimDeltaPart", 12, 1, [nz_a!(0, 4, sng 2), nz_a!(4, 4, sng 3), nz_a!(8, 4, sng 4)]),
        lf!("XAnimPartTrans", 36, StartLoad::Partial(4), 2, [emb!(4, 5, true)]),
        lf!("XAnimDeltaPartQuat2", 12, StartLoad::Partial(4), 8, [emb!(4, 9, true)]),
        lf!("XAnimDeltaPartQuat", 12, StartLoad::Partial(4), 12, [emb!(4, 12, true)]),
        lf!("XAnimPartTransData", 32, StartLoad::None, 3, [
            Chain(&[(Some(Bin(BinOp::Gt, &v!(2, 0, 2, u), &Num(0))), &[
                emb!(0, 6, true),
                ]), (None, &[
                raw!(0, false, 12, Num(1)),
            ])]),
        ]),
        lf!("XAnimPartTransFrames", 32, StartLoad::Partial(28), 4, [emb!(28, 7, true), emb!(24, 8)]),
        lf!("XAnimDynamicIndicesTrans", 2, StartLoad::None, 5, [
            Chain(&[(Some(Bin(BinOp::Lt, &v!(6, 14, 2, u), &Num(256))), &[
                raw!(0, false, 1, Bin(BinOp::Add, &v!(2, 0, 2, u), &Num(1))),
                ]), (None, &[
                raw!(0, false, 2, Bin(BinOp::Add, &v!(2, 0, 2, u), &Num(1))),
            ])]),
        ]),
        lf!("XAnimDynamicFrames", 4, 7, [
            Chain(&[(Some(v!(2, 2, 1, u)), &[
                nz_a!(0, 1, raw 3, Bin(BinOp::Add, &v!(2, 0, 2, u), &Num(1))),
                ]), (None, &[
                nz_a!(0, 4, raw 6, Bin(BinOp::Add, &v!(2, 0, 2, u), &Num(1))),
            ])]),
        ]),
        lf!("XAnimDeltaPartQuatData2", 8, StartLoad::None, 9, [
            Chain(&[(Some(Bin(BinOp::Gt, &v!(8, 0, 2, u), &Num(0))), &[
                emb!(0, 10, true),
                ]), (None, &[
                raw!(0, false, 4, Num(1)),
            ])]),
        ]),
        lf!("XAnimDeltaPartQuatDataFrames2", 8, StartLoad::Partial(4), 10, [
        emb!(4, 11, true), nz_a!(0, 4, raw 4, Bin(BinOp::Add, &v!(8, 0, 2, u), &Num(1)))
        ]),
        lf!("XAnimDynamicIndicesQuat2", 2, StartLoad::None, 11, [
            Chain(&[(Some(Bin(BinOp::Lt, &v!(6, 14, 2, u), &Num(256))), &[
                raw!(0, false, 1, Bin(BinOp::Add, &v!(8, 0, 2, u), &Num(1))),
                ]), (None, &[
                raw!(0, false, 2, Bin(BinOp::Add, &v!(8, 0, 2, u), &Num(1))),
            ])]),
        ]),
        lf!("XAnimDeltaPartQuatData", 8, StartLoad::None, 13, [
            Chain(&[(Some(Bin(BinOp::Gt, &v!(12, 0, 2, u), &Num(0))), &[
                emb!(0, 13, true),
                ]), (None, &[
                raw!(0, false, 8, Num(1)),
            ])]),
        ]),
        lf!("XAnimDeltaPartQuatDataFrames", 8, StartLoad::Partial(4), 14, [
        emb!(4, 14, true), nz_a!(0, 4, raw 8, Bin(BinOp::Add, &v!(12, 0, 2, u), &Num(1)))
        ]),
        lf!("XAnimDynamicIndicesQuat", 2, StartLoad::None, 15, [
            Chain(&[(Some(Bin(BinOp::Lt, &v!(6, 14, 2, u), &Num(256))), &[
                raw!(0, false, 1, Bin(BinOp::Add, &v!(12, 0, 2, u), &Num(1))),
                ]), (None, &[
                raw!(0, false, 2, Bin(BinOp::Add, &v!(12, 0, 2, u), &Num(1))),
            ])]),
        ]),
        lf!("XAnimIndices", 4, 16, [
            Chain(&[(Some(Bin(BinOp::Lt, &v!(6, 14, 2, u), &Num(256))), &[
                nz_a!(0, 1, raw 1, v!(6, 44, 4, u)),
                ]), (None, &[
                nz_a!(0, 2, raw 2, v!(6, 44, 4, u)),
            ])]),
        ]),
        lf!("XAnimParts", 104, 6, [
            Push(5), XString(0),
            nz_a!(64, 2, raw 2, Var { var: 6, steps: &[(24, false)], indices: &[(Num(9), 1)], size: 1, kind: ScalarKind::Unsigned }),
            nz_a!(96, 4, arr 0, v!(6, 34, 1, u)), nz_a!(100, 4, sng 1), nz_a!(68, 1, raw 1, v!(6, 4, 2, u)),
            nz_a!(72, 2, raw 2, v!(6, 6, 2, u)), nz_a!(76, 4, raw 4, v!(6, 8, 2, u)),
            nz_a!(80, 2, raw 2, v!(6, 40, 4, u)), nz_a!(84, 1, raw 1, v!(6, 10, 2, u)),
            nz_a!(88, 4, raw 4, v!(6, 12, 2, u)), emb!(92, 15), Pop,
        ]),
    ], arrays: [(8, 0)]),
        t6_asset!("XGlobals", root: 2, align: 4, vars: 3, loads: [
        lf!("gump_info_t", 8, 0, [XString(0)]),
        lf!("overlay_info_t", 8, 1, [XString(0)]),
        lf!("XGlobals", 564, 2, [
            Push(5), XString(0),
            If(Bin(BinOp::LogicAnd, &Bin(BinOp::Ge, &v!(2, 40, 4, s), &Num(0)), &Bin(BinOp::Le, &v!(2, 40, 4, s), &Num(32))), &[
                arr!(44, false, 0, false, v!(2, 40, 4, s)),
            ]),
            If(Bin(BinOp::LogicAnd, &Bin(BinOp::Ge, &v!(2, 304, 4, s), &Num(0)), &Bin(BinOp::Le, &v!(2, 304, 4, s), &Num(32))), &[
                arr!(308, false, 1, false, v!(2, 304, 4, s)),
            ]),
            Pop,
        ]),
    ], arrays: [(8, 0), (8, 1)]),
        t6_asset!("XModel", root: 10, align: 4, vars: 11, loads: [
        lf!("XSurface", 80, 0, [
            emb!(16, 6),
            If(Bin(BinOp::Eq, &Bin(BinOp::And, &v!(0, 2, 2, u), &Num(1)), &Num(0)), &[
                nz_ra!(32, 16, raw 32, v!(0, 4, 2, u)),
            ]),
            nz_ra!(40, 4, arr 1, v!(0, 1, 1, u)),
            nz_ra!(12, 16, raw 6, v!(0, 6, 2, u)),
        ]),
        lf!("XRigidVertList", 12, 2, [nz_ra!(8, 4, sng 7)]),
        lf!("XModelCollSurf_s", 44, 4, [nz_a!(0, 4, raw 48, v!(4, 4, 4, s))]),
        lf!("Collmap", 4, 5, [nz_a!(0, 4, sng 8)]),
        lf!("PhysGeomInfo", 68, 7, [nz_ra!(0, 16, sng 9)]),
        lf!("cbrushside_t", 12, 9, [nz_ra!(0, 4, raw 20, Num(1))]),
        lf!("XSurfaceVertexInfo", 16, 1, [
            nz_ra!(8, 2, raw 2, Bin(BinOp::Add, &Bin(BinOp::Add, &Bin(BinOp::Add, &Var { var: 1, steps: &[(0, false)], indices: &[(Num(0), 2)], size: 2, kind: ScalarKind::Signed }, &Bin(BinOp::Mul, &Num(3), &Var { var: 1, steps: &[(0, false)], indices: &[(Num(1), 2)], size: 2, kind: ScalarKind::Signed })), &Bin(BinOp::Mul, &Num(5), &Var { var: 1, steps: &[(0, false)], indices: &[(Num(2), 2)], size: 2, kind: ScalarKind::Signed })), &Bin(BinOp::Mul, &Num(7), &Var { var: 1, steps: &[(0, false)], indices: &[(Num(3), 2)], size: 2, kind: ScalarKind::Signed }))),
            nz_ra!(12, 4, raw 4, Bin(BinOp::Add, &Bin(BinOp::Add, &Bin(BinOp::Add, &Var { var: 1, steps: &[(0, false)], indices: &[(Num(0), 2)], size: 2, kind: ScalarKind::Signed }, &Var { var: 1, steps: &[(0, false)], indices: &[(Num(1), 2)], size: 2, kind: ScalarKind::Signed }), &Var { var: 1, steps: &[(0, false)], indices: &[(Num(2), 2)], size: 2, kind: ScalarKind::Signed }), &Var { var: 1, steps: &[(0, false)], indices: &[(Num(3), 2)], size: 2, kind: ScalarKind::Signed })),
        ]),
        lf!("XSurfaceCollisionTree", 40, 3, [nz_a!(28, 16, raw 16, v!(3, 24, 4, u)), nz_a!(36, 2, raw 2, v!(3, 32, 4, u))]),
        lf!("PhysGeomList", 12, 6, [nz_a!(4, 16, arr 4, v!(6, 0, 4, u))]),
        lf!("BrushWrapper", 96, 8, [
            nz_a!(32, 4, arr 5, v!(8, 28, 4, u)),
            nz_ra!(88, 4, raw 12, v!(8, 84, 4, u)),
            nz_ra!(92, 4, raw 20, v!(8, 28, 4, u)),
        ]),
        lf!("XModel", 248, 10, [
            Push(5), XString(0), nz_ra!(8, 2, raw 2, v!(10, 4, 1, u)),
            nz_ra!(12, 1, raw 1, Bin(BinOp::Sub, &v!(10, 4, 1, u), &v!(10, 5, 1, u))),
            nz_ra!(16, 2, raw 8, Bin(BinOp::Sub, &v!(10, 4, 1, u), &v!(10, 5, 1, u))),
            nz_ra!(20, 4, raw 4, Bin(BinOp::Mul, &Bin(BinOp::Sub, &v!(10, 4, 1, u), &v!(10, 5, 1, u)), &Num(4))),
            nz_ra!(24, 1, raw 1, v!(10, 4, 1, u)),
            nz_ra!(28, 4, raw 32, v!(10, 4, 1, u)),
            nz_a!(32, 16, arr 0, v!(10, 6, 1, u)),
            nz_a!(36, Num(4), parr!(36, true, 0, true, v!(10, 6, 1, u))),
            nz_a!(152, 4, arr 2, v!(10, 156, 4, s)),
            nz_a!(164, 4, raw 44, v!(10, 4, 1, u)),
            nz_a!(200, 4, raw 4, v!(10, 6, 1, u)),
            al!(216, 28),
            nz_a!(224, 4, arr 3, v!(10, 220, 1, u)),
            al!(228, 27), Pop,
        ]),
    ], arrays: [(80, 0), (12, 1), (44, 2), (4, 3), (68, 4), (12, 5)], ptrs: [pf!(asset 22, 112, false, 4)]),
        t6_asset!("ZBarrierDef", root: 1, align: 4, vars: 2, loads: [
        lf!("ZBarrierBoard", 80, 0, [al!(0, 46), al!(4, 46), al!(8, 46), XString(12), XString(16), al!(20, 10), al!(24, 10)]),
        lf!("ZBarrierDef", 560, 1, [Push(5), XString(0), arr!(80, false, 0, false, Num(6)), Pop]),
    ], arrays: [(80, 0)]),
    ],
};
