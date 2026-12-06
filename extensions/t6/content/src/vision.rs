use asset_world::{NativeBloom, NativeFilmGrade, NativeVisionParseError, NativeVision};

fn vector4(value: &str) -> Option<[f32; 4]> {
    let values: Vec<f32> = value
        .trim()
        .trim_matches('"')
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    values.try_into().ok()
}

pub fn parse_t6_film_grade(source: &str) -> Result<Option<NativeFilmGrade>, NativeVisionParseError> {
    use NativeVisionParseError as Error;
    let mut enable = None;
    let mut fields = std::collections::HashMap::new();
    for line in source.lines().map(str::trim) {
        let Some(split) = line.find(char::is_whitespace) else {
            continue;
        };
        let key = line[..split].to_ascii_lowercase();
        let value = line[split..].trim();
        if key == "r_filmenable" {
            let value = value
                .trim_matches('"')
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or(Error::InvalidEnable)?;
            enable = Some(value != 0.0);
        } else if let Some(name) = key.strip_prefix("vc_") {
            if !matches!(
                name,
                "rs" | "re"
                    | "smr"
                    | "smg"
                    | "smb"
                    | "mmr"
                    | "mmg"
                    | "mmb"
                    | "hmr"
                    | "hmg"
                    | "hmb"
                    | "fgm"
                    | "fsm"
                    | "fbm"
            ) {
                continue;
            }
            let values = vector4(value)
                .filter(|values| values.iter().all(|v| v.is_finite()))
                .ok_or_else(|| Error::InvalidVector(name.to_owned()))?;
            fields.insert(name.to_owned(), values);
        }
    }
    if !enable.ok_or(Error::MissingField("r_filmEnable".to_owned()))? {
        return Ok(None);
    }
    let field = |name: &'static str| fields.get(name).copied().ok_or(Error::MissingField(name.to_owned()));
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
    let weight = 1.0 / sum;
    let grade = NativeFilmGrade {
        controls: [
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
            [fsm[0] * weight, fsm[1] * weight, fsm[2] * weight, fsm[3]],
            field("fbm")?,
        ],
        strength: 1.0,
    };
    if !grade.controls.iter().flatten().all(|v| v.is_finite()) {
        return Err(Error::NonFiniteControls);
    }
    Ok(Some(grade))
}

pub fn parse_t6_vision(source: &str) -> Result<NativeVision, NativeVisionParseError> {
    use NativeVisionParseError as Error;
    let film = parse_t6_film_grade(source)?;
    let mut fields = std::collections::HashMap::new();
    for line in source.lines().map(str::trim) {
        let Some(split) = line.find(char::is_whitespace) else {
            continue;
        };
        let key = line[..split].to_ascii_lowercase();
        if let Some(key) = key.strip_prefix("vc_") {
            if !matches!(
                key,
                "lib" | "lig" | "liw" | "lob" | "low" | "rgbh" | "rgbl" | "yh" | "yl"
            ) {
                continue;
            }
            fields.insert(
                key.to_owned(),
                vector4(line[split..].trim())
                    .filter(|v| v.iter().all(|x| x.is_finite()))
                    .ok_or_else(|| Error::InvalidVector(key.to_owned()))?,
            );
        }
    }
    let names = [
        "lib", "lig", "liw", "lob", "low", "rgbh", "rgbl", "yh", "yl",
    ];
    let bloom = if names.iter().any(|key| fields.contains_key(*key)) {
        let get = |key: &'static str| fields.get(key).copied().ok_or(Error::MissingField(key.to_owned()));
        let black = get("lib")?;
        let gamma = get("lig")?;
        let white = get("liw")?;
        let out_black = get("lob")?;
        let out_white = get("low")?;
        let high_rgb = get("rgbh")?;
        let low_rgb = get("rgbl")?;
        let high_luma = get("yh")?;
        let low_luma = get("yl")?;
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
