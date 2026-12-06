use super::super::args::{arg, float, int, kind, optional, string, vector};
use super::super::arrays::{array_values, iteration_key, new_array};
use super::super::tables::{table, table_lookup, table_lookup_by_row, table_search};
use super::iw4::atoi;
use crate::SimWorld as World;
use crate::script::host::registry::engine_fns;
use crate::script::{ArrayKey, Namespace, NativeRegistry, Value};
use crate::vec3::{add, distance_sq, dot, lerp, scale, sub};

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    if length == 0.0 {
        v
    } else {
        scale(v, 1.0 / length)
    }
}

fn nearest_on_segment(a: [f32; 3], b: [f32; 3], point: [f32; 3]) -> [f32; 3] {
    let segment = sub(b, a);
    let length_sq = dot(segment, segment);
    if length_sq == 0.0 {
        return a;
    }
    let t = (dot(sub(point, a), segment) / length_sq).clamp(0.0, 1.0);
    add(a, scale(segment, t))
}

pub fn random(world: &mut World) -> u32 {
    let runtime = &mut world.round_script;
    let mut x = runtime.rng;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    runtime.rng = x;
    x
}

fn random_unit(world: &mut World) -> f32 {
    (random(world) >> 8) as f32 / (1u32 << 24) as f32
}

pub(crate) fn sample_shot_direction(
    world: &mut World,
    direction: glam::Vec3,
    spread: f32,
) -> Result<glam::Vec3, String> {
    if !spread.is_finite() || !(0.0..90.0).contains(&spread) {
        return Err("spread must be finite, nonnegative and below 90 degrees".into());
    }
    let aim = direction
        .try_normalize()
        .ok_or("spread requires a nonzero direction")?;
    if spread == 0.0 {
        return Ok(aim);
    }
    let up = if aim.z.abs() < 0.9 {
        glam::Vec3::Z
    } else {
        glam::Vec3::Y
    };
    let right = aim.cross(up).normalize();
    let up = right.cross(aim).normalize();
    // Uniform area in a tangent disk, rather than the original sampler.
    let radius = random_unit(world).sqrt() * spread.to_radians().tan();
    let angle = random_unit(world) * std::f32::consts::TAU;
    Ok((aim + right * (radius * angle.cos()) + up * (radius * angle.sin())).normalize())
}

