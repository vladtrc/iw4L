//! Conservative position dataflow proof for the straight-line SM3 WGSL emitter.
//! Unknown expressions lose provenance; unknown control flow rejects the port.
use crate::drawsurf::AdmittedExactPort;
use asset_iw4::vertex_decl::{D3dDeclType, Semantic};
use asset_material::runtime::sm3_abi::ConstantSource;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Value {
    Unknown,
    Zero,
    One,
    Position(u8),
    Constant(u16, u8, u8),
    Matrix(u16, u16, u8),
}

type Values<'a> = HashMap<(&'a str, u8), Value>;

fn component(s: &str) -> Option<(&str, u8)> {
    let (name, lane) = s.split_once('.')?;
    Some((
        name,
        match lane {
            "x" => 0,
            "y" => 1,
            "z" => 2,
            "w" => 3,
            _ => return None,
        },
    ))
}

fn value(rows: &Values<'_>, s: &str) -> Value {
    match s {
        "0.0" => Value::Zero,
        "1.0" => Value::One,
        _ => component(s)
            .and_then(|key| rows.get(&key).copied())
            .unwrap_or(Value::Unknown),
    }
}

fn multiply(a: Value, b: Value) -> Value {
    match (a, b) {
        (Value::Zero, Value::Zero | Value::One | Value::Position(_))
        | (Value::One | Value::Position(_), Value::Zero) => Value::Zero,
        (Value::One, v) | (v, Value::One) => v,
        _ => Value::Unknown,
    }
}

fn scalar(rows: &Values<'_>, rhs: &str) -> Value {
    let rhs = rhs
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(rhs);
    let terms: Vec<_> = rhs.split(" + ").collect();
    if terms.len() == 4 {
        let mut v = [Value::Unknown; 4];
        let mut matrix = None;
        for (i, term) in terms.iter().enumerate() {
            let Some((a, b)) = term.split_once(" * ") else {
                return Value::Unknown;
            };
            v[i] = value(rows, a);
            let Value::Constant(code, row, col) = value(rows, b) else {
                return Value::Unknown;
            };
            if col as usize != i || matrix.is_some_and(|m| m != (code, row)) {
                return Value::Unknown;
            }
            matrix = Some((code, row));
        }
        let Some((code, row)) = matrix else {
            return Value::Unknown;
        };
        if v == [
            Value::Position(0),
            Value::Position(1),
            Value::Position(2),
            Value::One,
        ] {
            return Value::Matrix(code, 0, row);
        }
        if let Value::Matrix(first, 0, 0) = v[0]
            && v == std::array::from_fn(|i| Value::Matrix(first, 0, i as u8))
        {
            return Value::Matrix(first, code, row);
        }
        return Value::Unknown;
    }
    let term = |s: &str| {
        if let Some((a, b)) = s.split_once(" * ") {
            multiply(value(rows, a), value(rows, b))
        } else {
            value(rows, s)
        }
    };
    match terms.as_slice() {
        [a] => term(a),
        [a, b] => match (term(a), term(b)) {
            (Value::Zero, v) | (v, Value::Zero) => v,
            _ => Value::Unknown,
        },
        _ => Value::Unknown,
    }
}

pub(super) fn matrix_only(port: &AdmittedExactPort) -> bool {
    if port.uber_class.is_some() {
        return true;
    }
    let Some((_, shader)) = port
        .module
        .source()
        .split_once("@vertex\nfn sm3_vertex_main(")
    else {
        return false;
    };
    let Some((_, body)) = shader.split_once(") -> Sm3Varyings {\n") else {
        return false;
    };
    let Some((body, output)) = body.split_once("return Sm3Varyings(") else {
        return false;
    };
    let Some(out) = output.trim_start().split(',').next().map(str::trim) else {
        return false;
    };
    let Some(attr) = port.abi.vertex_inputs.iter().find_map(|input| {
        let a = input.attribute?;
        (input.semantic == Semantic::position(0)
            && a.layout.stream == 0
            && a.layout.offset == 0
            && matches!(
                a.layout.decl_type,
                D3dDeclType::Float3 | D3dDeclType::Float4
            ))
        .then_some(a)
    }) else {
        return false;
    };
    let attr_name = format!("attribute_{}", attr.location);
    let mut rows = Values::new();
    for line in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
        // Only the emitter's straight-line assignment grammar is accepted.
        let Some(line) = line.strip_suffix(';') else {
            return false;
        };
        let Some((lhs, rhs)) = line.split_once(" = ") else {
            return false;
        };
        if let Some(name) = lhs.strip_prefix("let ") {
            if rhs == attr_name || rhs == format!("vec4<f32>({attr_name}, 1.0)") {
                for i in 0..3 {
                    rows.insert((name, i), Value::Position(i));
                }
                if rhs != attr_name {
                    rows.insert((name, 3), Value::One);
                }
            } else if let Some(register) =
                name.strip_prefix('c').and_then(|s| s.parse::<u16>().ok())
            {
                if rhs == format!("sm3_constants.c[sm3_constant_base + {register}u]")
                    || rhs.starts_with("sm3_wvp_t[")
                    || rhs.starts_with("sm3_world0_t[")
                    || rhs.starts_with("select(sm3_view.matrices[")
                    || rhs.starts_with("sm3_view.")
                    || rhs.starts_with("sm3_draw.")
                    || rhs.starts_with("sm3_light.")
                {
                    if let Some(ConstantSource::Code { index, row }) = port
                        .abi
                        .vertex_constants
                        .iter()
                        .find(|binding| binding.register == register)
                        .map(|b| b.source)
                    {
                        for col in 0..4 {
                            rows.insert((name, col), Value::Constant(index, row, col));
                        }
                    }
                } else if let Some(bits) = rhs
                    .strip_prefix("vec4<f32>(")
                    .and_then(|s| s.strip_suffix(')'))
                {
                    for (i, word) in bits.split(", ").enumerate().take(4) {
                        let v = match word {
                            "bitcast<f32>(0x00000000u)" => Value::Zero,
                            "bitcast<f32>(0x3f800000u)" => Value::One,
                            _ => Value::Unknown,
                        };
                        rows.insert((name, i as u8), v);
                    }
                }
            }
        } else if let Some(name) = lhs.strip_prefix("var ") {
            if rhs == "vec4<f32>(0.0)" {
                for i in 0..4 {
                    rows.insert((name, i), Value::Zero);
                }
            }
        } else if let Some(key) = component(lhs) {
            let v = scalar(&rows, rhs);
            rows.insert(key, v);
        } else {
            // Whole-vector and swizzled writes invalidate prior provenance.
            let name = lhs.split('.').next().unwrap_or(lhs);
            for i in 0..4 {
                rows.remove(&(name, i));
            }
        }
    }
    let position: [Value; 4] =
        std::array::from_fn(|i| rows.get(&(out, i as u8)).copied().unwrap_or(Value::Unknown));
    // These rows are generated from the same camera/world matrices as the
    // rigid geometry AABBs. Camera-relative WORLD0 is undone by VIEW_PROJECTION.
    [(0x6a, 0), (0x62, 0x56)]
        .into_iter()
        .any(|(first, second)| {
            position == std::array::from_fn(|i| Value::Matrix(first, second, i as u8))
        })
}
