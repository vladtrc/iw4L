use asset_world::{NativeBloom, NativeFilmGrade, NativeVision, NativeVisionParseError};
use std::collections::HashMap;

fn parse_vc_fields(
    source: &str,
    allowed: &[&str],
) -> Result<(Option<bool>, HashMap<String, [f32; 4]>), NativeVisionParseError> {
    use NativeVisionParseError as Error;
    let mut enable = None;
    let mut fields = HashMap::new();
    for line in source.lines().map(str::trim) {
        let Some(split) = line.find(char::is_whitespace) else {
            continue;
        };
        let key = line[..split].to_ascii_lowercase();
        let value = line[split..].trim();
        if key == "r_filmenable" {
            let v = value
                .trim_matches('"')
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or(Error::InvalidEnable)?;
            enable = Some(v != 0.0);
        } else if let Some(name) = key.strip_prefix("vc_").filter(|n| allowed.contains(n)) {
            let parsed: Vec<f32> = value
                .trim()
                .trim_matches('"')
                .split_whitespace()
                .map(str::parse)
                .collect::<Result<_, _>>()
                .map_err(|_| Error::InvalidVector(name.to_owned()))?;
            let values: [f32; 4] = parsed
                .try_into()
                .ok()
                .filter(|v: &[f32; 4]| v.iter().all(|x| x.is_finite()))
                .ok_or_else(|| Error::InvalidVector(name.to_owned()))?;
            fields.insert(name.to_owned(), values);
        }
    }
    Ok((enable, fields))
}

pub fn parse_t6_film_grade(
    source: &str,
) -> Result<Option<NativeFilmGrade>, NativeVisionParseError> {
    use NativeVisionParseError as Error;
    const FILM_KEYS: [&str; 14] = [
        "rs", "re", "smr", "smg", "smb", "mmr", "mmg", "mmb", "hmr", "hmg", "hmb", "fgm", "fsm",
        "fbm",
    ];
    let (enable, fields) = parse_vc_fields(source, &FILM_KEYS)?;
    if !enable.ok_or(Error::MissingField("r_filmEnable".to_owned()))? {
        return Ok(None);
    }
    let field = |name: &'static str| {
        fields
            .get(name)
            .copied()
            .ok_or(Error::MissingField(name.to_owned()))
    };
    let (mut rs, mut re) = (field("rs")?, field("re")?);
    const EPSILON: f32 = 1.0 / 4096.0;
    if re[0] <= rs[0] {
        re[0] = rs[0] + EPSILON;
    }
    if re[1] <= rs[1] {
        rs[1] = re[1] - EPSILON;
    }
    if re[2] <= rs[2] {
        rs[2] = re[2] - EPSILON;
    }
    if rs[3] <= re[2] {
        rs[3] = re[2] + EPSILON;
    }
    if re[3] <= rs[3] {
        re[3] = rs[3] + EPSILON;
    }
    let scale = [
        1.0 / (rs[0] - re[0]),
        1.0 / (re[1] - rs[1]),
        1.0 / (re[2] - rs[2]),
        1.0 / (rs[3] - re[3]),
    ];
    let bias = [
        -scale[0] * re[0],
        -scale[1] * rs[1],
        -scale[2] * rs[2],
        -scale[3] * re[3],
    ];
    let fsm = field("fsm")?;
    let sum = fsm[0] + fsm[1] + fsm[2];
    if !sum.is_finite() || sum <= 0.0 || fsm[..3].iter().any(|v| *v < 0.0) {
        return Err(Error::DegenerateFilterWeights);
    }
    let w = 1.0 / sum;
    let controls = [
        scale,
        bias,
        field("smr")?,
        field("mmr")?,
        field("hmr")?,
        field("smg")?,
        field("mmg")?,
        field("hmg")?,
        field("smb")?,
        field("mmb")?,
        field("hmb")?,
        field("fgm")?,
        [fsm[0] * w, fsm[1] * w, fsm[2] * w, fsm[3]],
        field("fbm")?,
    ];
    if !controls.iter().flatten().all(|v| v.is_finite()) {
        return Err(Error::NonFiniteControls);
    }
    Ok(Some(NativeFilmGrade {
        controls,
        strength: 1.0,
    }))
}

pub fn parse_t6_vision(source: &str) -> Result<NativeVision, NativeVisionParseError> {
    use NativeVisionParseError as Error;
    const BLOOM_KEYS: [&str; 9] = [
        "lib", "lig", "liw", "lob", "low", "rgbh", "rgbl", "yh", "yl",
    ];
    let film = parse_t6_film_grade(source)?;
    let (_, fields) = parse_vc_fields(source, &BLOOM_KEYS)?;
    let bloom = if !fields.is_empty() {
        let get = |key: &'static str| {
            fields
                .get(key)
                .copied()
                .ok_or(Error::MissingField(key.to_owned()))
        };
        let (black, gamma, white) = (get("lib")?, get("lig")?, get("liw")?);
        let (out_black, out_white) = (get("lob")?, get("low")?);
        let (high_rgb, low_rgb, high_luma, low_luma) =
            (get("rgbh")?, get("rgbl")?, get("yh")?, get("yl")?);
        let scale = std::array::from_fn(|i| 1.0 / (white[i] - black[i]).max(1.0 / 65536.0));
        let bias = std::array::from_fn(|i| -black[i] * scale[i]);
        let output_scale =
            std::array::from_fn(|i| (out_white[i] - out_black[i]).max(1.0 / 65536.0));
        let controls = [
            [
                high_rgb[3] * (1.0 - low_rgb[3]),
                high_luma[3] * (1.0 - low_luma[3]),
                high_rgb[3],
                high_luma[3],
            ],
            scale,
            bias,
            gamma,
            output_scale,
            out_black,
            high_rgb,
            low_rgb,
            high_luma,
            low_luma,
        ];
        if gamma.iter().any(|g| *g <= 0.0) || !controls.iter().flatten().all(|v| v.is_finite()) {
            return Err(Error::NonFiniteControls);
        }
        Some(NativeBloom {
            controls,
            strength: 1.0,
        })
    } else {
        None
    };
    Ok(NativeVision {
        film,
        bloom,
        tone_strength: 1.0,
    })
}