pub(crate) fn register(registry: &mut NativeRegistry) {
    use Namespace::Function;
    engine_fns!(registry, result;
        "bulletspread" => |world, args| {
            let start = vector(args, 0)?;
            let end = vector(args, 1)?;
            if !start.into_iter().chain(end).all(f32::is_finite) {
                return Err("bulletspread endpoints must be finite".into());
            }
            let start = glam::Vec3::from_array(start);
            let direction =
                sample_shot_direction(world, glam::Vec3::from_array(end) - start, float(args, 2)?)?;
            Ok(Value::Vector(
                (start + direction * weapon_iw4::BULLET_MAX_RANGE).to_array(),
            ))
        },
    );
    macro_rules! unary {
        ($($name:literal => $f:expr),* $(,)?) => {$(
            registry.register(Function, $name, |_, _, args| {
                let f: fn(f32) -> f32 = $f;
                Ok(Value::Float(f(float(args, 0)?)))
            });
        )*};
    }
    unary! {
        "abs" => f32::abs,
        "ceil" => f32::ceil,
        "floor" => f32::floor,
        "cos" => |d| d.to_radians().cos(),
        "sin" => |d| d.to_radians().sin(),
        "tan" => |d| d.to_radians().tan(),
        "squared" => |value| value * value,
        "angleclamp180" => |a| {
            let a = a - 360.0 * (a / 360.0).floor();
            if a > 180.0 { a - 360.0 } else { a }
        },
        "angleclamp" => |a| a - 360.0 * (a / 360.0).floor(),
    }
    macro_rules! inverse {
        ($($name:literal => $f:expr),* $(,)?) => {$(
            registry.register(Function, $name, |_, _, args| {
                let value = float(args, 0)?;
                if !(-1.0..=1.0).contains(&value) {
                    return Err(format!("{value} out of range"));
                }
                let f: fn(f32) -> f32 = $f;
                Ok(Value::Float(f(value).to_degrees()))
            });
        )*};
    }
    inverse! { "acos" => f32::acos, "asin" => f32::asin }
    engine_fns!(registry, result;
        "atan" => |_, args| Ok(Value::Float(float(args, 0)?.atan().to_degrees())),
        "sqrt" => |_, args| {
            let value = float(args, 0)?;
            if value < 0.0 {
                return Err("negative sqrt".into());
            }
            Ok(Value::Float(value.sqrt()))
        },
        "int" => |_, args| {
            Ok(Value::Int(match arg(args, 0)? {
                Value::Int(n) => *n,
                Value::Float(n) => *n as i32,
                Value::String(s) => atoi(s),
                other => return Err(format!("cannot cast {} to int", kind(other))),
            }))
        },
        "max" => |_, args| Ok(Value::Float(float(args, 0)?.max(float(args, 1)?))),
        "min" => |_, args| Ok(Value::Float(float(args, 0)?.min(float(args, 1)?))),
        "clamp" => |_, args| {
            let upper = float(args, 2)?;
            let lower = float(args, 1)?;
            let value = float(args, 0)?;
            let bounded = if value - upper < 0.0 { value } else { upper };
            Ok(Value::Float(if lower - value < 0.0 {
                bounded
            } else {
                lower
            }))
        },
        "vectorlerp" => |_, args| {
            if args.len() != 3 {
                return Err("vectorlerp expects three arguments".into());
            }
            let start = vector(args, 0)?;
            let end = vector(args, 1)?;
            let fraction = float(args, 2)?;
            Ok(Value::Vector(lerp(start, end, fraction)))
        },
        "isarray" => |_, args| Ok(Value::Int(i32::from(matches!(arg(args, 0)?, Value::Array(_))))),
        "distance" => |_, args| Ok(Value::Float(distance_sq(vector(args, 0)?, vector(args, 1)?).sqrt())),
        "distancesquared" => |_, args| Ok(Value::Float(distance_sq(vector(args, 0)?, vector(args, 1)?))),
        "distance2d" => |_, args| {
            let (a, b) = (vector(args, 0)?, vector(args, 1)?);
            Ok(Value::Float(
                ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt(),
            ))
        },
        "length" => |_, args| {
            let v = vector(args, 0)?;
            Ok(Value::Float(dot(v, v).sqrt()))
        },
        "lengthsquared" => |_, args| {
            let v = vector(args, 0)?;
            Ok(Value::Float(dot(v, v)))
        },
        "vectordot" => |_, args| Ok(Value::Float(dot(vector(args, 0)?, vector(args, 1)?))),
        "vectornormalize" => |_, args| Ok(Value::Vector(normalize(vector(args, 0)?))),
        "vectortoangles" => |_, args| Ok(Value::Vector(math_iw4::vect_to_angles(vector(args, 0)?))),
        "vectortoyaw" => |_, args| {
            let v = vector(args, 0)?;
            Ok(Value::Float(math_iw4::vec_to_yaw(v[0], v[1])))
        },
    );
    macro_rules! axis {
        ($($name:literal => $pick:expr),* $(,)?) => {$(
            registry.register(Function, $name, |_, _, args| {
                let axes = math_iw4::angle_vectors(vector(args, 0)?);
                let pick: fn(([f32; 3], [f32; 3], [f32; 3])) -> [f32; 3] = $pick;
                Ok(Value::Vector(pick(axes)))
            });
        )*};
    }
    axis! {
        "anglestoforward" => |a| a.0,
        "anglestoright" => |a| a.1,
        "anglestoup" => |a| a.2,
    }
    engine_fns!(registry, result;
        "pointonsegmentnearesttopoint" => |_, args| {
            Ok(Value::Vector(nearest_on_segment(
                vector(args, 0)?,
                vector(args, 1)?,
                vector(args, 2)?,
            )))
        },
        "vectorfromlinetopoint" => |_, args| {
            let (a, b, point) = (vector(args, 0)?, vector(args, 1)?, vector(args, 2)?);
            let direction = normalize(sub(b, a));
            let along = dot(sub(point, a), direction);
            Ok(Value::Vector(sub(point, add(a, scale(direction, along)))))
        },
    );
    fn sum_vectors(
        world: &World,
        args: &[Value],
        message: &str,
    ) -> Result<([f32; 3], usize), String> {
        let values = array_values(world, arg(args, 0)?)?;
        let mut sum = [0.0; 3];
        for value in &values {
            let Value::Vector(v) = value else {
                return Err(message.into());
            };
            sum = add(sum, *v);
        }
        Ok((sum, values.len()))
    }
    engine_fns!(registry, result;
        "averagepoint" => |world, args| {
            let (sum, count) = sum_vectors(world, args, "averagepoint expects an array of vectors")?;
            Ok(Value::Vector(if count == 0 { sum } else { scale(sum, 1.0 / count as f32) }))
        },
        "averagenormal" => |world, args| {
            let (sum, _) = sum_vectors(world, args, "averagenormal expects an array of vectors")?;
            Ok(Value::Vector(normalize(sum)))
        },
        "randomint" => |world, args| {
            let max = int(args, 0)?;
            if max <= 0 {
                return Ok(Value::Int(0));
            }
            Ok(Value::Int((random(world) % max as u32) as i32))
        },
        "randomintrange" => |world, args| {
            let (min, max) = (int(args, 0)?, int(args, 1)?);
            if max <= min {
                return Ok(Value::Int(min));
            }
            let span = (i64::from(max) - i64::from(min)) as u32;
            Ok(Value::Int(min.wrapping_add((random(world) % span) as i32)))
        },
        "randomfloat" => |world, args| {
            let max = float(args, 0)?;
            Ok(Value::Float(random_unit(world) * max))
        },
        "randomfloatrange" => |world, args| {
            let (min, max) = (float(args, 0)?, float(args, 1)?);
            Ok(Value::Float(min + random_unit(world) * (max - min)))
        },
        "getsubstr" => |_, args| {
            let text = super::super::args::byte_string(args, 0)?;
            let bytes = text.as_bytes();
            let start = int(args, 1)?.max(0) as usize;
            let end = match optional(args, 2, int)? {
                Some(end) => (end.max(0) as usize).min(bytes.len()),
                None => bytes.len(),
            };
            Ok(Value::byte_string(
                bytes.get(start.min(end)..end).unwrap_or(&[]),
            ))
        },
        "issubstr" => |_, args| {
            let text = super::super::args::byte_string(args, 0)?;
            let needle = super::super::args::byte_string(args, 1)?;
            Ok(Value::Int(i32::from(
                needle.is_empty()
                    || text
                        .as_bytes()
                        .windows(needle.len())
                        .any(|window| window == needle.as_bytes()),
            )))
        },
        "strtok" => |world, args| {
            let text = super::super::args::byte_string(args, 0)?;
            let delimiters = super::super::args::byte_string(args, 1)?;
            let tokens = text
                .as_bytes()
                .split(|byte| delimiters.as_bytes().contains(byte))
                .filter(|token| !token.is_empty())
                .map(Value::byte_string)
                .collect();
            new_array(world, tokens)
        },
        "getfirstarraykey" => |world, args| {
            if args.len() != 1 {
                return Err("GetFirstArrayKey expects an array".into());
            }
            iteration_key(world, arg(args, 0)?, None)
        },
        "getnextarraykey" => |world, args| {
            if args.len() != 2 {
                return Err("GetNextArrayKey expects an array and previous key".into());
            }
            iteration_key(world, arg(args, 0)?, Some(arg(args, 1)?))
        },
        "getarraykeys" => |world, args| {
            let Value::Array(id) = arg(args, 0)? else {
                return Err("getarraykeys expects an array".into());
            };
            let keys: Vec<_> = world
                .round_script
                .arrays
                .get(id)
                .ok_or("invalid array reference")?
                .keys()
                .rev()
                .map(|key| match key {
                    ArrayKey::Integer(i) => Value::Int(*i),
                    ArrayKey::String(s) => Value::String(s.clone()),
                })
                .collect();
            new_array(world, keys)
        },
        "tablelookup" => |world, args| Ok(Value::String(table_lookup(world, args)?.into())),
        "tablelookupistring" => |world, args| Ok(Value::LocalizedString(table_lookup(world, args)?.into())),
        "tablelookupbyrow" => |world, args| Ok(Value::String(table_lookup_by_row(world, args)?.into())),
        "tablelookupistringbyrow" => |world, args| Ok(Value::LocalizedString(table_lookup_by_row(world, args)?)),
        "tablelookuprownum" => |world, args| {
            let tables = world.round_script.tables.clone();
            let name = string(args, 0)?;
            let column = int(args, 1)?;
            let value = string(args, 2)?;
            let row = table(&tables, &name)
                .filter(|_| column >= 0)
                .and_then(|t| table_search(t, column as usize, &value));
            Ok(Value::Int(row.map_or(-1, |r| r as i32)))
        },
        "getsystemtime" => |_, _| {
            let seconds = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| "system time precedes the Unix epoch")?
                .as_secs();
            let seconds =
                u32::try_from(seconds).map_err(|_| "system time exceeds the timestamp format")?;
            Ok(Value::Int(i32::from_le_bytes(seconds.to_le_bytes())))
        },
        "getbuildnumber" => |_, _| {
            env!("IW4L_BUILD_NUMBER")
                .parse::<i32>()
                .map(Value::Int)
                .map_err(|_| "numeric build metadata is unavailable".into())
        },
        "getbuildversion" => |_, _| Ok(Value::string(env!("CARGO_PKG_VERSION"))),
    );
}
