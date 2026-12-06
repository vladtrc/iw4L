use super::{ArrayFn, AssetSchema, BinOp, Eval::*, LoadFn, Op::*, PtrArrayFn, ScalarKind, Schema, StartLoad};
pub(super) static SCHEMA: Schema = Schema { assets: &[
    AssetSchema {
        name: "AddonMapEnts",
        root: 9, root_in_temp: true, root_align: Num(4), var_count: 10,
        loads: &[
            LoadFn { name: "ClipMaterial", size: 12, start: StartLoad::Full, var: 2, body: &[
                XString(0),
            ] },
            LoadFn { name: "cbrushside_t", size: 12, start: StartLoad::Full, var: 3, body: &[
                IfNonZero(0, &[
                    Reuse { off: 0, temp: false, body: &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 20, count: Num(1) },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "cLeafBrushNode_s", size: 20, start: StartLoad::Full, var: 4, body: &[
                Embedded { off: 8, load: 7, start: false },
            ] },
            LoadFn { name: "cbrush_t", size: 96, start: StartLoad::Full, var: 7, body: &[
                IfNonZero(32, &[
                    Reuse { off: 32, temp: false, body: &[
                        Alloc { off: 32, align: Num(4), temp: false, body: &[
                            Single { off: 32, load: 1 },
                        ] },
                    ] },
                ]),
                IfNonZero(88, &[
                    Reuse { off: 88, temp: false, body: &[
                        Alloc { off: 88, align: Num(4), temp: false, body: &[
                            Raw { off: 88, deref: true, elem: 12, count: Num(1) },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "cmodel_t2", size: 76, start: StartLoad::Full, var: 8, body: &[
                IfNonZero(28, &[
                    Reuse { off: 28, temp: false, body: &[
                        Alloc { off: 28, align: Num(4), temp: false, body: &[
                            Single { off: 28, load: 6 },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "MapTriggers", size: 24, start: StartLoad::Full, var: 0, body: &[
                IfNonZero(4, &[
                    Reuse { off: 4, temp: false, body: &[
                        Alloc { off: 4, align: Num(4), temp: false, body: &[
                            Raw { off: 4, deref: true, elem: 8, count: Var { var: 0, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(12, &[
                    Reuse { off: 12, temp: false, body: &[
                        Alloc { off: 12, align: Num(4), temp: false, body: &[
                            Raw { off: 12, deref: true, elem: 32, count: Var { var: 0, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(20, &[
                    Reuse { off: 20, temp: false, body: &[
                        Alloc { off: 20, align: Num(4), temp: false, body: &[
                            Raw { off: 20, deref: true, elem: 20, count: Var { var: 0, steps: &[(16, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "ClipInfo", size: 72, start: StartLoad::Full, var: 1, body: &[
                IfNonZero(4, &[
                    Reuse { off: 4, temp: false, body: &[
                        Alloc { off: 4, align: Num(4), temp: false, body: &[
                            Raw { off: 4, deref: true, elem: 20, count: Var { var: 1, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ] },
                ]),
                IfNonZero(12, &[
                    Reuse { off: 12, temp: false, body: &[
                        Alloc { off: 12, align: Num(4), temp: false, body: &[
                            Array { off: 12, deref: true, func: 0, start: true, count: Var { var: 1, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(20, &[
                    Reuse { off: 20, temp: false, body: &[
                        Alloc { off: 20, align: Num(4), temp: false, body: &[
                            Array { off: 20, deref: true, func: 1, start: true, count: Var { var: 1, steps: &[(16, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(28, &[
                    Reuse { off: 28, temp: false, body: &[
                        Alloc { off: 28, align: Num(4), temp: false, body: &[
                            Array { off: 28, deref: true, func: 2, start: true, count: Var { var: 1, steps: &[(24, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(36, &[
                    Reuse { off: 36, temp: false, body: &[
                        Alloc { off: 36, align: Num(2), temp: false, body: &[
                            Raw { off: 36, deref: true, elem: 2, count: Var { var: 1, steps: &[(32, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(44, &[
                    Alloc { off: 44, align: Num(4), temp: false, body: &[
                        Raw { off: 44, deref: true, elem: 12, count: Var { var: 1, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(52, &[
                    Alloc { off: 52, align: Num(2), temp: false, body: &[
                        Raw { off: 52, deref: true, elem: 2, count: Var { var: 1, steps: &[(48, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(60, &[
                    Reuse { off: 60, temp: false, body: &[
                        Alloc { off: 60, align: Num(128), temp: false, body: &[
                            Array { off: 60, deref: true, func: 3, start: true, count: Var { var: 1, steps: &[(56, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(64, &[
                    Reuse { off: 64, temp: false, body: &[
                        Alloc { off: 64, align: Num(128), temp: false, body: &[
                            Raw { off: 64, deref: true, elem: 24, count: Var { var: 1, steps: &[(56, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(68, &[
                    Reuse { off: 68, temp: false, body: &[
                        Alloc { off: 68, align: Num(4), temp: false, body: &[
                            Raw { off: 68, deref: true, elem: 4, count: Var { var: 1, steps: &[(56, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "cLeafBrushNodeData_t", size: 12, start: StartLoad::Full, var: 5, body: &[
                Chain(&[(Some(Bin(BinOp::Gt, &Var { var: 4, steps: &[(2, false)], indices: &[], size: 2, kind: ScalarKind::Signed }, &Num(0))), &[
                    Embedded { off: 0, load: 8, start: false },
                ])]),
            ] },
            LoadFn { name: "cLeafBrushNodeLeaf_t", size: 4, start: StartLoad::Full, var: 6, body: &[
                IfNonZero(0, &[
                    Reuse { off: 0, temp: false, body: &[
                        Alloc { off: 0, align: Num(2), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 2, count: Var { var: 4, steps: &[(2, false)], indices: &[], size: 2, kind: ScalarKind::Signed } },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "AddonMapEnts", size: 52, start: StartLoad::Full, var: 9, body: &[
                Push(5),
                XString(0),
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(1), temp: false, body: &[
                        Raw { off: 4, deref: true, elem: 1, count: Var { var: 9, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                Embedded { off: 12, load: 5, start: false },
                IfNonZero(36, &[
                    Reuse { off: 36, temp: false, body: &[
                        Alloc { off: 36, align: Num(4), temp: false, body: &[
                            Single { off: 36, load: 6 },
                        ] },
                    ] },
                ]),
                IfNonZero(44, &[
                    Alloc { off: 44, align: Num(4), temp: false, body: &[
                        Array { off: 44, deref: true, func: 4, start: true, count: Var { var: 9, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(48, &[
                    Alloc { off: 48, align: Num(16), temp: false, body: &[
                        Raw { off: 48, deref: true, elem: 64, count: Var { var: 9, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 12, load: 0 },
            ArrayFn { size: 12, load: 1 },
            ArrayFn { size: 20, load: 2 },
            ArrayFn { size: 96, load: 3 },
            ArrayFn { size: 76, load: 4 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "clipMap_t",
        root: 14, root_in_temp: true, root_align: Num(4), var_count: 15,
        loads: &[
            LoadFn { name: "ClipMaterial", size: 12, start: StartLoad::Full, var: 1, body: &[
                XString(0),
            ] },
            LoadFn { name: "cbrushside_t", size: 12, start: StartLoad::Full, var: 2, body: &[
                IfNonZero(0, &[
                    Reuse { off: 0, temp: false, body: &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 20, count: Num(1) },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "cLeafBrushNode_s", size: 20, start: StartLoad::Full, var: 3, body: &[
                Embedded { off: 8, load: 11, start: false },
            ] },
            LoadFn { name: "cbrush_t", size: 96, start: StartLoad::Full, var: 6, body: &[
                IfNonZero(32, &[
                    Reuse { off: 32, temp: false, body: &[
                        Alloc { off: 32, align: Num(4), temp: false, body: &[
                            Single { off: 32, load: 1 },
                        ] },
                    ] },
                ]),
                IfNonZero(88, &[
                    Reuse { off: 88, temp: false, body: &[
                        Alloc { off: 88, align: Num(4), temp: false, body: &[
                            Raw { off: 88, deref: true, elem: 12, count: Num(1) },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "cStaticModel_s", size: 84, start: StartLoad::Full, var: 7, body: &[
                IfNonZero(4, &[
                    AssetLoad { off: 4, asset: 46 },
                ]),
            ] },
            LoadFn { name: "cNode_t", size: 8, start: StartLoad::Full, var: 8, body: &[
                IfNonZero(0, &[
                    Reuse { off: 0, temp: false, body: &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 20, count: Num(1) },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "cmodel_t", size: 76, start: StartLoad::Full, var: 9, body: &[
                Block(0, &[
                    IfNonZero(28, &[
                        Reuse { off: 28, temp: true, body: &[
                            Alloc { off: 28, align: Num(4), temp: true, body: &[
                                Single { off: 28, load: 10 },
                            ] },
                        ] },
                    ]),
                ]),
            ] },
            LoadFn { name: "DynEntityDef", size: 84, start: StartLoad::Full, var: 10, body: &[
                IfNonZero(32, &[
                    AssetLoad { off: 32, asset: 46 },
                ]),
                IfNonZero(36, &[
                    AssetLoad { off: 36, asset: 46 },
                ]),
                IfNonZero(44, &[
                    AssetLoad { off: 44, asset: 10 },
                ]),
                IfNonZero(52, &[
                    Reuse { off: 52, temp: false, body: &[
                        Alloc { off: 52, align: Num(4), temp: false, body: &[
                            Single { off: 52, load: 13 },
                        ] },
                    ] },
                ]),
                IfNonZero(56, &[
                    AssetLoad { off: 56, asset: 28 },
                ]),
            ] },
            LoadFn { name: "XModelPiece", size: 16, start: StartLoad::Full, var: 12, body: &[
                IfNonZero(0, &[
                    AssetLoad { off: 0, asset: 46 },
                ]),
            ] },
            LoadFn { name: "PhysConstraint", size: 168, start: StartLoad::Full, var: 13, body: &[
                XString(20),
                XString(36),
                IfNonZero(140, &[
                    AssetLoad { off: 140, asset: 22 },
                ]),
            ] },
            LoadFn { name: "ClipInfo", size: 72, start: StartLoad::Full, var: 0, body: &[
                IfNonZero(4, &[
                    Reuse { off: 4, temp: false, body: &[
                        Alloc { off: 4, align: Num(4), temp: false, body: &[
                            Raw { off: 4, deref: true, elem: 20, count: Var { var: 0, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ] },
                ]),
                IfNonZero(12, &[
                    Reuse { off: 12, temp: false, body: &[
                        Alloc { off: 12, align: Num(4), temp: false, body: &[
                            Array { off: 12, deref: true, func: 0, start: true, count: Var { var: 0, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(20, &[
                    Reuse { off: 20, temp: false, body: &[
                        Alloc { off: 20, align: Num(4), temp: false, body: &[
                            Array { off: 20, deref: true, func: 1, start: true, count: Var { var: 0, steps: &[(16, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(28, &[
                    Reuse { off: 28, temp: false, body: &[
                        Alloc { off: 28, align: Num(4), temp: false, body: &[
                            Array { off: 28, deref: true, func: 2, start: true, count: Var { var: 0, steps: &[(24, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(36, &[
                    Reuse { off: 36, temp: false, body: &[
                        Alloc { off: 36, align: Num(2), temp: false, body: &[
                            Raw { off: 36, deref: true, elem: 2, count: Var { var: 0, steps: &[(32, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(44, &[
                    Alloc { off: 44, align: Num(4), temp: false, body: &[
                        Raw { off: 44, deref: true, elem: 12, count: Var { var: 0, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(52, &[
                    Alloc { off: 52, align: Num(2), temp: false, body: &[
                        Raw { off: 52, deref: true, elem: 2, count: Var { var: 0, steps: &[(48, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(60, &[
                    Reuse { off: 60, temp: false, body: &[
                        Alloc { off: 60, align: Num(128), temp: false, body: &[
                            Array { off: 60, deref: true, func: 3, start: true, count: Var { var: 0, steps: &[(56, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(64, &[
                    Reuse { off: 64, temp: false, body: &[
                        Alloc { off: 64, align: Num(128), temp: false, body: &[
                            Raw { off: 64, deref: true, elem: 24, count: Var { var: 0, steps: &[(56, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(68, &[
                    Reuse { off: 68, temp: false, body: &[
                        Alloc { off: 68, align: Num(4), temp: false, body: &[
                            Raw { off: 68, deref: true, elem: 4, count: Var { var: 0, steps: &[(56, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "cLeafBrushNodeData_t", size: 12, start: StartLoad::Full, var: 4, body: &[
                Chain(&[(Some(Bin(BinOp::Gt, &Var { var: 3, steps: &[(2, false)], indices: &[], size: 2, kind: ScalarKind::Signed }, &Num(0))), &[
                    Embedded { off: 0, load: 12, start: false },
                ])]),
            ] },
            LoadFn { name: "cLeafBrushNodeLeaf_t", size: 4, start: StartLoad::Full, var: 5, body: &[
                IfNonZero(0, &[
                    Reuse { off: 0, temp: false, body: &[
                        Alloc { off: 0, align: Num(2), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 2, count: Var { var: 3, steps: &[(2, false)], indices: &[], size: 2, kind: ScalarKind::Signed } },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "XModelPieces", size: 12, start: StartLoad::Full, var: 11, body: &[
                XString(0),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Array { off: 8, deref: true, func: 8, start: true, count: Var { var: 11, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "clipMap_t", size: 332, start: StartLoad::Full, var: 14, body: &[
                Push(5),
                XString(0),
                Embedded { off: 8, load: 10, start: false },
                Block(0, &[
                    IfNonZero(80, &[
                        Reuse { off: 80, temp: true, body: &[
                            Alloc { off: 80, align: Num(4), temp: true, body: &[
                                Single { off: 80, load: 10 },
                            ] },
                        ] },
                    ]),
                ]),
                IfNonZero(88, &[
                    Alloc { off: 88, align: Num(4), temp: false, body: &[
                        Array { off: 88, deref: true, func: 4, start: true, count: Var { var: 14, steps: &[(84, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(96, &[
                    Alloc { off: 96, align: Num(4), temp: false, body: &[
                        Array { off: 96, deref: true, func: 5, start: true, count: Var { var: 14, steps: &[(92, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(104, &[
                    Alloc { off: 104, align: Num(4), temp: false, body: &[
                        Raw { off: 104, deref: true, elem: 44, count: Var { var: 14, steps: &[(100, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(112, &[
                    Alloc { off: 112, align: Num(4), temp: false, body: &[
                        Raw { off: 112, deref: true, elem: 12, count: Var { var: 14, steps: &[(108, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(120, &[
                    Alloc { off: 120, align: Num(2), temp: false, body: &[
                        Raw { off: 120, deref: true, elem: 6, count: Var { var: 14, steps: &[(116, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(124, &[
                    Alloc { off: 124, align: Num(1), temp: false, body: &[
                        Raw { off: 124, deref: true, elem: 1, count: Bin(BinOp::Mul, &Bin(BinOp::Div, &Bin(BinOp::Add, &Bin(BinOp::Mul, &Num(3), &Var { var: 14, steps: &[(116, false)], indices: &[], size: 4, kind: ScalarKind::Signed }), &Num(31)), &Num(32)), &Num(4)) },
                    ] },
                ]),
                IfNonZero(132, &[
                    Alloc { off: 132, align: Num(4), temp: false, body: &[
                        Raw { off: 132, deref: true, elem: 16, count: Var { var: 14, steps: &[(128, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(140, &[
                    Alloc { off: 140, align: Num(16), temp: false, body: &[
                        Raw { off: 140, deref: true, elem: 32, count: Var { var: 14, steps: &[(136, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(148, &[
                    Alloc { off: 148, align: Num(4), temp: false, body: &[
                        Array { off: 148, deref: true, func: 6, start: true, count: Var { var: 14, steps: &[(144, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(160, &[
                    Alloc { off: 160, align: Num(1), temp: false, body: &[
                        Raw { off: 160, deref: true, elem: 1, count: Bin(BinOp::Mul, &Var { var: 14, steps: &[(152, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Var { var: 14, steps: &[(156, false)], indices: &[], size: 4, kind: ScalarKind::Signed }) },
                    ] },
                ]),
                IfNonZero(168, &[
                    AssetLoad { off: 168, asset: 21 },
                ]),
                IfNonZero(172, &[
                    Reuse { off: 172, temp: false, body: &[
                        Alloc { off: 172, align: Num(16), temp: false, body: &[
                            Single { off: 172, load: 3 },
                        ] },
                    ] },
                ]),
                Embedded { off: 176, load: 6, start: false },
                IfNonZero(264, &[
                    Alloc { off: 264, align: Num(4), temp: false, body: &[
                        Array { off: 264, deref: true, func: 7, start: true, count: Var { var: 14, steps: &[(254, false)], indices: &[(Num(0), 2)], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(268, &[
                    Alloc { off: 268, align: Num(4), temp: false, body: &[
                        Array { off: 268, deref: true, func: 7, start: true, count: Var { var: 14, steps: &[(254, false)], indices: &[(Num(1), 2)], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Block(1, &[
                    IfNonZero(272, &[
                        Alloc { off: 272, align: Num(4), temp: false, body: &[
                            Raw { off: 272, deref: true, elem: 32, count: Var { var: 14, steps: &[(254, false)], indices: &[(Num(0), 2)], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(276, &[
                        Alloc { off: 276, align: Num(4), temp: false, body: &[
                            Raw { off: 276, deref: true, elem: 32, count: Var { var: 14, steps: &[(254, false)], indices: &[(Num(1), 2)], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(280, &[
                        Alloc { off: 280, align: Num(4), temp: false, body: &[
                            Raw { off: 280, deref: true, elem: 20, count: Var { var: 14, steps: &[(254, false)], indices: &[(Num(0), 2)], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(284, &[
                        Alloc { off: 284, align: Num(4), temp: false, body: &[
                            Raw { off: 284, deref: true, elem: 20, count: Var { var: 14, steps: &[(254, false)], indices: &[(Num(1), 2)], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(288, &[
                        Alloc { off: 288, align: Num(4), temp: false, body: &[
                            Raw { off: 288, deref: true, elem: 8, count: Var { var: 14, steps: &[(254, false)], indices: &[(Num(2), 2)], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(292, &[
                        Alloc { off: 292, align: Num(4), temp: false, body: &[
                            Raw { off: 292, deref: true, elem: 8, count: Var { var: 14, steps: &[(254, false)], indices: &[(Num(3), 2)], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(296, &[
                        Alloc { off: 296, align: Num(4), temp: false, body: &[
                            Raw { off: 296, deref: true, elem: 32, count: Var { var: 14, steps: &[(254, false)], indices: &[(Num(0), 2)], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(300, &[
                        Alloc { off: 300, align: Num(4), temp: false, body: &[
                            Raw { off: 300, deref: true, elem: 32, count: Var { var: 14, steps: &[(254, false)], indices: &[(Num(1), 2)], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(304, &[
                        Alloc { off: 304, align: Num(4), temp: false, body: &[
                            Raw { off: 304, deref: true, elem: 32, count: Var { var: 14, steps: &[(254, false)], indices: &[(Num(2), 2)], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(308, &[
                        Alloc { off: 308, align: Num(4), temp: false, body: &[
                            Raw { off: 308, deref: true, elem: 32, count: Var { var: 14, steps: &[(254, false)], indices: &[(Num(3), 2)], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                IfNonZero(316, &[
                    Alloc { off: 316, align: Num(4), temp: false, body: &[
                        Array { off: 316, deref: true, func: 9, start: true, count: Var { var: 14, steps: &[(312, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                Block(1, &[
                    IfNonZero(324, &[
                        Alloc { off: 324, align: Num(4), temp: false, body: &[
                            Raw { off: 324, deref: true, elem: 3188, count: Var { var: 14, steps: &[(320, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ]),
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 12, load: 0 },
            ArrayFn { size: 12, load: 1 },
            ArrayFn { size: 20, load: 2 },
            ArrayFn { size: 96, load: 3 },
            ArrayFn { size: 84, load: 4 },
            ArrayFn { size: 8, load: 5 },
            ArrayFn { size: 76, load: 6 },
            ArrayFn { size: 84, load: 7 },
            ArrayFn { size: 16, load: 8 },
            ArrayFn { size: 168, load: 9 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "ComWorld",
        root: 1, root_in_temp: true, root_align: Num(4), var_count: 2,
        loads: &[
            LoadFn { name: "ComPrimaryLight", size: 196, start: StartLoad::Full, var: 0, body: &[
                XString(192),
            ] },
            LoadFn { name: "ComWorld", size: 16, start: StartLoad::Full, var: 1, body: &[
                Push(5),
                XString(0),
                IfNonZero(12, &[
                    Alloc { off: 12, align: Num(4), temp: false, body: &[
                        Array { off: 12, deref: true, func: 0, start: true, count: Var { var: 1, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 196, load: 0 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "ddlRoot_t",
        root: 4, root_in_temp: true, root_align: Num(4), var_count: 5,
        loads: &[
            LoadFn { name: "ddlStructDef_t", size: 20, start: StartLoad::Full, var: 1, body: &[
                XString(0),
                IfNonZero(12, &[
                    Alloc { off: 12, align: Num(4), temp: false, body: &[
                        Array { off: 12, deref: true, func: 1, start: true, count: Var { var: 1, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(16, &[
                    Alloc { off: 16, align: Num(4), temp: false, body: &[
                        Raw { off: 16, deref: true, elem: 8, count: Var { var: 1, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "ddlMemberDef_t", size: 44, start: StartLoad::Full, var: 2, body: &[
                XString(0),
            ] },
            LoadFn { name: "ddlEnumDef_t", size: 16, start: StartLoad::Full, var: 3, body: &[
                XString(0),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        XStringArray { off: 8, deref: true, start: true, count: Var { var: 3, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(12, &[
                    Alloc { off: 12, align: Num(4), temp: false, body: &[
                        Raw { off: 12, deref: true, elem: 8, count: Var { var: 3, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "ddlDef_t", size: 28, start: StartLoad::Full, var: 0, body: &[
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Array { off: 8, deref: true, func: 0, start: true, count: Var { var: 0, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(16, &[
                    Alloc { off: 16, align: Num(4), temp: false, body: &[
                        Array { off: 16, deref: true, func: 2, start: true, count: Var { var: 0, steps: &[(20, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(24, &[
                    Alloc { off: 24, align: Num(4), temp: false, body: &[
                        Single { off: 24, load: 3 },
                    ] },
                ]),
            ] },
            LoadFn { name: "ddlRoot_t", size: 8, start: StartLoad::Full, var: 4, body: &[
                Push(5),
                XString(0),
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(4), temp: false, body: &[
                        Single { off: 4, load: 3 },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 20, load: 0 },
            ArrayFn { size: 44, load: 1 },
            ArrayFn { size: 16, load: 2 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "DestructibleDef",
        root: 2, root_in_temp: true, root_align: Num(4), var_count: 3,
        loads: &[
            LoadFn { name: "DestructiblePiece", size: 312, start: StartLoad::Full, var: 0, body: &[
                Array { off: 0, deref: false, func: 1, start: false, count: Num(5) },
                IfNonZero(268, &[
                    AssetLoad { off: 268, asset: 27 },
                ]),
                XString(276),
                IfNonZero(280, &[
                    AssetLoad { off: 280, asset: 10 },
                ]),
                XString(284),
            ] },
            LoadFn { name: "DestructibleStage", size: 48, start: StartLoad::Full, var: 1, body: &[
                IfNonZero(16, &[
                    AssetLoad { off: 16, asset: 10 },
                ]),
                XString(20),
                XString(24),
                XString(28),
                PtrArray { off: 32, deref: false, func: 0, start: false, count: Num(3) },
                IfNonZero(44, &[
                    AssetLoad { off: 44, asset: 28 },
                ]),
            ] },
            LoadFn { name: "DestructibleDef", size: 24, start: StartLoad::Full, var: 2, body: &[
                Push(5),
                XString(0),
                IfNonZero(4, &[
                    AssetLoad { off: 4, asset: 46 },
                ]),
                IfNonZero(8, &[
                    AssetLoad { off: 8, asset: 46 },
                ]),
                IfNonZero(16, &[
                    Alloc { off: 16, align: Num(4), temp: false, body: &[
                        Array { off: 16, deref: true, func: 0, start: true, count: Var { var: 2, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 312, load: 0 },
            ArrayFn { size: 48, load: 1 },
        ],
        ptr_arrays: &[
            PtrArrayFn { size: 248, load: None, reusable: false, asset: Some(46), align: Num(4) },
        ],
    },
    AssetSchema {
        name: "EmblemSet",
        root: 5, root_in_temp: true, root_align: Num(4), var_count: 6,
        loads: &[
            LoadFn { name: "EmblemCategory", size: 8, start: StartLoad::Full, var: 0, body: &[
                XString(0),
                XString(4),
            ] },
            LoadFn { name: "EmblemIconType", size: 8, start: StartLoad::Full, var: 1, body: &[
                XString(0),
                XString(4),
            ] },
            LoadFn { name: "EmblemBGCategory", size: 8, start: StartLoad::Full, var: 2, body: &[
                XString(0),
                XString(4),
            ] },
            LoadFn { name: "EmblemIcon", size: 36, start: StartLoad::Full, var: 3, body: &[
                IfNonZero(0, &[
                    AssetLoad { off: 0, asset: 14 },
                ]),
                XString(4),
            ] },
            LoadFn { name: "EmblemBackground", size: 36, start: StartLoad::Full, var: 4, body: &[
                IfNonZero(0, &[
                    AssetLoad { off: 0, asset: 22 },
                ]),
                XString(4),
            ] },
            LoadFn { name: "EmblemSet", size: 60, start: StartLoad::Full, var: 5, body: &[
                Push(5),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Raw { off: 8, deref: true, elem: 12, count: Var { var: 5, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(16, &[
                    Alloc { off: 16, align: Num(4), temp: false, body: &[
                        Array { off: 16, deref: true, func: 0, start: true, count: Var { var: 5, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(24, &[
                    Alloc { off: 24, align: Num(4), temp: false, body: &[
                        Array { off: 24, deref: true, func: 1, start: true, count: Var { var: 5, steps: &[(20, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(32, &[
                    Alloc { off: 32, align: Num(4), temp: false, body: &[
                        Array { off: 32, deref: true, func: 2, start: true, count: Var { var: 5, steps: &[(20, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(40, &[
                    Alloc { off: 40, align: Num(4), temp: false, body: &[
                        Array { off: 40, deref: true, func: 3, start: true, count: Var { var: 5, steps: &[(20, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(48, &[
                    Alloc { off: 48, align: Num(4), temp: false, body: &[
                        Array { off: 48, deref: true, func: 4, start: true, count: Var { var: 5, steps: &[(44, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(56, &[
                    Alloc { off: 56, align: Num(2), temp: false, body: &[
                        Raw { off: 56, deref: true, elem: 2, count: Var { var: 5, steps: &[(52, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 8, load: 0 },
            ArrayFn { size: 8, load: 1 },
            ArrayFn { size: 8, load: 2 },
            ArrayFn { size: 36, load: 3 },
            ArrayFn { size: 36, load: 4 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "FontIcon",
        root: 2, root_in_temp: true, root_align: Num(4), var_count: 3,
        loads: &[
            LoadFn { name: "FontIconEntry", size: 24, start: StartLoad::Full, var: 0, body: &[
                Embedded { off: 0, load: 1, start: false },
                IfNonZero(8, &[
                    AssetLoad { off: 8, asset: 22 },
                ]),
            ] },
            LoadFn { name: "FontIconName", size: 8, start: StartLoad::Full, var: 1, body: &[
                XString(0),
            ] },
            LoadFn { name: "FontIcon", size: 20, start: StartLoad::Full, var: 2, body: &[
                Push(5),
                XString(0),
                IfNonZero(12, &[
                    Reuse { off: 12, temp: false, body: &[
                        Alloc { off: 12, align: Num(4), temp: false, body: &[
                            Array { off: 12, deref: true, func: 0, start: true, count: Var { var: 2, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(16, &[
                    Reuse { off: 16, temp: false, body: &[
                        Alloc { off: 16, align: Num(4), temp: false, body: &[
                            Raw { off: 16, deref: true, elem: 8, count: Var { var: 2, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 24, load: 0 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "Font_s",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "Font_s", size: 36, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                IfNonZero(20, &[
                    AssetLoad { off: 20, asset: 22 },
                ]),
                IfNonZero(24, &[
                    AssetLoad { off: 24, asset: 22 },
                ]),
                IfNonZero(28, &[
                    Reuse { off: 28, temp: false, body: &[
                        Alloc { off: 28, align: Num(4), temp: false, body: &[
                            Raw { off: 28, deref: true, elem: 24, count: Var { var: 0, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ] },
                ]),
                IfNonZero(32, &[
                    Reuse { off: 32, temp: false, body: &[
                        Alloc { off: 32, align: Num(4), temp: false, body: &[
                            Raw { off: 32, deref: true, elem: 8, count: Var { var: 0, steps: &[(16, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "FootstepFXTableDef",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "FootstepFXTableDef", size: 132, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                PtrArray { off: 4, deref: false, func: 0, start: false, count: Num(32) },
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
            PtrArrayFn { size: 76, load: None, reusable: false, asset: Some(10), align: Num(4) },
        ],
    },
    AssetSchema {
        name: "FootstepTableDef",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "FootstepTableDef", size: 900, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "FxEffectDef",
        root: 8, root_in_temp: true, root_align: Num(4), var_count: 9,
        loads: &[
            LoadFn { name: "FxElemDef", size: 292, start: StartLoad::Full, var: 0, body: &[
                IfNonZero(188, &[
                    Alloc { off: 188, align: Num(4), temp: false, body: &[
                        Raw { off: 188, deref: true, elem: 96, count: Bin(BinOp::Add, &Var { var: 0, steps: &[(186, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(1)) },
                    ] },
                ]),
                IfNonZero(192, &[
                    Alloc { off: 192, align: Num(4), temp: false, body: &[
                        Raw { off: 192, deref: true, elem: 48, count: Bin(BinOp::Add, &Var { var: 0, steps: &[(187, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(1)) },
                    ] },
                ]),
                Embedded { off: 196, load: 3, start: false },
                Embedded { off: 224, load: 4, start: false },
                Embedded { off: 228, load: 4, start: false },
                Embedded { off: 232, load: 4, start: false },
                Embedded { off: 252, load: 4, start: false },
                Embedded { off: 256, load: 5, start: false },
                Embedded { off: 280, load: 6, start: false },
            ] },
            LoadFn { name: "FxElemMarkVisuals", size: 8, start: StartLoad::Full, var: 2, body: &[
                PtrArray { off: 0, deref: false, func: 0, start: false, count: Num(2) },
            ] },
            LoadFn { name: "FxElemVisuals", size: 4, start: StartLoad::Full, var: 3, body: &[
                Chain(&[(Some(Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(0)), &Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(1))), &Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(2))), &Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(3))), &Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(4))), &Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(5))), &Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(6)))), &[
                    IfNonZero(0, &[
                        AssetLoad { off: 0, asset: 22 },
                    ]),
                ]), (Some(Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(7))), &[
                    IfNonZero(0, &[
                        AssetLoad { off: 0, asset: 46 },
                    ]),
                ]), (Some(Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(12))), &[
                    Embedded { off: 0, load: 4, start: false },
                ]), (Some(Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(10))), &[
                    XString(0),
                ]), (Some(Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(9))), &[
                    IfNonZero(0, &[
                        AssetLoad { off: 0, asset: 15 },
                    ]),
                ])]),
            ] },
            LoadFn { name: "FxElemDefVisuals", size: 4, start: StartLoad::Full, var: 1, body: &[
                Chain(&[(Some(Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(11))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Array { off: 0, deref: true, func: 1, start: true, count: Var { var: 0, steps: &[(185, false)], indices: &[], size: 1, kind: ScalarKind::Signed } },
                        ] },
                    ]),
                ]), (Some(Bin(BinOp::Gt, &Var { var: 0, steps: &[(185, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(1))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Array { off: 0, deref: true, func: 2, start: true, count: Var { var: 0, steps: &[(185, false)], indices: &[], size: 1, kind: ScalarKind::Signed } },
                        ] },
                    ]),
                ]), (None, &[
                    Embedded { off: 0, load: 2, start: false },
                ])]),
            ] },
            LoadFn { name: "FxEffectDefRef", size: 4, start: StartLoad::Full, var: 4, body: &[
                Chain(&[(None, &[
                    XString(0),
                ])]),
            ] },
            LoadFn { name: "FxElemExtendedDefPtr", size: 4, start: StartLoad::Full, var: 5, body: &[
                Chain(&[(Some(Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(5))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Single { off: 0, load: 7 },
                        ] },
                    ]),
                ]), (Some(Bin(BinOp::Eq, &Var { var: 0, steps: &[(184, false)], indices: &[], size: 1, kind: ScalarKind::Signed }, &Num(9))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 12, count: Num(1) },
                        ] },
                    ]),
                ]), (None, &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(1), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 1, count: Num(1) },
                        ] },
                    ]),
                ])]),
            ] },
            LoadFn { name: "FxElemSpawnSound", size: 4, start: StartLoad::Full, var: 7, body: &[
                XString(0),
            ] },
            LoadFn { name: "FxTrailDef", size: 28, start: StartLoad::Full, var: 6, body: &[
                IfNonZero(16, &[
                    Alloc { off: 16, align: Num(4), temp: false, body: &[
                        Raw { off: 16, deref: true, elem: 20, count: Var { var: 6, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(24, &[
                    Alloc { off: 24, align: Num(2), temp: false, body: &[
                        Raw { off: 24, deref: true, elem: 2, count: Var { var: 6, steps: &[(20, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "FxEffectDef", size: 76, start: StartLoad::Full, var: 8, body: &[
                Push(5),
                XString(0),
                IfNonZero(28, &[
                    Alloc { off: 28, align: Num(4), temp: false, body: &[
                        Array { off: 28, deref: true, func: 0, start: true, count: Bin(BinOp::Add, &Bin(BinOp::Add, &Var { var: 8, steps: &[(8, false)], indices: &[], size: 2, kind: ScalarKind::Signed }, &Var { var: 8, steps: &[(10, false)], indices: &[], size: 2, kind: ScalarKind::Signed }), &Var { var: 8, steps: &[(12, false)], indices: &[], size: 2, kind: ScalarKind::Signed }) },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 292, load: 0 },
            ArrayFn { size: 8, load: 1 },
            ArrayFn { size: 4, load: 2 },
        ],
        ptr_arrays: &[
            PtrArrayFn { size: 112, load: None, reusable: false, asset: Some(22), align: Num(4) },
        ],
    },
    AssetSchema {
        name: "FxImpactTable",
        root: 1, root_in_temp: true, root_align: Num(4), var_count: 2,
        loads: &[
            LoadFn { name: "FxImpactEntry", size: 144, start: StartLoad::Full, var: 0, body: &[
                PtrArray { off: 0, deref: false, func: 0, start: false, count: Num(32) },
                PtrArray { off: 128, deref: false, func: 0, start: false, count: Num(4) },
            ] },
            LoadFn { name: "FxImpactTable", size: 8, start: StartLoad::Full, var: 1, body: &[
                Push(5),
                XString(0),
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(4), temp: false, body: &[
                        Array { off: 4, deref: true, func: 0, start: true, count: Num(21) },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 144, load: 0 },
        ],
        ptr_arrays: &[
            PtrArrayFn { size: 76, load: None, reusable: false, asset: Some(10), align: Num(4) },
        ],
    },
    AssetSchema {
        name: "GameWorldMp",
        root: 6, root_in_temp: true, root_align: Num(4), var_count: 7,
        loads: &[
            LoadFn { name: "pathnode_tree_t", size: 16, start: StartLoad::Full, var: 3, body: &[
                Embedded { off: 8, load: 4, start: false },
            ] },
            LoadFn { name: "pathnode_t", size: 144, start: StartLoad::Full, var: 1, body: &[
                Embedded { off: 0, load: 3, start: false },
            ] },
            LoadFn { name: "PathData", size: 40, start: StartLoad::Full, var: 0, body: &[
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Array { off: 8, deref: true, func: 0, start: true, count: Bin(BinOp::Add, &Var { var: 0, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }, &Num(128)) },
                    ] },
                ]),
                Block(1, &[
                    IfNonZero(12, &[
                        Alloc { off: 12, align: Num(16), temp: false, body: &[
                            Raw { off: 12, deref: true, elem: 16, count: Bin(BinOp::Add, &Var { var: 0, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }, &Num(128)) },
                        ] },
                    ]),
                ]),
                IfNonZero(20, &[
                    Alloc { off: 20, align: Num(1), temp: false, body: &[
                        Raw { off: 20, deref: true, elem: 1, count: Var { var: 0, steps: &[(16, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(28, &[
                    Alloc { off: 28, align: Num(1), temp: false, body: &[
                        Raw { off: 28, deref: true, elem: 1, count: Var { var: 0, steps: &[(24, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(36, &[
                    Alloc { off: 36, align: Num(4), temp: false, body: &[
                        Array { off: 36, deref: true, func: 1, start: true, count: Var { var: 0, steps: &[(32, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "pathnode_constant_t", size: 68, start: StartLoad::Full, var: 2, body: &[
                IfNonZero(64, &[
                    Alloc { off: 64, align: Num(4), temp: false, body: &[
                        Raw { off: 64, deref: true, elem: 16, count: Var { var: 2, steps: &[(60, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "pathnode_tree_info_t", size: 8, start: StartLoad::Full, var: 4, body: &[
                Chain(&[(Some(Bin(BinOp::Lt, &Var { var: 3, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(0))), &[
                    Embedded { off: 0, load: 5, start: false },
                ]), (None, &[
                    PtrArray { off: 0, deref: false, func: 0, start: false, count: Num(2) },
                ])]),
            ] },
            LoadFn { name: "pathnode_tree_nodes_t", size: 8, start: StartLoad::Full, var: 5, body: &[
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(2), temp: false, body: &[
                        Raw { off: 4, deref: true, elem: 2, count: Var { var: 5, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GameWorldMp", size: 44, start: StartLoad::Full, var: 6, body: &[
                Push(5),
                XString(0),
                Embedded { off: 4, load: 2, start: false },
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 144, load: 1 },
            ArrayFn { size: 16, load: 0 },
        ],
        ptr_arrays: &[
            PtrArrayFn { size: 16, load: Some(0), reusable: true, asset: None, align: Num(4) },
        ],
    },
    AssetSchema {
        name: "GameWorldSp",
        root: 6, root_in_temp: true, root_align: Num(4), var_count: 7,
        loads: &[
            LoadFn { name: "pathnode_tree_t", size: 16, start: StartLoad::Full, var: 3, body: &[
                Embedded { off: 8, load: 4, start: false },
            ] },
            LoadFn { name: "pathnode_t", size: 144, start: StartLoad::Full, var: 1, body: &[
                Embedded { off: 0, load: 3, start: false },
            ] },
            LoadFn { name: "PathData", size: 40, start: StartLoad::Full, var: 0, body: &[
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Array { off: 8, deref: true, func: 0, start: true, count: Bin(BinOp::Add, &Var { var: 0, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }, &Num(128)) },
                    ] },
                ]),
                Block(1, &[
                    IfNonZero(12, &[
                        Alloc { off: 12, align: Num(16), temp: false, body: &[
                            Raw { off: 12, deref: true, elem: 16, count: Bin(BinOp::Add, &Var { var: 0, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }, &Num(128)) },
                        ] },
                    ]),
                ]),
                IfNonZero(20, &[
                    Alloc { off: 20, align: Num(1), temp: false, body: &[
                        Raw { off: 20, deref: true, elem: 1, count: Var { var: 0, steps: &[(16, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(28, &[
                    Alloc { off: 28, align: Num(1), temp: false, body: &[
                        Raw { off: 28, deref: true, elem: 1, count: Var { var: 0, steps: &[(24, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(36, &[
                    Alloc { off: 36, align: Num(4), temp: false, body: &[
                        Array { off: 36, deref: true, func: 1, start: true, count: Var { var: 0, steps: &[(32, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "pathnode_constant_t", size: 68, start: StartLoad::Full, var: 2, body: &[
                IfNonZero(64, &[
                    Alloc { off: 64, align: Num(4), temp: false, body: &[
                        Raw { off: 64, deref: true, elem: 16, count: Var { var: 2, steps: &[(60, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "pathnode_tree_info_t", size: 8, start: StartLoad::Full, var: 4, body: &[
                Chain(&[(Some(Bin(BinOp::Lt, &Var { var: 3, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(0))), &[
                    Embedded { off: 0, load: 5, start: false },
                ]), (None, &[
                    PtrArray { off: 0, deref: false, func: 0, start: false, count: Num(2) },
                ])]),
            ] },
            LoadFn { name: "pathnode_tree_nodes_t", size: 8, start: StartLoad::Full, var: 5, body: &[
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(2), temp: false, body: &[
                        Raw { off: 4, deref: true, elem: 2, count: Var { var: 5, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GameWorldSp", size: 44, start: StartLoad::Full, var: 6, body: &[
                Push(5),
                XString(0),
                Embedded { off: 4, load: 2, start: false },
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 144, load: 1 },
            ArrayFn { size: 16, load: 0 },
        ],
        ptr_arrays: &[
            PtrArrayFn { size: 16, load: Some(0), reusable: true, asset: None, align: Num(4) },
        ],
    },
    AssetSchema {
        name: "GfxImage",
        root: 2, root_in_temp: true, root_align: Num(4), var_count: 3,
        loads: &[
            LoadFn { name: "GfxTexture", size: 4, start: StartLoad::Full, var: 0, body: &[
                Chain(&[(None, &[
                    Block(0, &[
                        IfNonZero(0, &[
                            Reuse { off: 0, temp: true, body: &[
                                Alloc { off: 0, align: Num(4), temp: true, body: &[
                                    Single { off: 0, load: 1 },
                                ] },
                            ] },
                        ]),
                    ]),
                ])]),
            ] },
            LoadFn { name: "GfxImageLoadDef", size: 16, start: StartLoad::Partial(12), var: 1, body: &[
                Raw { off: 12, deref: false, elem: 1, count: Var { var: 1, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
            ] },
            LoadFn { name: "GfxImage", size: 80, start: StartLoad::Full, var: 2, body: &[
                Push(5),
                XString(72),
                Embedded { off: 0, load: 0, start: false },
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "GfxLightDef",
        root: 1, root_in_temp: true, root_align: Num(4), var_count: 2,
        loads: &[
            LoadFn { name: "GfxLightImage", size: 8, start: StartLoad::Full, var: 0, body: &[
                IfNonZero(0, &[
                    AssetLoad { off: 0, asset: 14 },
                ]),
            ] },
            LoadFn { name: "GfxLightDef", size: 16, start: StartLoad::Full, var: 1, body: &[
                Push(5),
                XString(0),
                Embedded { off: 4, load: 0, start: false },
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "GfxWorld",
        root: 27, root_in_temp: true, root_align: Num(4), var_count: 28,
        loads: &[
            LoadFn { name: "GfxCell", size: 48, start: StartLoad::Full, var: 4, body: &[
                IfNonZero(28, &[
                    Alloc { off: 28, align: Num(4), temp: false, body: &[
                        Array { off: 28, deref: true, func: 1, start: true, count: Var { var: 4, steps: &[(24, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(36, &[
                    Alloc { off: 36, align: Num(4), temp: false, body: &[
                        Array { off: 36, deref: true, func: 2, start: true, count: Var { var: 4, steps: &[(32, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(44, &[
                    Alloc { off: 44, align: Num(1), temp: false, body: &[
                        Raw { off: 44, deref: true, elem: 1, count: Var { var: 4, steps: &[(40, false)], indices: &[], size: 1, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxAabbTree", size: 40, start: StartLoad::Full, var: 5, body: &[
                IfNonZero(32, &[
                    Reuse { off: 32, temp: false, body: &[
                        Alloc { off: 32, align: Num(2), temp: false, body: &[
                            Raw { off: 32, deref: true, elem: 2, count: Var { var: 5, steps: &[(30, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxPortal", size: 92, start: StartLoad::Full, var: 6, body: &[
                IfNonZero(32, &[
                    Reuse { off: 32, temp: false, body: &[
                        Alloc { off: 32, align: Num(4), temp: false, body: &[
                            Single { off: 32, load: 0 },
                        ] },
                    ] },
                ]),
                IfNonZero(36, &[
                    Alloc { off: 36, align: Num(4), temp: false, body: &[
                        Raw { off: 36, deref: true, elem: 12, count: Var { var: 6, steps: &[(40, false)], indices: &[], size: 1, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxReflectionProbe", size: 76, start: StartLoad::Full, var: 8, body: &[
                IfNonZero(60, &[
                    AssetLoad { off: 60, asset: 14 },
                ]),
                IfNonZero(64, &[
                    Alloc { off: 64, align: Num(4), temp: false, body: &[
                        Raw { off: 64, deref: true, elem: 96, count: Var { var: 8, steps: &[(68, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxLightmapArray", size: 8, start: StartLoad::Full, var: 9, body: &[
                IfNonZero(0, &[
                    AssetLoad { off: 0, asset: 14 },
                ]),
                IfNonZero(4, &[
                    AssetLoad { off: 4, asset: 14 },
                ]),
            ] },
            LoadFn { name: "MaterialMemory", size: 8, start: StartLoad::Full, var: 13, body: &[
                IfNonZero(0, &[
                    AssetLoad { off: 0, asset: 22 },
                ]),
            ] },
            LoadFn { name: "SSkinInstance", size: 96, start: StartLoad::Full, var: 15, body: &[
                IfNonZero(64, &[
                    Reuse { off: 64, temp: false, body: &[
                        Alloc { off: 64, align: Num(4), temp: false, body: &[
                            Single { off: 64, load: 22 },
                        ] },
                    ] },
                ]),
                IfNonZero(68, &[
                    Reuse { off: 68, temp: false, body: &[
                        Alloc { off: 68, align: Num(4), temp: false, body: &[
                            Single { off: 68, load: 23 },
                        ] },
                    ] },
                ]),
                IfNonZero(72, &[
                    Reuse { off: 72, temp: false, body: &[
                        Alloc { off: 72, align: Num(4), temp: false, body: &[
                            Single { off: 72, load: 24 },
                        ] },
                    ] },
                ]),
                IfNonZero(76, &[
                    Alloc { off: 76, align: Num(4), temp: false, body: &[
                        Raw { off: 76, deref: true, elem: 16, count: Var { var: 15, steps: &[(68, true), (0, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxShadowGeometry", size: 12, start: StartLoad::Full, var: 19, body: &[
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(2), temp: false, body: &[
                        Raw { off: 4, deref: true, elem: 2, count: Var { var: 19, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(2), temp: false, body: &[
                        Raw { off: 8, deref: true, elem: 2, count: Var { var: 19, steps: &[(2, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxLightRegion", size: 8, start: StartLoad::Full, var: 20, body: &[
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(4), temp: false, body: &[
                        Array { off: 4, deref: true, func: 9, start: true, count: Var { var: 20, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxLightRegionHull", size: 80, start: StartLoad::Full, var: 21, body: &[
                IfNonZero(76, &[
                    Alloc { off: 76, align: Num(4), temp: false, body: &[
                        Raw { off: 76, deref: true, elem: 20, count: Var { var: 21, steps: &[(72, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxSurface", size: 80, start: StartLoad::Full, var: 23, body: &[
                IfNonZero(48, &[
                    AssetLoad { off: 48, asset: 22 },
                ]),
            ] },
            LoadFn { name: "GfxStaticModelDrawInst", size: 152, start: StartLoad::Full, var: 24, body: &[
                IfNonZero(56, &[
                    AssetLoad { off: 56, asset: 46 },
                ]),
                Array { off: 104, deref: false, func: 12, start: false, count: Num(4) },
            ] },
            LoadFn { name: "GfxStaticModelLmapVertexInfo", size: 12, start: StartLoad::Full, var: 25, body: &[
                IfNonZero(0, &[
                    Alloc { off: 0, align: Num(4), temp: false, body: &[
                        Raw { off: 0, deref: true, elem: 4, count: Var { var: 25, steps: &[(8, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxWaterBuffer", size: 8, start: StartLoad::Full, var: 27, body: &[
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(4), temp: false, body: &[
                        Raw { off: 4, deref: true, elem: 16, count: Bin(BinOp::Div, &Var { var: 27, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }, &Num(16)) },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxWorldStreamInfo", size: 16, start: StartLoad::Full, var: 0, body: &[
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(16), temp: false, body: &[
                        Raw { off: 4, deref: true, elem: 48, count: Var { var: 0, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(12, &[
                    Alloc { off: 12, align: Num(4), temp: false, body: &[
                        Raw { off: 12, deref: true, elem: 4, count: Var { var: 0, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxLight", size: 352, start: StartLoad::Full, var: 1, body: &[
                IfNonZero(336, &[
                    AssetLoad { off: 336, asset: 15 },
                ]),
            ] },
            LoadFn { name: "GfxWorldDpvsPlanes", size: 16, start: StartLoad::Full, var: 2, body: &[
                IfNonZero(4, &[
                    Reuse { off: 4, temp: false, body: &[
                        Alloc { off: 4, align: Num(4), temp: false, body: &[
                            Raw { off: 4, deref: true, elem: 20, count: Var { var: 3, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ] },
                ]),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(2), temp: false, body: &[
                        Raw { off: 8, deref: true, elem: 2, count: Var { var: 3, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                Block(1, &[
                    IfNonZero(12, &[
                        Alloc { off: 12, align: Num(4), temp: false, body: &[
                            Raw { off: 12, deref: true, elem: 4, count: Bin(BinOp::Mul, &Var { var: 2, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(512)) },
                        ] },
                    ]),
                ]),
            ] },
            LoadFn { name: "GfxWorldDraw", size: 68, start: StartLoad::Full, var: 7, body: &[
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(4), temp: false, body: &[
                        Array { off: 4, deref: true, func: 3, start: true, count: Var { var: 7, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Block(1, &[
                    IfNonZero(8, &[
                        Alloc { off: 8, align: Num(4), temp: false, body: &[
                            Raw { off: 8, deref: true, elem: 4, count: Var { var: 7, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                IfNonZero(16, &[
                    Alloc { off: 16, align: Num(4), temp: false, body: &[
                        Array { off: 16, deref: true, func: 4, start: true, count: Var { var: 7, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                Block(1, &[
                    IfNonZero(20, &[
                        Alloc { off: 20, align: Num(4), temp: false, body: &[
                            Raw { off: 20, deref: true, elem: 4, count: Var { var: 7, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(24, &[
                        Alloc { off: 24, align: Num(4), temp: false, body: &[
                            Raw { off: 24, deref: true, elem: 4, count: Var { var: 7, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ]),
                ]),
                Embedded { off: 36, load: 18, start: false },
                Embedded { off: 48, load: 19, start: false },
                IfNonZero(60, &[
                    Alloc { off: 60, align: Num(2), temp: false, body: &[
                        Raw { off: 60, deref: true, elem: 2, count: Var { var: 7, steps: &[(56, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxWorldVertexData0", size: 8, start: StartLoad::Full, var: 10, body: &[
                IfNonZero(0, &[
                    Alloc { off: 0, align: Num(128), temp: false, body: &[
                        Raw { off: 0, deref: true, elem: 1, count: Var { var: 7, steps: &[(32, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxWorldVertexData1", size: 8, start: StartLoad::Full, var: 11, body: &[
                IfNonZero(0, &[
                    Alloc { off: 0, align: Num(128), temp: false, body: &[
                        Raw { off: 0, deref: true, elem: 1, count: Var { var: 7, steps: &[(44, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxLightGrid", size: 72, start: StartLoad::Full, var: 12, body: &[
                IfNonZero(28, &[
                    Alloc { off: 28, align: Num(2), temp: false, body: &[
                        Raw { off: 28, deref: true, elem: 2, count: Bin(BinOp::Add, &Bin(BinOp::Sub, &Var { var: 12, steps: &[(10, false)], indices: &[(Var { var: 12, steps: &[(20, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }, 2)], size: 2, kind: ScalarKind::Unsigned }, &Var { var: 12, steps: &[(4, false)], indices: &[(Var { var: 12, steps: &[(20, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }, 2)], size: 2, kind: ScalarKind::Unsigned }), &Num(1)) },
                    ] },
                ]),
                IfNonZero(36, &[
                    Alloc { off: 36, align: Num(4), temp: false, body: &[
                        Raw { off: 36, deref: true, elem: 1, count: Var { var: 12, steps: &[(32, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(44, &[
                    Alloc { off: 44, align: Num(4), temp: false, body: &[
                        Raw { off: 44, deref: true, elem: 4, count: Var { var: 12, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(52, &[
                    Alloc { off: 52, align: Num(4), temp: false, body: &[
                        Raw { off: 52, deref: true, elem: 168, count: Var { var: 12, steps: &[(48, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(60, &[
                    Alloc { off: 60, align: Num(4), temp: false, body: &[
                        Raw { off: 60, deref: true, elem: 54, count: Var { var: 12, steps: &[(56, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(68, &[
                    Alloc { off: 68, align: Num(4), temp: false, body: &[
                        Raw { off: 68, deref: true, elem: 40, count: Var { var: 12, steps: &[(64, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "sunflare_t", size: 96, start: StartLoad::Full, var: 14, body: &[
                IfNonZero(4, &[
                    AssetLoad { off: 4, asset: 22 },
                ]),
                IfNonZero(8, &[
                    AssetLoad { off: 8, asset: 22 },
                ]),
            ] },
            LoadFn { name: "SSkinShaders", size: 20, start: StartLoad::Full, var: 16, body: &[
                IfNonZero(0, &[
                    Alloc { off: 0, align: Num(128), temp: false, body: &[
                        Raw { off: 0, deref: true, elem: 1, count: Var { var: 16, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(4), temp: false, body: &[
                        Raw { off: 4, deref: true, elem: 1, count: Var { var: 16, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Raw { off: 8, deref: true, elem: 1, count: Var { var: 16, steps: &[(16, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "SSkinModel", size: 16, start: StartLoad::Full, var: 17, body: &[
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Raw { off: 8, deref: true, elem: 16, count: Var { var: 17, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(12, &[
                    Alloc { off: 12, align: Num(2), temp: false, body: &[
                        Raw { off: 12, deref: true, elem: 2, count: Var { var: 17, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "SSkinAnim", size: 16, start: StartLoad::Full, var: 18, body: &[
                IfNonZero(12, &[
                    Alloc { off: 12, align: Num(128), temp: false, body: &[
                        Raw { off: 12, deref: true, elem: 4, count: Bin(BinOp::Mul, &Bin(BinOp::Mul, &Num(4), &Var { var: 18, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed }), &Var { var: 18, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Signed }) },
                    ] },
                ]),
            ] },
            LoadFn { name: "GfxWorldDpvsStatic", size: 116, start: StartLoad::Full, var: 22, body: &[
                Block(1, &[
                    IfNonZero(48, &[
                        Alloc { off: 48, align: Num(128), temp: false, body: &[
                            Raw { off: 48, deref: true, elem: 1, count: Var { var: 22, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(52, &[
                        Alloc { off: 52, align: Num(128), temp: false, body: &[
                            Raw { off: 52, deref: true, elem: 1, count: Var { var: 22, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(56, &[
                        Alloc { off: 56, align: Num(128), temp: false, body: &[
                            Raw { off: 56, deref: true, elem: 1, count: Var { var: 22, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(60, &[
                        Alloc { off: 60, align: Num(128), temp: false, body: &[
                            Raw { off: 60, deref: true, elem: 1, count: Var { var: 22, steps: &[(44, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(64, &[
                        Alloc { off: 64, align: Num(128), temp: false, body: &[
                            Raw { off: 64, deref: true, elem: 1, count: Var { var: 22, steps: &[(44, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(68, &[
                        Alloc { off: 68, align: Num(128), temp: false, body: &[
                            Raw { off: 68, deref: true, elem: 1, count: Var { var: 22, steps: &[(44, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(72, &[
                        Alloc { off: 72, align: Num(128), temp: false, body: &[
                            Raw { off: 72, deref: true, elem: 1, count: Var { var: 22, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(76, &[
                        Alloc { off: 76, align: Num(128), temp: false, body: &[
                            Raw { off: 76, deref: true, elem: 1, count: Var { var: 22, steps: &[(44, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(100, &[
                        Alloc { off: 100, align: Num(128), temp: false, body: &[
                            Raw { off: 100, deref: true, elem: 1, count: Var { var: 22, steps: &[(44, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(104, &[
                        Alloc { off: 104, align: Num(128), temp: false, body: &[
                            Raw { off: 104, deref: true, elem: 1, count: Var { var: 22, steps: &[(44, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                IfNonZero(108, &[
                    Alloc { off: 108, align: Num(128), temp: false, body: &[
                        Raw { off: 108, deref: true, elem: 1, count: Var { var: 22, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(80, &[
                    Alloc { off: 80, align: Num(2), temp: false, body: &[
                        Raw { off: 80, deref: true, elem: 2, count: Var { var: 22, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(84, &[
                    Alloc { off: 84, align: Num(4), temp: false, body: &[
                        Raw { off: 84, deref: true, elem: 36, count: Var { var: 22, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(88, &[
                    Alloc { off: 88, align: Num(16), temp: false, body: &[
                        Array { off: 88, deref: true, func: 10, start: true, count: Var { var: 3, steps: &[(16, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(92, &[
                    Alloc { off: 92, align: Num(4), temp: false, body: &[
                        Array { off: 92, deref: true, func: 11, start: true, count: Var { var: 22, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Block(1, &[
                    IfNonZero(96, &[
                        Alloc { off: 96, align: Num(4), temp: false, body: &[
                            Raw { off: 96, deref: true, elem: 8, count: Var { var: 22, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
            ] },
            LoadFn { name: "GfxWorldDpvsDynamic", size: 52, start: StartLoad::Full, var: 26, body: &[
                Block(1, &[
                    IfNonZero(16, &[
                        Alloc { off: 16, align: Num(4), temp: false, body: &[
                            Raw { off: 16, deref: true, elem: 4, count: Bin(BinOp::Mul, &Var { var: 26, steps: &[(0, false)], indices: &[(Num(0), 4)], size: 4, kind: ScalarKind::Unsigned }, &Var { var: 3, steps: &[(372, false), (0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }) },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(20, &[
                        Alloc { off: 20, align: Num(4), temp: false, body: &[
                            Raw { off: 20, deref: true, elem: 4, count: Bin(BinOp::Mul, &Var { var: 26, steps: &[(0, false)], indices: &[(Num(1), 4)], size: 4, kind: ScalarKind::Unsigned }, &Var { var: 3, steps: &[(372, false), (0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }) },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(24, &[
                        Alloc { off: 24, align: Num(16), temp: false, body: &[
                            Raw { off: 24, deref: true, elem: 1, count: Bin(BinOp::Mul, &Num(32), &Var { var: 26, steps: &[(0, false)], indices: &[(Num(0), 4)], size: 4, kind: ScalarKind::Unsigned }) },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(28, &[
                        Alloc { off: 28, align: Num(16), temp: false, body: &[
                            Raw { off: 28, deref: true, elem: 1, count: Bin(BinOp::Mul, &Num(32), &Var { var: 26, steps: &[(0, false)], indices: &[(Num(0), 4)], size: 4, kind: ScalarKind::Unsigned }) },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(32, &[
                        Alloc { off: 32, align: Num(16), temp: false, body: &[
                            Raw { off: 32, deref: true, elem: 1, count: Bin(BinOp::Mul, &Num(32), &Var { var: 26, steps: &[(0, false)], indices: &[(Num(0), 4)], size: 4, kind: ScalarKind::Unsigned }) },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(36, &[
                        Alloc { off: 36, align: Num(16), temp: false, body: &[
                            Raw { off: 36, deref: true, elem: 1, count: Bin(BinOp::Mul, &Num(32), &Var { var: 26, steps: &[(0, false)], indices: &[(Num(1), 4)], size: 4, kind: ScalarKind::Unsigned }) },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(40, &[
                        Alloc { off: 40, align: Num(16), temp: false, body: &[
                            Raw { off: 40, deref: true, elem: 1, count: Bin(BinOp::Mul, &Num(32), &Var { var: 26, steps: &[(0, false)], indices: &[(Num(1), 4)], size: 4, kind: ScalarKind::Unsigned }) },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(44, &[
                        Alloc { off: 44, align: Num(16), temp: false, body: &[
                            Raw { off: 44, deref: true, elem: 1, count: Bin(BinOp::Mul, &Num(32), &Var { var: 26, steps: &[(0, false)], indices: &[(Num(1), 4)], size: 4, kind: ScalarKind::Unsigned }) },
                        ] },
                    ]),
                ]),
            ] },
            LoadFn { name: "GfxWorld", size: 1028, start: StartLoad::Full, var: 3, body: &[
                Push(5),
                XString(0),
                XString(4),
                Embedded { off: 20, load: 14, start: false },
                XString(36),
                IfNonZero(256, &[
                    Reuse { off: 256, temp: false, body: &[
                        Alloc { off: 256, align: Num(16), temp: false, body: &[
                            Single { off: 256, load: 15 },
                        ] },
                    ] },
                ]),
                IfNonZero(272, &[
                    Alloc { off: 272, align: Num(4), temp: false, body: &[
                        Raw { off: 272, deref: true, elem: 32, count: Var { var: 3, steps: &[(268, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(280, &[
                    Alloc { off: 280, align: Num(4), temp: false, body: &[
                        Raw { off: 280, deref: true, elem: 16, count: Var { var: 3, steps: &[(276, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(288, &[
                    Alloc { off: 288, align: Num(4), temp: false, body: &[
                        Raw { off: 288, deref: true, elem: 16, count: Var { var: 3, steps: &[(284, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(296, &[
                    Alloc { off: 296, align: Num(4), temp: false, body: &[
                        Raw { off: 296, deref: true, elem: 24, count: Var { var: 3, steps: &[(292, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(304, &[
                    Alloc { off: 304, align: Num(4), temp: false, body: &[
                        Raw { off: 304, deref: true, elem: 16, count: Var { var: 3, steps: &[(300, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(312, &[
                    Alloc { off: 312, align: Num(4), temp: false, body: &[
                        Raw { off: 312, deref: true, elem: 100, count: Var { var: 3, steps: &[(308, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(320, &[
                    Alloc { off: 320, align: Num(4), temp: false, body: &[
                        Raw { off: 320, deref: true, elem: 16, count: Var { var: 3, steps: &[(316, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(328, &[
                    Alloc { off: 328, align: Num(4), temp: false, body: &[
                        Raw { off: 328, deref: true, elem: 48, count: Var { var: 3, steps: &[(324, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(336, &[
                    Alloc { off: 336, align: Num(4), temp: false, body: &[
                        Raw { off: 336, deref: true, elem: 16, count: Var { var: 3, steps: &[(332, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(344, &[
                    Alloc { off: 344, align: Num(4), temp: false, body: &[
                        Raw { off: 344, deref: true, elem: 36, count: Var { var: 3, steps: &[(340, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(352, &[
                    Alloc { off: 352, align: Num(4), temp: false, body: &[
                        Raw { off: 352, deref: true, elem: 16, count: Var { var: 3, steps: &[(348, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Embedded { off: 372, load: 16, start: false },
                IfNonZero(392, &[
                    Alloc { off: 392, align: Num(4), temp: false, body: &[
                        Array { off: 392, deref: true, func: 0, start: true, count: Var { var: 3, steps: &[(372, false), (0, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                Embedded { off: 396, load: 17, start: false },
                Embedded { off: 464, load: 20, start: false },
                IfNonZero(540, &[
                    Alloc { off: 540, align: Num(16), temp: false, body: &[
                        Raw { off: 540, deref: true, elem: 64, count: Var { var: 3, steps: &[(536, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(576, &[
                    Alloc { off: 576, align: Num(4), temp: false, body: &[
                        Array { off: 576, deref: true, func: 5, start: true, count: Var { var: 3, steps: &[(572, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                Embedded { off: 580, load: 21, start: false },
                IfNonZero(740, &[
                    AssetLoad { off: 740, asset: 14 },
                ]),
                Block(1, &[
                    IfNonZero(744, &[
                        Alloc { off: 744, align: Num(4), temp: false, body: &[
                            Raw { off: 744, deref: true, elem: 4, count: Bin(BinOp::Mul, &Var { var: 3, steps: &[(372, false), (0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Bin(BinOp::Div, &Bin(BinOp::Add, &Var { var: 3, steps: &[(372, false), (0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(31)), &Num(32))) },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(748, &[
                        Alloc { off: 748, align: Num(4), temp: false, body: &[
                            Raw { off: 748, deref: true, elem: 8, count: Var { var: 3, steps: &[(900, false), (8, false)], indices: &[(Num(0), 4)], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(752, &[
                        Alloc { off: 752, align: Num(4), temp: false, body: &[
                            Raw { off: 752, deref: true, elem: 4, count: Var { var: 3, steps: &[(900, false), (8, false)], indices: &[(Num(1), 4)], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(756, &[
                        Alloc { off: 756, align: Num(4), temp: false, body: &[
                            Raw { off: 756, deref: true, elem: 4, count: Bin(BinOp::Mul, &Bin(BinOp::Sub, &Bin(BinOp::Sub, &Var { var: 3, steps: &[(264, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }, &Var { var: 3, steps: &[(260, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }), &Num(1)), &Num(8192)) },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(760, &[
                        Alloc { off: 760, align: Num(4), temp: false, body: &[
                            Raw { off: 760, deref: true, elem: 4, count: Bin(BinOp::Mul, &Var { var: 3, steps: &[(900, false), (8, false)], indices: &[(Num(0), 4)], size: 4, kind: ScalarKind::Unsigned }, &Bin(BinOp::Sub, &Bin(BinOp::Sub, &Var { var: 3, steps: &[(264, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }, &Var { var: 3, steps: &[(260, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }), &Num(1))) },
                        ] },
                    ]),
                ]),
                Block(1, &[
                    IfNonZero(764, &[
                        Alloc { off: 764, align: Num(4), temp: false, body: &[
                            Raw { off: 764, deref: true, elem: 4, count: Bin(BinOp::Mul, &Var { var: 3, steps: &[(900, false), (8, false)], indices: &[(Num(1), 4)], size: 4, kind: ScalarKind::Unsigned }, &Bin(BinOp::Sub, &Bin(BinOp::Sub, &Var { var: 3, steps: &[(264, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }, &Var { var: 3, steps: &[(260, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }), &Num(1))) },
                        ] },
                    ]),
                ]),
                IfNonZero(772, &[
                    Alloc { off: 772, align: Num(16), temp: false, body: &[
                        Array { off: 772, deref: true, func: 6, start: true, count: Var { var: 3, steps: &[(768, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(776, &[
                    Alloc { off: 776, align: Num(4), temp: false, body: &[
                        Array { off: 776, deref: true, func: 7, start: true, count: Var { var: 3, steps: &[(264, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(780, &[
                    Alloc { off: 780, align: Num(4), temp: false, body: &[
                        Array { off: 780, deref: true, func: 8, start: true, count: Var { var: 3, steps: &[(264, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Embedded { off: 784, load: 25, start: false },
                Embedded { off: 900, load: 26, start: false },
                Array { off: 956, deref: false, func: 13, start: false, count: Num(2) },
                IfNonZero(972, &[
                    AssetLoad { off: 972, asset: 22 },
                ]),
                IfNonZero(976, &[
                    AssetLoad { off: 976, asset: 22 },
                ]),
                IfNonZero(980, &[
                    AssetLoad { off: 980, asset: 22 },
                ]),
                IfNonZero(984, &[
                    AssetLoad { off: 984, asset: 22 },
                ]),
                IfNonZero(992, &[
                    Alloc { off: 992, align: Num(4), temp: false, body: &[
                        Raw { off: 992, deref: true, elem: 68, count: Var { var: 3, steps: &[(988, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(1000, &[
                    Alloc { off: 1000, align: Num(4), temp: false, body: &[
                        Raw { off: 1000, deref: true, elem: 24, count: Var { var: 3, steps: &[(996, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(1012, &[
                    Alloc { off: 1012, align: Num(4), temp: false, body: &[
                        Raw { off: 1012, deref: true, elem: 56, count: Var { var: 3, steps: &[(1004, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(1016, &[
                    Alloc { off: 1016, align: Num(4), temp: false, body: &[
                        Raw { off: 1016, deref: true, elem: 32, count: Var { var: 3, steps: &[(1008, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 48, load: 0 },
            ArrayFn { size: 40, load: 1 },
            ArrayFn { size: 92, load: 2 },
            ArrayFn { size: 76, load: 3 },
            ArrayFn { size: 8, load: 4 },
            ArrayFn { size: 8, load: 5 },
            ArrayFn { size: 96, load: 6 },
            ArrayFn { size: 12, load: 7 },
            ArrayFn { size: 8, load: 8 },
            ArrayFn { size: 80, load: 9 },
            ArrayFn { size: 80, load: 10 },
            ArrayFn { size: 152, load: 11 },
            ArrayFn { size: 12, load: 12 },
            ArrayFn { size: 8, load: 13 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "Glasses",
        root: 2, root_in_temp: true, root_align: Num(4), var_count: 3,
        loads: &[
            LoadFn { name: "Glass", size: 140, start: StartLoad::Full, var: 0, body: &[
                IfNonZero(16, &[
                    Reuse { off: 16, temp: false, body: &[
                        Alloc { off: 16, align: Num(4), temp: false, body: &[
                            Single { off: 16, load: 1 },
                        ] },
                    ] },
                ]),
                IfNonZero(80, &[
                    Alloc { off: 80, align: Num(4), temp: false, body: &[
                        Raw { off: 80, deref: true, elem: 8, count: Var { var: 0, steps: &[(77, false)], indices: &[], size: 1, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "GlassDef", size: 60, start: StartLoad::Full, var: 1, body: &[
                XString(0),
                IfNonZero(28, &[
                    AssetLoad { off: 28, asset: 22 },
                ]),
                IfNonZero(32, &[
                    AssetLoad { off: 32, asset: 22 },
                ]),
                IfNonZero(36, &[
                    AssetLoad { off: 36, asset: 22 },
                ]),
                XString(40),
                XString(44),
                XString(48),
                IfNonZero(52, &[
                    AssetLoad { off: 52, asset: 10 },
                ]),
                IfNonZero(56, &[
                    AssetLoad { off: 56, asset: 10 },
                ]),
            ] },
            LoadFn { name: "Glasses", size: 56, start: StartLoad::Full, var: 2, body: &[
                Push(5),
                XString(0),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Array { off: 8, deref: true, func: 0, start: true, count: Var { var: 2, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 140, load: 0 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "KeyValuePairs",
        root: 1, root_in_temp: true, root_align: Num(4), var_count: 2,
        loads: &[
            LoadFn { name: "KeyValuePair", size: 12, start: StartLoad::Full, var: 0, body: &[
                XString(8),
            ] },
            LoadFn { name: "KeyValuePairs", size: 12, start: StartLoad::Full, var: 1, body: &[
                Push(5),
                XString(0),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Array { off: 8, deref: true, func: 0, start: true, count: Var { var: 1, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 12, load: 0 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "LeaderboardDef",
        root: 1, root_in_temp: true, root_align: Num(4), var_count: 2,
        loads: &[
            LoadFn { name: "LbColumnDef", size: 44, start: StartLoad::Full, var: 0, body: &[
                XString(0),
                XString(16),
                XString(32),
            ] },
            LoadFn { name: "LeaderboardDef", size: 36, start: StartLoad::Full, var: 1, body: &[
                Push(5),
                XString(0),
                IfNonZero(24, &[
                    Alloc { off: 24, align: Num(4), temp: false, body: &[
                        Array { off: 24, deref: true, func: 0, start: true, count: Var { var: 1, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 44, load: 0 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "LocalizeEntry",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "LocalizeEntry", size: 8, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                XString(4),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "MapEnts",
        root: 1, root_in_temp: true, root_align: Num(4), var_count: 2,
        loads: &[
            LoadFn { name: "MapTriggers", size: 24, start: StartLoad::Full, var: 0, body: &[
                IfNonZero(4, &[
                    Reuse { off: 4, temp: false, body: &[
                        Alloc { off: 4, align: Num(4), temp: false, body: &[
                            Raw { off: 4, deref: true, elem: 8, count: Var { var: 0, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(12, &[
                    Reuse { off: 12, temp: false, body: &[
                        Alloc { off: 12, align: Num(4), temp: false, body: &[
                            Raw { off: 12, deref: true, elem: 32, count: Var { var: 0, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(20, &[
                    Reuse { off: 20, temp: false, body: &[
                        Alloc { off: 20, align: Num(4), temp: false, body: &[
                            Raw { off: 20, deref: true, elem: 20, count: Var { var: 0, steps: &[(16, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "MapEnts", size: 36, start: StartLoad::Full, var: 1, body: &[
                Push(5),
                XString(0),
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(1), temp: false, body: &[
                        Raw { off: 4, deref: true, elem: 1, count: Var { var: 1, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                Embedded { off: 12, load: 0, start: false },
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "Material",
        root: 2, root_in_temp: true, root_align: Num(4), var_count: 3,
        loads: &[
            LoadFn { name: "MaterialTextureDef", size: 16, start: StartLoad::Full, var: 1, body: &[
                IfNonZero(12, &[
                    AssetLoad { off: 12, asset: 14 },
                ]),
            ] },
            LoadFn { name: "MaterialInfo", size: 48, start: StartLoad::Full, var: 0, body: &[
                XString(0),
            ] },
            LoadFn { name: "Material", size: 112, start: StartLoad::Full, var: 2, body: &[
                Push(5),
                Embedded { off: 0, load: 1, start: false },
                IfNonZero(92, &[
                    AssetLoad { off: 92, asset: 23 },
                ]),
                IfNonZero(96, &[
                    Reuse { off: 96, temp: false, body: &[
                        Alloc { off: 96, align: Num(4), temp: false, body: &[
                            Array { off: 96, deref: true, func: 0, start: true, count: Var { var: 2, steps: &[(84, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(100, &[
                    Reuse { off: 100, temp: false, body: &[
                        Alloc { off: 100, align: Num(16), temp: false, body: &[
                            Raw { off: 100, deref: true, elem: 32, count: Var { var: 2, steps: &[(85, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(104, &[
                    Reuse { off: 104, temp: false, body: &[
                        Alloc { off: 104, align: Num(8), temp: false, body: &[
                            Raw { off: 104, deref: true, elem: 20, count: Var { var: 2, steps: &[(86, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(108, &[
                    AssetLoad { off: 108, asset: 22 },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 16, load: 0 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "MaterialTechniqueSet",
        root: 10, root_in_temp: true, root_align: Num(4), var_count: 11,
        loads: &[
            LoadFn { name: "MaterialTechnique", size: 32, start: StartLoad::Partial(8), var: 0, body: &[
                Array { off: 8, deref: false, func: 0, start: true, count: Var { var: 0, steps: &[(6, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                XString(0),
            ] },
            LoadFn { name: "MaterialPass", size: 24, start: StartLoad::Full, var: 1, body: &[
                IfNonZero(4, &[
                    Reuse { off: 4, temp: false, body: &[
                        Alloc { off: 4, align: Num(4), temp: false, body: &[
                            Single { off: 4, load: 3 },
                        ] },
                    ] },
                ]),
                IfNonZero(0, &[
                    Reuse { off: 0, temp: false, body: &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 116, count: Num(1) },
                        ] },
                    ] },
                ]),
                IfNonZero(8, &[
                    Reuse { off: 8, temp: false, body: &[
                        Alloc { off: 8, align: Num(4), temp: false, body: &[
                            Single { off: 8, load: 4 },
                        ] },
                    ] },
                ]),
                IfNonZero(20, &[
                    Alloc { off: 20, align: Num(4), temp: false, body: &[
                        Array { off: 20, deref: true, func: 1, start: true, count: Bin(BinOp::Add, &Bin(BinOp::Add, &Var { var: 1, steps: &[(12, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned }, &Var { var: 1, steps: &[(13, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned }), &Var { var: 1, steps: &[(14, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned }) },
                    ] },
                ]),
            ] },
            LoadFn { name: "MaterialShaderArgument", size: 12, start: StartLoad::Full, var: 8, body: &[
                Embedded { off: 8, load: 9, start: false },
            ] },
            LoadFn { name: "MaterialVertexShader", size: 16, start: StartLoad::Full, var: 2, body: &[
                XString(0),
                Embedded { off: 4, load: 5, start: false },
            ] },
            LoadFn { name: "MaterialPixelShader", size: 16, start: StartLoad::Full, var: 5, body: &[
                XString(0),
                Embedded { off: 4, load: 7, start: false },
            ] },
            LoadFn { name: "MaterialVertexShaderProgram", size: 12, start: StartLoad::Full, var: 3, body: &[
                Embedded { off: 4, load: 6, start: false },
            ] },
            LoadFn { name: "GfxVertexShaderLoadDef", size: 8, start: StartLoad::Full, var: 4, body: &[
                IfNonZero(0, &[
                    Alloc { off: 0, align: Num(1), temp: false, body: &[
                        Raw { off: 0, deref: true, elem: 1, count: Var { var: 4, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "MaterialPixelShaderProgram", size: 12, start: StartLoad::Full, var: 6, body: &[
                Embedded { off: 4, load: 8, start: false },
            ] },
            LoadFn { name: "GfxPixelShaderLoadDef", size: 8, start: StartLoad::Full, var: 7, body: &[
                IfNonZero(0, &[
                    Alloc { off: 0, align: Num(1), temp: false, body: &[
                        Raw { off: 0, deref: true, elem: 1, count: Var { var: 7, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "MaterialArgumentDef", size: 4, start: StartLoad::Full, var: 9, body: &[
                Chain(&[(Some(Bin(BinOp::LogicOr, &Bin(BinOp::Eq, &Var { var: 8, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Signed }, &Num(1)), &Bin(BinOp::Eq, &Var { var: 8, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Signed }, &Num(7)))), &[
                    IfNonZero(0, &[
                        Reuse { off: 0, temp: false, body: &[
                            Alloc { off: 0, align: Num(4), temp: false, body: &[
                                Raw { off: 0, deref: true, elem: 16, count: Num(1) },
                            ] },
                        ] },
                    ]),
                ])]),
            ] },
            LoadFn { name: "MaterialTechniqueSet", size: 152, start: StartLoad::Full, var: 10, body: &[
                Push(5),
                XString(0),
                PtrArray { off: 8, deref: false, func: 0, start: false, count: Num(36) },
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 24, load: 1 },
            ArrayFn { size: 12, load: 2 },
        ],
        ptr_arrays: &[
            PtrArrayFn { size: 32, load: Some(0), reusable: true, asset: None, align: Num(4) },
        ],
    },
    AssetSchema {
        name: "MemoryBlock",
        root: 1, root_in_temp: true, root_align: Num(4), var_count: 2,
        loads: &[
            LoadFn { name: "MemoryBlockData", size: 4, start: StartLoad::Full, var: 0, body: &[
                Chain(&[(Some(Var { var: 1, steps: &[(4, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned }), &[
                    Block(1, &[
                        IfNonZero(0, &[
                            Alloc { off: 0, align: Var { var: 1, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }, temp: false, body: &[
                                Raw { off: 0, deref: true, elem: 1, count: Var { var: 1, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                            ] },
                        ]),
                    ]),
                ]), (Some(Var { var: 1, steps: &[(5, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned }), &[
                    Block(2, &[
                        IfNonZero(0, &[
                            Alloc { off: 0, align: Var { var: 1, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }, temp: false, body: &[
                                Raw { off: 0, deref: true, elem: 1, count: Var { var: 1, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                            ] },
                        ]),
                    ]),
                ]), (Some(Var { var: 1, steps: &[(6, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned }), &[
                    Block(7, &[
                        IfNonZero(0, &[
                            Alloc { off: 0, align: Var { var: 1, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned }, temp: false, body: &[
                                Raw { off: 0, deref: true, elem: 1, count: Var { var: 1, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                            ] },
                        ]),
                    ]),
                ])]),
            ] },
            LoadFn { name: "MemoryBlock", size: 20, start: StartLoad::Full, var: 1, body: &[
                Push(5),
                XString(0),
                Embedded { off: 16, load: 0, start: false },
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "menuDef_t",
        root: 28, root_in_temp: true, root_align: Num(8), var_count: 29,
        loads: &[
            LoadFn { name: "itemDef_s", size: 272, start: StartLoad::Full, var: 10, body: &[
                Embedded { off: 0, load: 5, start: false },
                XString(176),
                XString(180),
                XString(184),
                XString(188),
                Embedded { off: 196, load: 14, start: false },
                IfNonZero(204, &[
                    Alloc { off: 204, align: Num(4), temp: false, body: &[
                        Single { off: 204, load: 15 },
                    ] },
                ]),
                Embedded { off: 208, load: 9, start: false },
                Embedded { off: 240, load: 9, start: false },
                IfNonZero(260, &[
                    Alloc { off: 260, align: Num(4), temp: false, body: &[
                        Single { off: 260, load: 6 },
                    ] },
                ]),
                IfNonZero(264, &[
                    Alloc { off: 264, align: Num(4), temp: false, body: &[
                        Single { off: 264, load: 16 },
                    ] },
                ]),
            ] },
            LoadFn { name: "animParamsDef_t", size: 108, start: StartLoad::Full, var: 27, body: &[
                XString(0),
                IfNonZero(104, &[
                    Alloc { off: 104, align: Num(4), temp: false, body: &[
                        Single { off: 104, load: 6 },
                    ] },
                ]),
            ] },
            LoadFn { name: "expressionRpn", size: 12, start: StartLoad::Full, var: 5, body: &[
                Embedded { off: 4, load: 10, start: false },
            ] },
            LoadFn { name: "MenuRow", size: 24, start: StartLoad::Full, var: 18, body: &[
                IfNonZero(0, &[
                    Alloc { off: 0, align: Num(4), temp: false, body: &[
                        Array { off: 0, deref: true, func: 2, start: true, count: Var { var: 17, steps: &[(28, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(1), temp: false, body: &[
                        Raw { off: 4, deref: true, elem: 1, count: Num(32) },
                    ] },
                ]),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(1), temp: false, body: &[
                        Raw { off: 8, deref: true, elem: 1, count: Num(32) },
                    ] },
                ]),
            ] },
            LoadFn { name: "MenuCell", size: 12, start: StartLoad::Full, var: 19, body: &[
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(1), temp: false, body: &[
                        Raw { off: 8, deref: true, elem: 1, count: Var { var: 19, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "windowDef_t", size: 164, start: StartLoad::Full, var: 0, body: &[
                XString(0),
                XString(52),
                IfNonZero(160, &[
                    AssetLoad { off: 160, asset: 22 },
                ]),
            ] },
            LoadFn { name: "GenericEventHandler", size: 12, start: StartLoad::Full, var: 1, body: &[
                XString(0),
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(4), temp: false, body: &[
                        Single { off: 4, load: 7 },
                    ] },
                ]),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Single { off: 8, load: 6 },
                    ] },
                ]),
            ] },
            LoadFn { name: "GenericEventScript", size: 44, start: StartLoad::Full, var: 2, body: &[
                IfNonZero(0, &[
                    Alloc { off: 0, align: Num(4), temp: false, body: &[
                        Single { off: 0, load: 8 },
                    ] },
                ]),
                Embedded { off: 4, load: 9, start: false },
                XString(28),
                IfNonZero(40, &[
                    Alloc { off: 40, align: Num(4), temp: false, body: &[
                        Single { off: 40, load: 7 },
                    ] },
                ]),
            ] },
            LoadFn { name: "ScriptCondition", size: 16, start: StartLoad::Full, var: 3, body: &[
                IfNonZero(12, &[
                    Alloc { off: 12, align: Num(4), temp: false, body: &[
                        Single { off: 12, load: 8 },
                    ] },
                ]),
            ] },
            LoadFn { name: "ExpressionStatement", size: 16, start: StartLoad::Full, var: 4, body: &[
                XString(0),
                IfNonZero(12, &[
                    Reuse { off: 12, temp: false, body: &[
                        Alloc { off: 12, align: Num(4), temp: false, body: &[
                            Array { off: 12, deref: true, func: 0, start: true, count: Var { var: 4, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "expressionRpnDataUnion", size: 8, start: StartLoad::Full, var: 6, body: &[
                Chain(&[(Some(Bin(BinOp::Eq, &Var { var: 5, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(0))), &[
                    Embedded { off: 0, load: 11, start: false },
                ])]),
            ] },
            LoadFn { name: "Operand", size: 8, start: StartLoad::Full, var: 7, body: &[
                Embedded { off: 4, load: 12, start: false },
            ] },
            LoadFn { name: "operandInternalDataUnion", size: 4, start: StartLoad::Full, var: 8, body: &[
                Chain(&[(Some(Bin(BinOp::Eq, &Var { var: 7, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(2))), &[
                    XString(0),
                ])]),
            ] },
            LoadFn { name: "ItemKeyHandler", size: 12, start: StartLoad::Full, var: 9, body: &[
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(4), temp: false, body: &[
                        Single { off: 4, load: 7 },
                    ] },
                ]),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Single { off: 8, load: 13 },
                    ] },
                ]),
            ] },
            LoadFn { name: "itemDefData_t", size: 4, start: StartLoad::Full, var: 11, body: &[
                Chain(&[(Some(Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(1)), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(3))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(4))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(5))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(7))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(8))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(9))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(10))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(11))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(12))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(13))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(14))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(15))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(16))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(18))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(20))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(22)))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Single { off: 0, load: 17 },
                        ] },
                    ]),
                ]), (Some(Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(2))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Single { off: 0, load: 18 },
                        ] },
                    ]),
                ]), (Some(Bin(BinOp::LogicOr, &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(19)), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(21)))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Single { off: 0, load: 19 },
                        ] },
                    ]),
                ]), (Some(Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(6))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Single { off: 0, load: 20 },
                        ] },
                    ]),
                ])]),
            ] },
            LoadFn { name: "rectData_s", size: 64, start: StartLoad::Full, var: 25, body: &[
                Embedded { off: 0, load: 9, start: false },
                Embedded { off: 16, load: 9, start: false },
                Embedded { off: 32, load: 9, start: false },
                Embedded { off: 48, load: 9, start: false },
            ] },
            LoadFn { name: "UIAnimInfo", size: 236, start: StartLoad::Full, var: 26, body: &[
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(4), temp: false, body: &[
                        PtrArray { off: 4, deref: true, func: 1, start: true, count: Var { var: 26, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "textDef_s", size: 140, start: StartLoad::Full, var: 12, body: &[
                XString(128),
                IfNonZero(132, &[
                    Alloc { off: 132, align: Num(4), temp: false, body: &[
                        Single { off: 132, load: 21 },
                    ] },
                ]),
                Embedded { off: 136, load: 22, start: false },
            ] },
            LoadFn { name: "imageDef_s", size: 16, start: StartLoad::Full, var: 23, body: &[
                Embedded { off: 0, load: 9, start: false },
            ] },
            LoadFn { name: "focusItemDef_s", size: 24, start: StartLoad::Full, var: 15, body: &[
                XString(0),
                XString(4),
                XString(8),
                XString(12),
                IfNonZero(16, &[
                    Alloc { off: 16, align: Num(4), temp: false, body: &[
                        Single { off: 16, load: 13 },
                    ] },
                ]),
                Embedded { off: 20, load: 23, start: false },
            ] },
            LoadFn { name: "ownerDrawDef_s", size: 16, start: StartLoad::Full, var: 24, body: &[
                Embedded { off: 0, load: 9, start: false },
            ] },
            LoadFn { name: "textExp_s", size: 16, start: StartLoad::Full, var: 13, body: &[
                Embedded { off: 0, load: 9, start: false },
            ] },
            LoadFn { name: "textDefData_t", size: 4, start: StartLoad::Full, var: 14, body: &[
                Chain(&[(Some(Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(3)), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(4))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(5))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(7))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(8))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(9))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(10))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(11))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(12))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(13))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(14))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(16))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(20))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(21))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(22))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(30)))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Single { off: 0, load: 19 },
                        ] },
                    ]),
                ]), (Some(Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(15))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 8, count: Num(1) },
                        ] },
                    ]),
                ])]),
            ] },
            LoadFn { name: "focusDefData_t", size: 4, start: StartLoad::Full, var: 16, body: &[
                Chain(&[(Some(Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(4))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Single { off: 0, load: 24 },
                        ] },
                    ]),
                ]), (Some(Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(10))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Single { off: 0, load: 25 },
                        ] },
                    ]),
                ]), (Some(Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(22))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Single { off: 0, load: 26 },
                        ] },
                    ]),
                ]), (Some(Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::LogicOr, &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(5)), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(7))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(8))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(9))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(12))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(13))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(14))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(16))), &Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(30)))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 36, count: Num(1) },
                        ] },
                    ]),
                ]), (Some(Bin(BinOp::Eq, &Var { var: 10, steps: &[(164, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(11))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Single { off: 0, load: 27 },
                        ] },
                    ]),
                ])]),
            ] },
            LoadFn { name: "listBoxDef_s", size: 668, start: StartLoad::Full, var: 17, body: &[
                IfNonZero(640, &[
                    AssetLoad { off: 640, asset: 22 },
                ]),
                IfNonZero(644, &[
                    AssetLoad { off: 644, asset: 22 },
                ]),
                IfNonZero(648, &[
                    AssetLoad { off: 648, asset: 22 },
                ]),
                IfNonZero(656, &[
                    Alloc { off: 656, align: Num(4), temp: false, body: &[
                        Array { off: 656, deref: true, func: 1, start: true, count: Var { var: 17, steps: &[(660, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "multiDef_s", size: 396, start: StartLoad::Full, var: 20, body: &[
                XStringArray { off: 0, deref: false, start: false, count: Num(32) },
                XStringArray { off: 128, deref: false, start: false, count: Num(32) },
            ] },
            LoadFn { name: "profileMultiDef_s", size: 396, start: StartLoad::Full, var: 21, body: &[
                XStringArray { off: 0, deref: false, start: false, count: Num(32) },
                XStringArray { off: 128, deref: false, start: false, count: Num(32) },
            ] },
            LoadFn { name: "enumDvarDef_s", size: 4, start: StartLoad::Full, var: 22, body: &[
                XString(0),
            ] },
            LoadFn { name: "menuDef_t", size: 400, start: StartLoad::Full, var: 28, body: &[
                Push(5),
                Embedded { off: 0, load: 5, start: false },
                XString(164),
                IfNonZero(268, &[
                    Alloc { off: 268, align: Num(4), temp: false, body: &[
                        Single { off: 268, load: 6 },
                    ] },
                ]),
                IfNonZero(272, &[
                    Alloc { off: 272, align: Num(4), temp: false, body: &[
                        Single { off: 272, load: 13 },
                    ] },
                ]),
                Embedded { off: 276, load: 9, start: false },
                XString(312),
                XString(316),
                Embedded { off: 360, load: 9, start: false },
                Embedded { off: 376, load: 9, start: false },
                IfNonZero(392, &[
                    Alloc { off: 392, align: Num(4), temp: false, body: &[
                        PtrArray { off: 392, deref: true, func: 0, start: true, count: Var { var: 28, steps: &[(176, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 12, load: 2 },
            ArrayFn { size: 24, load: 3 },
            ArrayFn { size: 12, load: 4 },
        ],
        ptr_arrays: &[
            PtrArrayFn { size: 272, load: Some(0), reusable: false, asset: None, align: Num(8) },
            PtrArrayFn { size: 108, load: Some(1), reusable: false, asset: None, align: Num(4) },
        ],
    },
    AssetSchema {
        name: "MenuList",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "MenuList", size: 12, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        PtrArray { off: 8, deref: true, func: 0, start: true, count: Var { var: 0, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
            PtrArrayFn { size: 400, load: None, reusable: false, asset: Some(25), align: Num(8) },
        ],
    },
    AssetSchema {
        name: "PhysConstraints",
        root: 1, root_in_temp: true, root_align: Num(4), var_count: 2,
        loads: &[
            LoadFn { name: "PhysConstraint", size: 168, start: StartLoad::Full, var: 0, body: &[
                XString(20),
                XString(36),
                IfNonZero(140, &[
                    AssetLoad { off: 140, asset: 22 },
                ]),
            ] },
            LoadFn { name: "PhysConstraints", size: 2696, start: StartLoad::Full, var: 1, body: &[
                Push(5),
                XString(0),
                Array { off: 8, deref: false, func: 0, start: false, count: Num(16) },
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 168, load: 0 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "PhysPreset",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "PhysPreset", size: 84, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                XString(28),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "Qdb",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "Qdb", size: 12, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(32), temp: false, body: &[
                        Raw { off: 8, deref: true, elem: 1, count: Bin(BinOp::Add, &Var { var: 0, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(1)) },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "RawFile",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "RawFile", size: 12, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(16), temp: false, body: &[
                        Raw { off: 8, deref: true, elem: 1, count: Bin(BinOp::Add, &Var { var: 0, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(1)) },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "ScriptParseTree",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "ScriptParseTree", size: 12, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(32), temp: false, body: &[
                        Raw { off: 8, deref: true, elem: 1, count: Bin(BinOp::Add, &Var { var: 0, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(1)) },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "SkinnedVertsDef",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "SkinnedVertsDef", size: 8, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "Slug",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "Slug", size: 12, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(32), temp: false, body: &[
                        Raw { off: 8, deref: true, elem: 1, count: Bin(BinOp::Add, &Var { var: 0, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(1)) },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "SndBank",
        root: 5, root_in_temp: true, root_align: Num(4), var_count: 6,
        loads: &[
            LoadFn { name: "SndAliasList", size: 20, start: StartLoad::Full, var: 0, body: &[
                XString(0),
                IfNonZero(8, &[
                    Reuse { off: 8, temp: false, body: &[
                        Alloc { off: 8, align: Num(4), temp: false, body: &[
                            Array { off: 8, deref: true, func: 1, start: true, count: Var { var: 0, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "SndAlias", size: 96, start: StartLoad::Full, var: 1, body: &[
                XString(0),
                XString(8),
                XString(12),
                XString(20),
            ] },
            LoadFn { name: "SndDuck", size: 76, start: StartLoad::Full, var: 2, body: &[
                IfNonZero(64, &[
                    Alloc { off: 64, align: Num(16), temp: false, body: &[
                        Raw { off: 64, deref: true, elem: 4, count: Num(32) },
                    ] },
                ]),
                IfNonZero(68, &[
                    Alloc { off: 68, align: Num(16), temp: false, body: &[
                        Raw { off: 68, deref: true, elem: 4, count: Num(32) },
                    ] },
                ]),
            ] },
            LoadFn { name: "SndRuntimeAssetBank", size: 2338, start: StartLoad::Full, var: 3, body: &[
                XString(0),
                XString(4),
            ] },
            LoadFn { name: "SndLoadedAssets", size: 28, start: StartLoad::Full, var: 4, body: &[
                XString(0),
                XString(4),
                IfNonZero(16, &[
                    Alloc { off: 16, align: Num(4), temp: false, body: &[
                        Raw { off: 16, deref: true, elem: 20, count: Var { var: 4, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(24, &[
                    Alloc { off: 24, align: Num(2048), temp: false, body: &[
                        Raw { off: 24, deref: true, elem: 1, count: Var { var: 4, steps: &[(20, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "SndBank", size: 4756, start: StartLoad::Full, var: 5, body: &[
                Push(5),
                XString(0),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Array { off: 8, deref: true, func: 0, start: true, count: Var { var: 5, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(12, &[
                    Alloc { off: 12, align: Num(4), temp: false, body: &[
                        Raw { off: 12, deref: true, elem: 4, count: Var { var: 5, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(20, &[
                    Alloc { off: 20, align: Num(4), temp: false, body: &[
                        Raw { off: 20, deref: true, elem: 100, count: Var { var: 5, steps: &[(16, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(28, &[
                    Alloc { off: 28, align: Num(4), temp: false, body: &[
                        Array { off: 28, deref: true, func: 2, start: true, count: Var { var: 5, steps: &[(24, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Embedded { off: 32, load: 3, start: false },
                Embedded { off: 2370, load: 3, start: false },
                Embedded { off: 4708, load: 4, start: false },
                IfNonZero(4740, &[
                    Alloc { off: 4740, align: Num(4), temp: false, body: &[
                        Raw { off: 4740, deref: true, elem: 8, count: Var { var: 5, steps: &[(4736, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 20, load: 0 },
            ArrayFn { size: 96, load: 1 },
            ArrayFn { size: 76, load: 2 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "SndDriverGlobals",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "SndDriverGlobals", size: 68, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Raw { off: 8, deref: true, elem: 80, count: Var { var: 0, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(16, &[
                    Alloc { off: 16, align: Num(4), temp: false, body: &[
                        Raw { off: 16, deref: true, elem: 100, count: Var { var: 0, steps: &[(12, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(24, &[
                    Alloc { off: 24, align: Num(4), temp: false, body: &[
                        Raw { off: 24, deref: true, elem: 60, count: Var { var: 0, steps: &[(20, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(32, &[
                    Alloc { off: 32, align: Num(4), temp: false, body: &[
                        Raw { off: 32, deref: true, elem: 36, count: Var { var: 0, steps: &[(28, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(40, &[
                    Alloc { off: 40, align: Num(4), temp: false, body: &[
                        Raw { off: 40, deref: true, elem: 36, count: Var { var: 0, steps: &[(36, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(48, &[
                    Alloc { off: 48, align: Num(4), temp: false, body: &[
                        Raw { off: 48, deref: true, elem: 240, count: Var { var: 0, steps: &[(44, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(56, &[
                    Alloc { off: 56, align: Num(4), temp: false, body: &[
                        Raw { off: 56, deref: true, elem: 60, count: Var { var: 0, steps: &[(52, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(64, &[
                    Alloc { off: 64, align: Num(4), temp: false, body: &[
                        Raw { off: 64, deref: true, elem: 100, count: Var { var: 0, steps: &[(60, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "SndPatch",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "SndPatch", size: 12, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Raw { off: 8, deref: true, elem: 4, count: Var { var: 0, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "StringTable",
        root: 1, root_in_temp: true, root_align: Num(4), var_count: 2,
        loads: &[
            LoadFn { name: "StringTableCell", size: 8, start: StartLoad::Full, var: 0, body: &[
                XString(0),
            ] },
            LoadFn { name: "StringTable", size: 20, start: StartLoad::Full, var: 1, body: &[
                Push(5),
                XString(0),
                IfNonZero(12, &[
                    Alloc { off: 12, align: Num(4), temp: false, body: &[
                        Array { off: 12, deref: true, func: 0, start: true, count: Bin(BinOp::Mul, &Var { var: 1, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Var { var: 1, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Signed }) },
                    ] },
                ]),
                IfNonZero(16, &[
                    Alloc { off: 16, align: Num(2), temp: false, body: &[
                        Raw { off: 16, deref: true, elem: 2, count: Bin(BinOp::Mul, &Var { var: 1, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Var { var: 1, steps: &[(8, false)], indices: &[], size: 4, kind: ScalarKind::Signed }) },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 8, load: 0 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "TracerDef",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "TracerDef", size: 128, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                IfNonZero(8, &[
                    AssetLoad { off: 8, asset: 22 },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "VehicleDef",
        root: 4, root_in_temp: true, root_align: Num(4), var_count: 5,
        loads: &[
            LoadFn { name: "VehicleDriveBySound", size: 12, start: StartLoad::Full, var: 1, body: &[
                XString(4),
            ] },
            LoadFn { name: "VehicleEngineSound", size: 28, start: StartLoad::Full, var: 3, body: &[
                XString(0),
            ] },
            LoadFn { name: "VehicleParameter", size: 252, start: StartLoad::Full, var: 0, body: &[
                XString(116),
            ] },
            LoadFn { name: "VehicleEngine", size: 456, start: StartLoad::Full, var: 2, body: &[
                Array { off: 48, deref: false, func: 1, start: false, count: Num(5) },
                Array { off: 188, deref: false, func: 1, start: false, count: Num(5) },
            ] },
            LoadFn { name: "VehicleDef", size: 2604, start: StartLoad::Full, var: 4, body: &[
                Push(5),
                XString(0),
                XString(364),
                XStringArray { off: 412, deref: false, start: false, count: Num(4) },
                XStringArray { off: 664, deref: false, start: false, count: Num(2) },
                XStringArray { off: 680, deref: false, start: false, count: Num(3) },
                XString(700),
                XString(712),
                PtrArray { off: 748, deref: false, func: 0, start: false, count: Num(4) },
                PtrArray { off: 772, deref: false, func: 0, start: false, count: Num(4) },
                IfNonZero(804, &[
                    AssetLoad { off: 804, asset: 46 },
                ]),
                IfNonZero(808, &[
                    AssetLoad { off: 808, asset: 46 },
                ]),
                IfNonZero(812, &[
                    AssetLoad { off: 812, asset: 46 },
                ]),
                IfNonZero(816, &[
                    AssetLoad { off: 816, asset: 46 },
                ]),
                IfNonZero(824, &[
                    AssetLoad { off: 824, asset: 10 },
                ]),
                PtrArray { off: 832, deref: false, func: 1, start: false, count: Num(32) },
                IfNonZero(960, &[
                    AssetLoad { off: 960, asset: 10 },
                ]),
                XString(968),
                PtrArray { off: 972, deref: false, func: 1, start: false, count: Num(4) },
                IfNonZero(996, &[
                    AssetLoad { off: 996, asset: 10 },
                ]),
                IfNonZero(1004, &[
                    AssetLoad { off: 1004, asset: 10 },
                ]),
                XString(1024),
                XString(1028),
                XString(1044),
                XString(1104),
                IfNonZero(1108, &[
                    AssetLoad { off: 1108, asset: 22 },
                ]),
                XString(1112),
                XString(1120),
                XString(1128),
                XString(1136),
                XString(1144),
                XString(1152),
                XString(1160),
                XString(1168),
                XString(1176),
                XString(1184),
                XString(1192),
                Embedded { off: 1340, load: 2, start: false },
                Array { off: 1600, deref: false, func: 0, start: false, count: Num(40) },
                Embedded { off: 2088, load: 3, start: false },
                XString(2576),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 12, load: 0 },
            ArrayFn { size: 28, load: 1 },
        ],
        ptr_arrays: &[
            PtrArrayFn { size: 248, load: None, reusable: false, asset: Some(46), align: Num(4) },
            PtrArrayFn { size: 76, load: None, reusable: false, asset: Some(10), align: Num(4) },
        ],
    },
    AssetSchema {
        name: "WeaponAttachment",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "WeaponAttachment", size: 284, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                XString(4),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "WeaponAttachmentUnique",
        root: 0, root_in_temp: true, root_align: Num(4), var_count: 1,
        loads: &[
            LoadFn { name: "WeaponAttachmentUnique", size: 424, start: StartLoad::Full, var: 0, body: &[
                Push(5),
                XString(0),
                XString(20),
                XString(28),
                IfNonZero(36, &[
                    Reuse { off: 36, temp: false, body: &[
                        Alloc { off: 36, align: Num(2), temp: false, body: &[
                            Raw { off: 36, deref: true, elem: 2, count: Num(32) },
                        ] },
                    ] },
                ]),
                IfNonZero(40, &[
                    AssetLoad { off: 40, asset: 46 },
                ]),
                IfNonZero(44, &[
                    AssetLoad { off: 44, asset: 46 },
                ]),
                IfNonZero(48, &[
                    AssetLoad { off: 48, asset: 46 },
                ]),
                IfNonZero(52, &[
                    AssetLoad { off: 52, asset: 46 },
                ]),
                IfNonZero(56, &[
                    AssetLoad { off: 56, asset: 46 },
                ]),
                XString(60),
                XString(64),
                IfNonZero(164, &[
                    AssetLoad { off: 164, asset: 42 },
                ]),
                IfNonZero(196, &[
                    AssetLoad { off: 196, asset: 22 },
                ]),
                IfNonZero(200, &[
                    AssetLoad { off: 200, asset: 22 },
                ]),
                IfNonZero(232, &[
                    Reuse { off: 232, temp: false, body: &[
                        Alloc { off: 232, align: Num(4), temp: false, body: &[
                            XStringArray { off: 232, deref: true, start: true, count: Num(88) },
                        ] },
                    ] },
                ]),
                IfNonZero(248, &[
                    Reuse { off: 248, temp: false, body: &[
                        Alloc { off: 248, align: Num(4), temp: false, body: &[
                            Raw { off: 248, deref: true, elem: 4, count: Num(21) },
                        ] },
                    ] },
                ]),
                XString(256),
                XString(260),
                XString(264),
                XString(268),
                XString(272),
                XString(276),
                XString(280),
                XString(284),
                XString(288),
                XString(292),
                XString(296),
                XString(300),
                XString(304),
                XString(308),
                IfNonZero(316, &[
                    AssetLoad { off: 316, asset: 10 },
                ]),
                IfNonZero(320, &[
                    AssetLoad { off: 320, asset: 10 },
                ]),
                IfNonZero(324, &[
                    AssetLoad { off: 324, asset: 38 },
                ]),
                IfNonZero(328, &[
                    AssetLoad { off: 328, asset: 38 },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "WeaponCamo",
        root: 3, root_in_temp: true, root_align: Num(4), var_count: 4,
        loads: &[
            LoadFn { name: "WeaponCamoSet", size: 20, start: StartLoad::Full, var: 0, body: &[
                IfNonZero(0, &[
                    AssetLoad { off: 0, asset: 14 },
                ]),
                IfNonZero(4, &[
                    AssetLoad { off: 4, asset: 14 },
                ]),
            ] },
            LoadFn { name: "WeaponCamoMaterialSet", size: 8, start: StartLoad::Full, var: 1, body: &[
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(4), temp: false, body: &[
                        Array { off: 4, deref: true, func: 2, start: true, count: Var { var: 1, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "WeaponCamoMaterial", size: 44, start: StartLoad::Full, var: 2, body: &[
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(4), temp: false, body: &[
                        PtrArray { off: 4, deref: true, func: 0, start: true, count: Var { var: 2, steps: &[(2, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        PtrArray { off: 8, deref: true, func: 0, start: true, count: Var { var: 2, steps: &[(2, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "WeaponCamo", size: 28, start: StartLoad::Full, var: 3, body: &[
                Push(5),
                XString(0),
                IfNonZero(4, &[
                    AssetLoad { off: 4, asset: 14 },
                ]),
                IfNonZero(8, &[
                    AssetLoad { off: 8, asset: 14 },
                ]),
                IfNonZero(12, &[
                    Alloc { off: 12, align: Num(4), temp: false, body: &[
                        Array { off: 12, deref: true, func: 0, start: true, count: Var { var: 3, steps: &[(16, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(20, &[
                    Alloc { off: 20, align: Num(4), temp: false, body: &[
                        Array { off: 20, deref: true, func: 1, start: true, count: Var { var: 3, steps: &[(24, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 20, load: 0 },
            ArrayFn { size: 8, load: 1 },
            ArrayFn { size: 44, load: 2 },
        ],
        ptr_arrays: &[
            PtrArrayFn { size: 112, load: None, reusable: false, asset: Some(22), align: Num(4) },
        ],
    },
    AssetSchema {
        name: "WeaponVariantDef",
        root: 2, root_in_temp: true, root_align: Num(4), var_count: 3,
        loads: &[
            LoadFn { name: "WeaponDef", size: 2448, start: StartLoad::Full, var: 0, body: &[
                XString(0),
                IfNonZero(4, &[
                    Reuse { off: 4, temp: false, body: &[
                        Alloc { off: 4, align: Num(4), temp: false, body: &[
                            PtrArray { off: 4, deref: true, func: 0, start: true, count: Num(16) },
                        ] },
                    ] },
                ]),
                IfNonZero(8, &[
                    AssetLoad { off: 8, asset: 46 },
                ]),
                XString(12),
                IfNonZero(16, &[
                    Reuse { off: 16, temp: false, body: &[
                        Alloc { off: 16, align: Num(2), temp: false, body: &[
                            Raw { off: 16, deref: true, elem: 2, count: Num(20) },
                        ] },
                    ] },
                ]),
                IfNonZero(20, &[
                    Reuse { off: 20, temp: false, body: &[
                        Alloc { off: 20, align: Num(2), temp: false, body: &[
                            Raw { off: 20, deref: true, elem: 2, count: Num(20) },
                        ] },
                    ] },
                ]),
                XString(64),
                IfNonZero(108, &[
                    AssetLoad { off: 108, asset: 10 },
                ]),
                IfNonZero(112, &[
                    AssetLoad { off: 112, asset: 10 },
                ]),
                IfNonZero(116, &[
                    AssetLoad { off: 116, asset: 10 },
                ]),
                XString(148),
                XString(152),
                XString(156),
                XString(160),
                XString(164),
                XString(168),
                XString(172),
                XString(176),
                XString(180),
                XString(184),
                XString(188),
                XString(192),
                XString(196),
                XString(200),
                XString(204),
                XString(208),
                XString(212),
                XString(216),
                XString(220),
                XString(224),
                XString(228),
                XString(232),
                XString(236),
                XString(240),
                XString(244),
                XString(248),
                XString(252),
                XString(256),
                XString(260),
                XString(264),
                XString(268),
                XString(272),
                XString(276),
                XString(280),
                XString(284),
                XString(288),
                XString(292),
                XString(296),
                XString(300),
                XString(304),
                XString(308),
                XString(312),
                XString(316),
                XString(320),
                XString(324),
                XString(328),
                XString(332),
                XString(336),
                XString(340),
                XString(344),
                XString(348),
                XString(352),
                XString(356),
                XString(360),
                XString(364),
                XString(368),
                XString(372),
                XString(376),
                XString(380),
                XString(384),
                XString(388),
                XString(392),
                XString(396),
                XString(400),
                XString(404),
                XString(408),
                XString(412),
                XString(416),
                XString(420),
                XString(424),
                XString(428),
                XString(432),
                IfNonZero(436, &[
                    Reuse { off: 436, temp: false, body: &[
                        Alloc { off: 436, align: Num(4), temp: false, body: &[
                            XStringArray { off: 436, deref: true, start: true, count: Num(32) },
                        ] },
                    ] },
                ]),
                XString(440),
                XString(444),
                XString(448),
                IfNonZero(464, &[
                    AssetLoad { off: 464, asset: 10 },
                ]),
                IfNonZero(468, &[
                    AssetLoad { off: 468, asset: 10 },
                ]),
                IfNonZero(472, &[
                    AssetLoad { off: 472, asset: 10 },
                ]),
                IfNonZero(476, &[
                    AssetLoad { off: 476, asset: 10 },
                ]),
                IfNonZero(528, &[
                    AssetLoad { off: 528, asset: 22 },
                ]),
                IfNonZero(532, &[
                    AssetLoad { off: 532, asset: 22 },
                ]),
                IfNonZero(916, &[
                    Reuse { off: 916, temp: false, body: &[
                        Alloc { off: 916, align: Num(4), temp: false, body: &[
                            PtrArray { off: 916, deref: true, func: 0, start: true, count: Num(16) },
                        ] },
                    ] },
                ]),
                IfNonZero(920, &[
                    AssetLoad { off: 920, asset: 46 },
                ]),
                IfNonZero(924, &[
                    AssetLoad { off: 924, asset: 46 },
                ]),
                IfNonZero(928, &[
                    AssetLoad { off: 928, asset: 46 },
                ]),
                IfNonZero(932, &[
                    AssetLoad { off: 932, asset: 46 },
                ]),
                IfNonZero(936, &[
                    AssetLoad { off: 936, asset: 22 },
                ]),
                IfNonZero(940, &[
                    AssetLoad { off: 940, asset: 22 },
                ]),
                IfNonZero(956, &[
                    AssetLoad { off: 956, asset: 22 },
                ]),
                XString(980),
                XString(1100),
                XString(1104),
                XString(1108),
                XString(1112),
                XString(1116),
                XString(1120),
                XString(1388),
                IfNonZero(1632, &[
                    AssetLoad { off: 1632, asset: 22 },
                ]),
                IfNonZero(948, &[
                    AssetLoad { off: 948, asset: 22 },
                ]),
                XString(1652),
                XString(1656),
                IfNonZero(1768, &[
                    AssetLoad { off: 1768, asset: 46 },
                ]),
                IfNonZero(1776, &[
                    AssetLoad { off: 1776, asset: 10 },
                ]),
                IfNonZero(1784, &[
                    AssetLoad { off: 1784, asset: 10 },
                ]),
                IfNonZero(1792, &[
                    AssetLoad { off: 1792, asset: 10 },
                ]),
                IfNonZero(1800, &[
                    AssetLoad { off: 1800, asset: 10 },
                ]),
                IfNonZero(1808, &[
                    AssetLoad { off: 1808, asset: 10 },
                ]),
                IfNonZero(1816, &[
                    AssetLoad { off: 1816, asset: 10 },
                ]),
                XString(1820),
                XString(1824),
                XString(1828),
                XString(1832),
                IfNonZero(1880, &[
                    Reuse { off: 1880, temp: false, body: &[
                        Alloc { off: 1880, align: Num(4), temp: false, body: &[
                            Raw { off: 1880, deref: true, elem: 4, count: Num(32) },
                        ] },
                    ] },
                ]),
                IfNonZero(1884, &[
                    Reuse { off: 1884, temp: false, body: &[
                        Alloc { off: 1884, align: Num(4), temp: false, body: &[
                            Raw { off: 1884, deref: true, elem: 4, count: Num(32) },
                        ] },
                    ] },
                ]),
                IfNonZero(1888, &[
                    AssetLoad { off: 1888, asset: 10 },
                ]),
                IfNonZero(1916, &[
                    AssetLoad { off: 1916, asset: 10 },
                ]),
                XString(1920),
                XString(2124),
                IfNonZero(2132, &[
                    Reuse { off: 2132, temp: false, body: &[
                        Alloc { off: 2132, align: Num(4), temp: false, body: &[
                            Raw { off: 2132, deref: true, elem: 8, count: Var { var: 0, steps: &[(2148, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ] },
                ]),
                IfNonZero(2140, &[
                    Reuse { off: 2140, temp: false, body: &[
                        Alloc { off: 2140, align: Num(4), temp: false, body: &[
                            Raw { off: 2140, deref: true, elem: 8, count: Var { var: 0, steps: &[(2148, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ] },
                ]),
                XString(2128),
                IfNonZero(2136, &[
                    Reuse { off: 2136, temp: false, body: &[
                        Alloc { off: 2136, align: Num(4), temp: false, body: &[
                            Raw { off: 2136, deref: true, elem: 8, count: Var { var: 0, steps: &[(2152, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ] },
                ]),
                IfNonZero(2144, &[
                    Reuse { off: 2144, temp: false, body: &[
                        Alloc { off: 2144, align: Num(4), temp: false, body: &[
                            Raw { off: 2144, deref: true, elem: 8, count: Var { var: 0, steps: &[(2152, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                        ] },
                    ] },
                ]),
                XString(2236),
                XString(2240),
                XString(2284),
                IfNonZero(2300, &[
                    Reuse { off: 2300, temp: false, body: &[
                        Alloc { off: 2300, align: Num(4), temp: false, body: &[
                            Raw { off: 2300, deref: true, elem: 4, count: Num(21) },
                        ] },
                    ] },
                ]),
                XString(2304),
                XString(2308),
                XString(2312),
                XString(2316),
                IfNonZero(2320, &[
                    AssetLoad { off: 2320, asset: 38 },
                ]),
                IfNonZero(2324, &[
                    AssetLoad { off: 2324, asset: 38 },
                ]),
                XString(2356),
                XString(2360),
                IfNonZero(2364, &[
                    Reuse { off: 2364, temp: false, body: &[
                        Alloc { off: 2364, align: Num(4), temp: false, body: &[
                            Single { off: 2364, load: 1 },
                        ] },
                    ] },
                ]),
                IfNonZero(2368, &[
                    Reuse { off: 2368, temp: false, body: &[
                        Alloc { off: 2368, align: Num(4), temp: false, body: &[
                            Single { off: 2368, load: 1 },
                        ] },
                    ] },
                ]),
                IfNonZero(2372, &[
                    AssetLoad { off: 2372, asset: 10 },
                ]),
                IfNonZero(2376, &[
                    AssetLoad { off: 2376, asset: 10 },
                ]),
                IfNonZero(2404, &[
                    AssetLoad { off: 2404, asset: 10 },
                ]),
                IfNonZero(2408, &[
                    AssetLoad { off: 2408, asset: 10 },
                ]),
                IfNonZero(2412, &[
                    AssetLoad { off: 2412, asset: 10 },
                ]),
                XString(2416),
                IfNonZero(2420, &[
                    AssetLoad { off: 2420, asset: 42 },
                ]),
            ] },
            LoadFn { name: "FlameTable", size: 484, start: StartLoad::Full, var: 1, body: &[
                XString(432),
                IfNonZero(436, &[
                    AssetLoad { off: 436, asset: 22 },
                ]),
                IfNonZero(440, &[
                    AssetLoad { off: 440, asset: 22 },
                ]),
                IfNonZero(444, &[
                    AssetLoad { off: 444, asset: 22 },
                ]),
                IfNonZero(448, &[
                    AssetLoad { off: 448, asset: 22 },
                ]),
                IfNonZero(452, &[
                    AssetLoad { off: 452, asset: 22 },
                ]),
                IfNonZero(456, &[
                    AssetLoad { off: 456, asset: 22 },
                ]),
                IfNonZero(460, &[
                    AssetLoad { off: 460, asset: 22 },
                ]),
                IfNonZero(464, &[
                    AssetLoad { off: 464, asset: 22 },
                ]),
                XString(468),
                XString(472),
                XString(476),
                XString(480),
            ] },
            LoadFn { name: "WeaponVariantDef", size: 716, start: StartLoad::Full, var: 2, body: &[
                Push(5),
                XString(0),
                IfNonZero(8, &[
                    Reuse { off: 8, temp: false, body: &[
                        Alloc { off: 8, align: Num(4), temp: false, body: &[
                            Single { off: 8, load: 0 },
                        ] },
                    ] },
                ]),
                XString(12),
                XString(16),
                XString(20),
                IfNonZero(24, &[
                    Reuse { off: 24, temp: false, body: &[
                        Alloc { off: 24, align: Num(4), temp: false, body: &[
                            PtrArray { off: 24, deref: true, func: 1, start: true, count: Num(63) },
                        ] },
                    ] },
                ]),
                IfNonZero(28, &[
                    Reuse { off: 28, temp: false, body: &[
                        Alloc { off: 28, align: Num(4), temp: false, body: &[
                            PtrArray { off: 28, deref: true, func: 2, start: true, count: Num(95) },
                        ] },
                    ] },
                ]),
                IfNonZero(32, &[
                    Reuse { off: 32, temp: false, body: &[
                        Alloc { off: 32, align: Num(4), temp: false, body: &[
                            XStringArray { off: 32, deref: true, start: true, count: Num(88) },
                        ] },
                    ] },
                ]),
                IfNonZero(36, &[
                    Reuse { off: 36, temp: false, body: &[
                        Alloc { off: 36, align: Num(2), temp: false, body: &[
                            Raw { off: 36, deref: true, elem: 2, count: Num(32) },
                        ] },
                    ] },
                ]),
                IfNonZero(40, &[
                    Reuse { off: 40, temp: false, body: &[
                        Alloc { off: 40, align: Num(4), temp: false, body: &[
                            PtrArray { off: 40, deref: true, func: 0, start: true, count: Num(8) },
                        ] },
                    ] },
                ]),
                IfNonZero(44, &[
                    Reuse { off: 44, temp: false, body: &[
                        Alloc { off: 44, align: Num(4), temp: false, body: &[
                            PtrArray { off: 44, deref: true, func: 0, start: true, count: Num(8) },
                        ] },
                    ] },
                ]),
                IfNonZero(48, &[
                    Reuse { off: 48, temp: false, body: &[
                        Alloc { off: 48, align: Num(4), temp: false, body: &[
                            XStringArray { off: 48, deref: true, start: true, count: Num(8) },
                        ] },
                    ] },
                ]),
                IfNonZero(52, &[
                    Reuse { off: 52, temp: false, body: &[
                        Alloc { off: 52, align: Num(4), temp: false, body: &[
                            XStringArray { off: 52, deref: true, start: true, count: Num(8) },
                        ] },
                    ] },
                ]),
                XString(508),
                XString(512),
                XString(520),
                IfNonZero(596, &[
                    AssetLoad { off: 596, asset: 22 },
                ]),
                IfNonZero(600, &[
                    AssetLoad { off: 600, asset: 22 },
                ]),
                IfNonZero(604, &[
                    AssetLoad { off: 604, asset: 22 },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
        ],
        ptr_arrays: &[
            PtrArrayFn { size: 248, load: None, reusable: true, asset: Some(46), align: Num(4) },
            PtrArrayFn { size: 284, load: None, reusable: true, asset: Some(40), align: Num(4) },
            PtrArrayFn { size: 424, load: None, reusable: true, asset: Some(41), align: Num(4) },
        ],
    },
    AssetSchema {
        name: "XAnimParts",
        root: 16, root_in_temp: true, root_align: Num(4), var_count: 17,
        loads: &[
            LoadFn { name: "XAnimNotifyInfo", size: 8, start: StartLoad::Full, var: 0, body: &[] },
            LoadFn { name: "XAnimDeltaPart", size: 12, start: StartLoad::Full, var: 1, body: &[
                IfNonZero(0, &[
                    Alloc { off: 0, align: Num(4), temp: false, body: &[
                        Single { off: 0, load: 2 },
                    ] },
                ]),
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(4), temp: false, body: &[
                        Single { off: 4, load: 3 },
                    ] },
                ]),
                IfNonZero(8, &[
                    Alloc { off: 8, align: Num(4), temp: false, body: &[
                        Single { off: 8, load: 4 },
                    ] },
                ]),
            ] },
            LoadFn { name: "XAnimPartTrans", size: 36, start: StartLoad::Partial(4), var: 2, body: &[
                Embedded { off: 4, load: 5, start: true },
            ] },
            LoadFn { name: "XAnimDeltaPartQuat2", size: 12, start: StartLoad::Partial(4), var: 8, body: &[
                Embedded { off: 4, load: 9, start: true },
            ] },
            LoadFn { name: "XAnimDeltaPartQuat", size: 12, start: StartLoad::Partial(4), var: 12, body: &[
                Embedded { off: 4, load: 12, start: true },
            ] },
            LoadFn { name: "XAnimPartTransData", size: 32, start: StartLoad::None, var: 3, body: &[
                Chain(&[(Some(Bin(BinOp::Gt, &Var { var: 2, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(0))), &[
                    Embedded { off: 0, load: 6, start: true },
                ]), (None, &[
                    Raw { off: 0, deref: false, elem: 12, count: Num(1) },
                ])]),
            ] },
            LoadFn { name: "XAnimPartTransFrames", size: 32, start: StartLoad::Partial(28), var: 4, body: &[
                Embedded { off: 28, load: 7, start: true },
                Embedded { off: 24, load: 8, start: false },
            ] },
            LoadFn { name: "XAnimDynamicIndicesTrans", size: 2, start: StartLoad::None, var: 5, body: &[
                Chain(&[(Some(Bin(BinOp::Lt, &Var { var: 6, steps: &[(14, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(256))), &[
                    Raw { off: 0, deref: false, elem: 1, count: Bin(BinOp::Add, &Var { var: 2, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(1)) },
                ]), (None, &[
                    Raw { off: 0, deref: false, elem: 2, count: Bin(BinOp::Add, &Var { var: 2, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(1)) },
                ])]),
            ] },
            LoadFn { name: "XAnimDynamicFrames", size: 4, start: StartLoad::Full, var: 7, body: &[
                Chain(&[(Some(Var { var: 2, steps: &[(2, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned }), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(1), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 3, count: Bin(BinOp::Add, &Var { var: 2, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(1)) },
                        ] },
                    ]),
                ]), (None, &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 6, count: Bin(BinOp::Add, &Var { var: 2, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(1)) },
                        ] },
                    ]),
                ])]),
            ] },
            LoadFn { name: "XAnimDeltaPartQuatData2", size: 8, start: StartLoad::None, var: 9, body: &[
                Chain(&[(Some(Bin(BinOp::Gt, &Var { var: 8, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(0))), &[
                    Embedded { off: 0, load: 10, start: true },
                ]), (None, &[
                    Raw { off: 0, deref: false, elem: 4, count: Num(1) },
                ])]),
            ] },
            LoadFn { name: "XAnimDeltaPartQuatDataFrames2", size: 8, start: StartLoad::Partial(4), var: 10, body: &[
                Embedded { off: 4, load: 11, start: true },
                IfNonZero(0, &[
                    Alloc { off: 0, align: Num(4), temp: false, body: &[
                        Raw { off: 0, deref: true, elem: 4, count: Bin(BinOp::Add, &Var { var: 8, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(1)) },
                    ] },
                ]),
            ] },
            LoadFn { name: "XAnimDynamicIndicesQuat2", size: 2, start: StartLoad::None, var: 11, body: &[
                Chain(&[(Some(Bin(BinOp::Lt, &Var { var: 6, steps: &[(14, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(256))), &[
                    Raw { off: 0, deref: false, elem: 1, count: Bin(BinOp::Add, &Var { var: 8, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(1)) },
                ]), (None, &[
                    Raw { off: 0, deref: false, elem: 2, count: Bin(BinOp::Add, &Var { var: 8, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(1)) },
                ])]),
            ] },
            LoadFn { name: "XAnimDeltaPartQuatData", size: 8, start: StartLoad::None, var: 13, body: &[
                Chain(&[(Some(Bin(BinOp::Gt, &Var { var: 12, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(0))), &[
                    Embedded { off: 0, load: 13, start: true },
                ]), (None, &[
                    Raw { off: 0, deref: false, elem: 8, count: Num(1) },
                ])]),
            ] },
            LoadFn { name: "XAnimDeltaPartQuatDataFrames", size: 8, start: StartLoad::Partial(4), var: 14, body: &[
                Embedded { off: 4, load: 14, start: true },
                IfNonZero(0, &[
                    Alloc { off: 0, align: Num(4), temp: false, body: &[
                        Raw { off: 0, deref: true, elem: 8, count: Bin(BinOp::Add, &Var { var: 12, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(1)) },
                    ] },
                ]),
            ] },
            LoadFn { name: "XAnimDynamicIndicesQuat", size: 2, start: StartLoad::None, var: 15, body: &[
                Chain(&[(Some(Bin(BinOp::Lt, &Var { var: 6, steps: &[(14, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(256))), &[
                    Raw { off: 0, deref: false, elem: 1, count: Bin(BinOp::Add, &Var { var: 12, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(1)) },
                ]), (None, &[
                    Raw { off: 0, deref: false, elem: 2, count: Bin(BinOp::Add, &Var { var: 12, steps: &[(0, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(1)) },
                ])]),
            ] },
            LoadFn { name: "XAnimIndices", size: 4, start: StartLoad::Full, var: 16, body: &[
                Chain(&[(Some(Bin(BinOp::Lt, &Var { var: 6, steps: &[(14, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(256))), &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(1), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 1, count: Var { var: 6, steps: &[(44, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ]), (None, &[
                    IfNonZero(0, &[
                        Alloc { off: 0, align: Num(2), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 2, count: Var { var: 6, steps: &[(44, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ]),
                ])]),
            ] },
            LoadFn { name: "XAnimParts", size: 104, start: StartLoad::Full, var: 6, body: &[
                Push(5),
                XString(0),
                IfNonZero(64, &[
                    Alloc { off: 64, align: Num(2), temp: false, body: &[
                        Raw { off: 64, deref: true, elem: 2, count: Var { var: 6, steps: &[(24, false)], indices: &[(Num(9), 1)], size: 1, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(96, &[
                    Alloc { off: 96, align: Num(4), temp: false, body: &[
                        Array { off: 96, deref: true, func: 0, start: true, count: Var { var: 6, steps: &[(34, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(100, &[
                    Alloc { off: 100, align: Num(4), temp: false, body: &[
                        Single { off: 100, load: 1 },
                    ] },
                ]),
                IfNonZero(68, &[
                    Alloc { off: 68, align: Num(1), temp: false, body: &[
                        Raw { off: 68, deref: true, elem: 1, count: Var { var: 6, steps: &[(4, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(72, &[
                    Alloc { off: 72, align: Num(2), temp: false, body: &[
                        Raw { off: 72, deref: true, elem: 2, count: Var { var: 6, steps: &[(6, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(76, &[
                    Alloc { off: 76, align: Num(4), temp: false, body: &[
                        Raw { off: 76, deref: true, elem: 4, count: Var { var: 6, steps: &[(8, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(80, &[
                    Alloc { off: 80, align: Num(2), temp: false, body: &[
                        Raw { off: 80, deref: true, elem: 2, count: Var { var: 6, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(84, &[
                    Alloc { off: 84, align: Num(1), temp: false, body: &[
                        Raw { off: 84, deref: true, elem: 1, count: Var { var: 6, steps: &[(10, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(88, &[
                    Alloc { off: 88, align: Num(4), temp: false, body: &[
                        Raw { off: 88, deref: true, elem: 4, count: Var { var: 6, steps: &[(12, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                Embedded { off: 92, load: 15, start: false },
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 8, load: 0 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "XGlobals",
        root: 2, root_in_temp: true, root_align: Num(4), var_count: 3,
        loads: &[
            LoadFn { name: "gump_info_t", size: 8, start: StartLoad::Full, var: 0, body: &[
                XString(0),
            ] },
            LoadFn { name: "overlay_info_t", size: 8, start: StartLoad::Full, var: 1, body: &[
                XString(0),
            ] },
            LoadFn { name: "XGlobals", size: 564, start: StartLoad::Full, var: 2, body: &[
                Push(5),
                XString(0),
                If(Bin(BinOp::LogicAnd, &Bin(BinOp::Ge, &Var { var: 2, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(0)), &Bin(BinOp::Le, &Var { var: 2, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(32))), &[
                    Array { off: 44, deref: false, func: 0, start: false, count: Var { var: 2, steps: &[(40, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                ]),
                If(Bin(BinOp::LogicAnd, &Bin(BinOp::Ge, &Var { var: 2, steps: &[(304, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(0)), &Bin(BinOp::Le, &Var { var: 2, steps: &[(304, false)], indices: &[], size: 4, kind: ScalarKind::Signed }, &Num(32))), &[
                    Array { off: 308, deref: false, func: 1, start: false, count: Var { var: 2, steps: &[(304, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 8, load: 0 },
            ArrayFn { size: 8, load: 1 },
        ],
        ptr_arrays: &[
        ],
    },
    AssetSchema {
        name: "XModel",
        root: 10, root_in_temp: true, root_align: Num(4), var_count: 11,
        loads: &[
            LoadFn { name: "XSurface", size: 80, start: StartLoad::Full, var: 0, body: &[
                Embedded { off: 16, load: 6, start: false },
                If(Bin(BinOp::Eq, &Bin(BinOp::And, &Var { var: 0, steps: &[(2, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned }, &Num(1)), &Num(0)), &[
                    IfNonZero(32, &[
                        Reuse { off: 32, temp: false, body: &[
                            Alloc { off: 32, align: Num(16), temp: false, body: &[
                                Raw { off: 32, deref: true, elem: 32, count: Var { var: 0, steps: &[(4, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                            ] },
                        ] },
                    ]),
                ]),
                IfNonZero(40, &[
                    Reuse { off: 40, temp: false, body: &[
                        Alloc { off: 40, align: Num(4), temp: false, body: &[
                            Array { off: 40, deref: true, func: 1, start: true, count: Var { var: 0, steps: &[(1, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(12, &[
                    Reuse { off: 12, temp: false, body: &[
                        Alloc { off: 12, align: Num(16), temp: false, body: &[
                            Raw { off: 12, deref: true, elem: 6, count: Var { var: 0, steps: &[(6, false)], indices: &[], size: 2, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "XRigidVertList", size: 12, start: StartLoad::Full, var: 2, body: &[
                IfNonZero(8, &[
                    Reuse { off: 8, temp: false, body: &[
                        Alloc { off: 8, align: Num(4), temp: false, body: &[
                            Single { off: 8, load: 7 },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "XModelCollSurf_s", size: 44, start: StartLoad::Full, var: 4, body: &[
                IfNonZero(0, &[
                    Alloc { off: 0, align: Num(4), temp: false, body: &[
                        Raw { off: 0, deref: true, elem: 48, count: Var { var: 4, steps: &[(4, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
            ] },
            LoadFn { name: "Collmap", size: 4, start: StartLoad::Full, var: 5, body: &[
                IfNonZero(0, &[
                    Alloc { off: 0, align: Num(4), temp: false, body: &[
                        Single { off: 0, load: 8 },
                    ] },
                ]),
            ] },
            LoadFn { name: "PhysGeomInfo", size: 68, start: StartLoad::Full, var: 7, body: &[
                IfNonZero(0, &[
                    Reuse { off: 0, temp: false, body: &[
                        Alloc { off: 0, align: Num(16), temp: false, body: &[
                            Single { off: 0, load: 9 },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "cbrushside_t", size: 12, start: StartLoad::Full, var: 9, body: &[
                IfNonZero(0, &[
                    Reuse { off: 0, temp: false, body: &[
                        Alloc { off: 0, align: Num(4), temp: false, body: &[
                            Raw { off: 0, deref: true, elem: 20, count: Num(1) },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "XSurfaceVertexInfo", size: 16, start: StartLoad::Full, var: 1, body: &[
                IfNonZero(8, &[
                    Reuse { off: 8, temp: false, body: &[
                        Alloc { off: 8, align: Num(2), temp: false, body: &[
                            Raw { off: 8, deref: true, elem: 2, count: Bin(BinOp::Add, &Bin(BinOp::Add, &Bin(BinOp::Add, &Var { var: 1, steps: &[(0, false)], indices: &[(Num(0), 2)], size: 2, kind: ScalarKind::Signed }, &Bin(BinOp::Mul, &Num(3), &Var { var: 1, steps: &[(0, false)], indices: &[(Num(1), 2)], size: 2, kind: ScalarKind::Signed })), &Bin(BinOp::Mul, &Num(5), &Var { var: 1, steps: &[(0, false)], indices: &[(Num(2), 2)], size: 2, kind: ScalarKind::Signed })), &Bin(BinOp::Mul, &Num(7), &Var { var: 1, steps: &[(0, false)], indices: &[(Num(3), 2)], size: 2, kind: ScalarKind::Signed })) },
                        ] },
                    ] },
                ]),
                IfNonZero(12, &[
                    Reuse { off: 12, temp: false, body: &[
                        Alloc { off: 12, align: Num(4), temp: false, body: &[
                            Raw { off: 12, deref: true, elem: 4, count: Bin(BinOp::Add, &Bin(BinOp::Add, &Bin(BinOp::Add, &Var { var: 1, steps: &[(0, false)], indices: &[(Num(0), 2)], size: 2, kind: ScalarKind::Signed }, &Var { var: 1, steps: &[(0, false)], indices: &[(Num(1), 2)], size: 2, kind: ScalarKind::Signed }), &Var { var: 1, steps: &[(0, false)], indices: &[(Num(2), 2)], size: 2, kind: ScalarKind::Signed }), &Var { var: 1, steps: &[(0, false)], indices: &[(Num(3), 2)], size: 2, kind: ScalarKind::Signed }) },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "XSurfaceCollisionTree", size: 40, start: StartLoad::Full, var: 3, body: &[
                IfNonZero(28, &[
                    Alloc { off: 28, align: Num(16), temp: false, body: &[
                        Raw { off: 28, deref: true, elem: 16, count: Var { var: 3, steps: &[(24, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(36, &[
                    Alloc { off: 36, align: Num(2), temp: false, body: &[
                        Raw { off: 36, deref: true, elem: 2, count: Var { var: 3, steps: &[(32, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "PhysGeomList", size: 12, start: StartLoad::Full, var: 6, body: &[
                IfNonZero(4, &[
                    Alloc { off: 4, align: Num(16), temp: false, body: &[
                        Array { off: 4, deref: true, func: 4, start: true, count: Var { var: 6, steps: &[(0, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
            ] },
            LoadFn { name: "BrushWrapper", size: 96, start: StartLoad::Full, var: 8, body: &[
                IfNonZero(32, &[
                    Alloc { off: 32, align: Num(4), temp: false, body: &[
                        Array { off: 32, deref: true, func: 5, start: true, count: Var { var: 8, steps: &[(28, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(88, &[
                    Reuse { off: 88, temp: false, body: &[
                        Alloc { off: 88, align: Num(4), temp: false, body: &[
                            Raw { off: 88, deref: true, elem: 12, count: Var { var: 8, steps: &[(84, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(92, &[
                    Reuse { off: 92, temp: false, body: &[
                        Alloc { off: 92, align: Num(4), temp: false, body: &[
                            Raw { off: 92, deref: true, elem: 20, count: Var { var: 8, steps: &[(28, false)], indices: &[], size: 4, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
            ] },
            LoadFn { name: "XModel", size: 248, start: StartLoad::Full, var: 10, body: &[
                Push(5),
                XString(0),
                IfNonZero(8, &[
                    Reuse { off: 8, temp: false, body: &[
                        Alloc { off: 8, align: Num(2), temp: false, body: &[
                            Raw { off: 8, deref: true, elem: 2, count: Var { var: 10, steps: &[(4, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(12, &[
                    Reuse { off: 12, temp: false, body: &[
                        Alloc { off: 12, align: Num(1), temp: false, body: &[
                            Raw { off: 12, deref: true, elem: 1, count: Bin(BinOp::Sub, &Var { var: 10, steps: &[(4, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned }, &Var { var: 10, steps: &[(5, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned }) },
                        ] },
                    ] },
                ]),
                IfNonZero(16, &[
                    Reuse { off: 16, temp: false, body: &[
                        Alloc { off: 16, align: Num(2), temp: false, body: &[
                            Raw { off: 16, deref: true, elem: 8, count: Bin(BinOp::Sub, &Var { var: 10, steps: &[(4, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned }, &Var { var: 10, steps: &[(5, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned }) },
                        ] },
                    ] },
                ]),
                IfNonZero(20, &[
                    Reuse { off: 20, temp: false, body: &[
                        Alloc { off: 20, align: Num(4), temp: false, body: &[
                            Raw { off: 20, deref: true, elem: 4, count: Bin(BinOp::Mul, &Bin(BinOp::Sub, &Var { var: 10, steps: &[(4, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned }, &Var { var: 10, steps: &[(5, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned }), &Num(4)) },
                        ] },
                    ] },
                ]),
                IfNonZero(24, &[
                    Reuse { off: 24, temp: false, body: &[
                        Alloc { off: 24, align: Num(1), temp: false, body: &[
                            Raw { off: 24, deref: true, elem: 1, count: Var { var: 10, steps: &[(4, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(28, &[
                    Reuse { off: 28, temp: false, body: &[
                        Alloc { off: 28, align: Num(4), temp: false, body: &[
                            Raw { off: 28, deref: true, elem: 32, count: Var { var: 10, steps: &[(4, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned } },
                        ] },
                    ] },
                ]),
                IfNonZero(32, &[
                    Alloc { off: 32, align: Num(16), temp: false, body: &[
                        Array { off: 32, deref: true, func: 0, start: true, count: Var { var: 10, steps: &[(6, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(36, &[
                    Alloc { off: 36, align: Num(4), temp: false, body: &[
                        PtrArray { off: 36, deref: true, func: 0, start: true, count: Var { var: 10, steps: &[(6, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(152, &[
                    Alloc { off: 152, align: Num(4), temp: false, body: &[
                        Array { off: 152, deref: true, func: 2, start: true, count: Var { var: 10, steps: &[(156, false)], indices: &[], size: 4, kind: ScalarKind::Signed } },
                    ] },
                ]),
                IfNonZero(164, &[
                    Alloc { off: 164, align: Num(4), temp: false, body: &[
                        Raw { off: 164, deref: true, elem: 44, count: Var { var: 10, steps: &[(4, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(200, &[
                    Alloc { off: 200, align: Num(4), temp: false, body: &[
                        Raw { off: 200, deref: true, elem: 4, count: Var { var: 10, steps: &[(6, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(216, &[
                    AssetLoad { off: 216, asset: 28 },
                ]),
                IfNonZero(224, &[
                    Alloc { off: 224, align: Num(4), temp: false, body: &[
                        Array { off: 224, deref: true, func: 3, start: true, count: Var { var: 10, steps: &[(220, false)], indices: &[], size: 1, kind: ScalarKind::Unsigned } },
                    ] },
                ]),
                IfNonZero(228, &[
                    AssetLoad { off: 228, asset: 27 },
                ]),
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 80, load: 0 },
            ArrayFn { size: 12, load: 1 },
            ArrayFn { size: 44, load: 2 },
            ArrayFn { size: 4, load: 3 },
            ArrayFn { size: 68, load: 4 },
            ArrayFn { size: 12, load: 5 },
        ],
        ptr_arrays: &[
            PtrArrayFn { size: 112, load: None, reusable: false, asset: Some(22), align: Num(4) },
        ],
    },
    AssetSchema {
        name: "ZBarrierDef",
        root: 1, root_in_temp: true, root_align: Num(4), var_count: 2,
        loads: &[
            LoadFn { name: "ZBarrierBoard", size: 80, start: StartLoad::Full, var: 0, body: &[
                IfNonZero(0, &[
                    AssetLoad { off: 0, asset: 46 },
                ]),
                IfNonZero(4, &[
                    AssetLoad { off: 4, asset: 46 },
                ]),
                IfNonZero(8, &[
                    AssetLoad { off: 8, asset: 46 },
                ]),
                XString(12),
                XString(16),
                IfNonZero(20, &[
                    AssetLoad { off: 20, asset: 10 },
                ]),
                IfNonZero(24, &[
                    AssetLoad { off: 24, asset: 10 },
                ]),
            ] },
            LoadFn { name: "ZBarrierDef", size: 560, start: StartLoad::Full, var: 1, body: &[
                Push(5),
                XString(0),
                Array { off: 80, deref: false, func: 0, start: false, count: Num(6) },
                Pop,
            ] },
        ],
        arrays: &[
            ArrayFn { size: 80, load: 0 },
        ],
        ptr_arrays: &[
        ],
    },
], };
