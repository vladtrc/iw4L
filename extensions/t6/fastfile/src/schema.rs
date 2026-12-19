#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    And,
    Xor,
    Or,
    Shl,
    Shr,
    Gt,
    Ge,
    Lt,
    Le,
    Eq,
    Ne,
    LogicAnd,
    LogicOr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScalarKind {
    Signed,
    Unsigned,
    Float,
}

#[derive(Debug)]
pub enum Eval {
    Num(i64),
    Bin(BinOp, &'static Eval, &'static Eval),
    Var {
        var: usize,
        steps: &'static [(u32, bool)],
        indices: &'static [(Eval, u32)],
        size: u8,
        kind: ScalarKind,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartLoad {
    Full,
    Partial(u32),
    None,
}

#[derive(Debug)]
pub enum Op {
    Push(u8),
    Pop,
    If(Eval, &'static [Op]),
    Chain(&'static [(Option<Eval>, &'static [Op])]),
    Block(u8, &'static [Op]),
    IfNonZero(u32, &'static [Op]),
    Reuse {
        off: u32,
        temp: bool,
        body: &'static [Op],
    },
    Alloc {
        off: u32,
        align: Eval,
        temp: bool,
        body: &'static [Op],
    },
    XString(u32),
    XStringArray {
        off: u32,
        deref: bool,
        start: bool,
        count: Eval,
    },
    AssetLoad {
        off: u32,
        asset: usize,
    },
    PtrArray {
        off: u32,
        deref: bool,
        func: usize,
        start: bool,
        count: Eval,
    },
    Array {
        off: u32,
        deref: bool,
        func: usize,
        start: bool,
        count: Eval,
    },
    Single {
        off: u32,
        load: usize,
    },
    Embedded {
        off: u32,
        load: usize,
        start: bool,
    },
    Raw {
        off: u32,
        deref: bool,
        elem: u32,
        count: Eval,
    },
    Nop,
}

#[derive(Debug)]
pub struct LoadFn {
    pub name: &'static str,
    pub size: u32,
    pub start: StartLoad,
    pub var: usize,
    pub body: &'static [Op],
}

#[derive(Debug)]
pub struct ArrayFn {
    pub size: u32,
    pub load: usize,
}

#[derive(Debug)]
pub struct PtrArrayFn {
    pub size: u32,
    pub load: Option<usize>,
    pub reusable: bool,
    pub asset: Option<usize>,
    pub align: Eval,
}

#[derive(Debug)]
pub struct AssetSchema {
    pub name: &'static str,
    pub loads: &'static [LoadFn],
    pub arrays: &'static [ArrayFn],
    pub ptr_arrays: &'static [PtrArrayFn],
    pub root: usize,
    pub root_in_temp: bool,
    pub root_align: Eval,
    pub var_count: usize,
}

#[derive(Debug)]
pub struct Schema {
    pub assets: &'static [AssetSchema],
}

impl Schema {
    pub fn asset_by_name(&self, name: &str) -> Option<usize> {
        self.assets.iter().position(|a| a.name == name)
    }
}

#[path = "schema_data.rs"]
mod data;

pub fn compiled() -> &'static Schema {
    &data::SCHEMA
}
