#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FilmVision {
    pub enable: bool,
    pub contrast: f32,
    pub brightness: f32,
    pub desaturation: f32,
    pub desaturation_dark: f32,
    pub invert: bool,
    pub light_tint: [f32; 3],
    pub medium_tint: [f32; 3],
    pub dark_tint: [f32; 3],
    pub glow_enable: bool,
    pub glow_radius: f32,
    pub glow_bloom_cutoff: f32,
    pub glow_bloom_desaturation: f32,
    pub glow_bloom_intensity: f32,
}

impl Default for FilmVision {
    fn default() -> Self {
        Self {
            enable: false,
            contrast: 1.0,
            brightness: 0.0,
            desaturation: 0.0,
            desaturation_dark: 0.0,
            invert: false,
            light_tint: [1.0; 3],
            medium_tint: [1.0; 3],
            dark_tint: [1.0; 3],
            glow_enable: false,
            glow_radius: 0.0,
            glow_bloom_cutoff: 0.0,
            glow_bloom_desaturation: 0.0,
            glow_bloom_intensity: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum FilmVisionParseError {
    Decode,
    InvalidScalar(&'static str),
    InvalidVector(&'static str),
    MissingField(&'static str),
}

impl<'de> serde::Deserialize<'de> for FilmVisionParseError {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        enum ErrorRow {
            Decode,
            InvalidScalar(String),
            InvalidVector(String),
            MissingField(String),
        }
        fn field<E: serde::de::Error>(name: &str) -> Result<&'static str, E> {
            const FIELDS: &[&str] = &[
                "r_filmEnable",
                "r_filmContrast",
                "r_filmBrightness",
                "r_filmDesaturation",
                "r_filmDesaturationDark",
                "r_filmInvert",
                "r_filmLightTint",
                "r_filmMediumTint",
                "r_filmDarkTint",
                "r_glow",
                "r_glowRadius0",
                "r_glowBloomCutoff",
                "r_glowBloomDesaturation",
                "r_glowBloomIntensity0",
            ];
            FIELDS
                .iter()
                .copied()
                .find(|&field| field == name)
                .ok_or_else(|| E::custom("unknown vision field"))
        }
        Ok(match ErrorRow::deserialize(d)? {
            ErrorRow::Decode => Self::Decode,
            ErrorRow::InvalidScalar(name) => Self::InvalidScalar(field(&name)?),
            ErrorRow::InvalidVector(name) => Self::InvalidVector(field(&name)?),
            ErrorRow::MissingField(name) => Self::MissingField(field(&name)?),
        })
    }
}

fn is_vision_source(name: &str) -> bool {
    let name = name.replace('\\', "/").to_ascii_lowercase();
    name.starts_with("vision/") && name.ends_with(".vision")
}

fn scalar(value: &str, key: &'static str) -> Result<f32, FilmVisionParseError> {
    value
        .trim()
        .trim_matches('"')
        .parse()
        .map_err(|_| FilmVisionParseError::InvalidScalar(key))
}

fn vector(value: &str, key: &'static str) -> Result<[f32; 3], FilmVisionParseError> {
    let value = value.trim().trim_matches('"');
    let mut values = value.split_whitespace();
    let x = values
        .next()
        .ok_or(FilmVisionParseError::InvalidVector(key))?
        .parse()
        .map_err(|_| FilmVisionParseError::InvalidVector(key))?;
    let y = values
        .next()
        .ok_or(FilmVisionParseError::InvalidVector(key))?
        .parse()
        .map_err(|_| FilmVisionParseError::InvalidVector(key))?;
    let z = values
        .next()
        .ok_or(FilmVisionParseError::InvalidVector(key))?
        .parse()
        .map_err(|_| FilmVisionParseError::InvalidVector(key))?;
    if values.next().is_some() {
        return Err(FilmVisionParseError::InvalidVector(key));
    }
    Ok([x, y, z])
}

pub fn parse_film_vision_rawfile(
    name: &str,
    data: &[u8],
    zlib_compressed: bool,
) -> Result<Option<FilmVision>, FilmVisionParseError> {
    if !is_vision_source(name) {
        return Ok(None);
    }
    let source =
        super::decode_rawfile_text(data, zlib_compressed).ok_or(FilmVisionParseError::Decode)?;
    let mut enable = None;
    let mut contrast = None;
    let mut brightness = None;
    let mut desaturation = None;
    let mut desaturation_dark = None;
    let mut invert = None;
    let mut light_tint = None;
    let mut medium_tint = None;
    let mut dark_tint = None;
    let mut glow_enable = None;
    let mut glow_radius = None;
    let mut glow_bloom_cutoff = None;
    let mut glow_bloom_desaturation = None;
    let mut glow_bloom_intensity = None;
    for line in source.lines().map(str::trim) {
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let Some(split) = line.find(char::is_whitespace) else {
            continue;
        };
        let value = line[split..].trim();
        match line[..split].to_ascii_lowercase().as_str() {
            "r_filmenable" => enable = Some(scalar(value, "r_filmEnable")? != 0.0),
            "r_filmcontrast" => contrast = Some(scalar(value, "r_filmContrast")?),
            "r_filmbrightness" => brightness = Some(scalar(value, "r_filmBrightness")?),
            "r_filmdesaturation" => desaturation = Some(scalar(value, "r_filmDesaturation")?),
            "r_filmdesaturationdark" => {
                desaturation_dark = Some(scalar(value, "r_filmDesaturationDark")?)
            }
            "r_filminvert" => invert = Some(scalar(value, "r_filmInvert")? != 0.0),
            "r_filmlighttint" => light_tint = Some(vector(value, "r_filmLightTint")?),
            "r_filmmediumtint" => medium_tint = Some(vector(value, "r_filmMediumTint")?),
            "r_filmdarktint" => dark_tint = Some(vector(value, "r_filmDarkTint")?),
            "r_glow" => glow_enable = Some(scalar(value, "r_glow")? != 0.0),
            "r_glowradius0" => glow_radius = Some(scalar(value, "r_glowRadius0")?),
            "r_glowbloomcutoff" => glow_bloom_cutoff = Some(scalar(value, "r_glowBloomCutoff")?),
            "r_glowbloomdesaturation" => {
                glow_bloom_desaturation = Some(scalar(value, "r_glowBloomDesaturation")?)
            }
            "r_glowbloomintensity0" => {
                glow_bloom_intensity = Some(scalar(value, "r_glowBloomIntensity0")?)
            }
            _ => {}
        }
    }
    let missing = |key| FilmVisionParseError::MissingField(key);

    let glow = match (
        glow_enable,
        glow_radius,
        glow_bloom_cutoff,
        glow_bloom_desaturation,
        glow_bloom_intensity,
    ) {
        (Some(enable), Some(radius), Some(cutoff), Some(desaturation), Some(intensity)) => {
            (enable, radius, cutoff, desaturation, intensity)
        }
        _ => (false, 0.0, 0.0, 0.0, 0.0),
    };
    let desaturation = desaturation.ok_or_else(|| missing("r_filmDesaturation"))?;
    let light_tint = light_tint.ok_or_else(|| missing("r_filmLightTint"))?;
    let dark_tint = dark_tint.ok_or_else(|| missing("r_filmDarkTint"))?;
    Ok(Some(FilmVision {
        enable: enable.ok_or_else(|| missing("r_filmEnable"))?,
        contrast: contrast.ok_or_else(|| missing("r_filmContrast"))?,
        brightness: brightness.ok_or_else(|| missing("r_filmBrightness"))?,
        desaturation,
        desaturation_dark: desaturation_dark.unwrap_or(desaturation),
        invert: invert.ok_or_else(|| missing("r_filmInvert"))?,
        light_tint,
        medium_tint: medium_tint
            .unwrap_or_else(|| std::array::from_fn(|i| (light_tint[i] + dark_tint[i]) * 0.5)),
        dark_tint,
        glow_enable: glow.0,
        glow_radius: glow.1,
        glow_bloom_cutoff: glow.2,
        glow_bloom_desaturation: glow.3,
        glow_bloom_intensity: glow.4,
    }))
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NativeFilmGrade {
    pub controls: [[f32; 4]; 14],
    pub strength: f32,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum NativeVisionParseError {
    InvalidText,
    InvalidSpan,
    InvalidEnable,
    InvalidVector(String),
    MissingField(String),
    DegenerateFilterWeights,
    NonFiniteControls,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NativeBloom {
    pub controls: [[f32; 4]; 10],
    pub strength: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NativeVision {
    pub film: Option<NativeFilmGrade>,
    pub bloom: Option<NativeBloom>,
    pub tone_strength: f32,
}

pub type NativeVisionCatalog =
    std::collections::BTreeMap<String, Result<NativeVision, NativeVisionParseError>>;
