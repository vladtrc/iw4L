//! A sequential, fail-closed visual gate. Baselines are never updated by verification.
use std::fs;
use std::io::BufReader;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MAPS: &[&str] = &["mp_boneyard", "mp_overgrown", "mp_nightshift"];
const MIN_SSIM: f64 = 0.99;
const MIN_PSNR: f64 = 38.0;
const CONTRACT: u32 = 5;

#[derive(Debug)]
struct Image {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}

fn read_png(path: &Path) -> Result<Image, String> {
    let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut bytes = vec![0; reader.output_buffer_size().ok_or("PNG too large")?];
    let info = reader.next_frame(&mut bytes).map_err(|e| e.to_string())?;
    bytes.truncate(info.buffer_size());
    let rgb = match info.color_type {
        png::ColorType::Rgb => bytes,
        png::ColorType::Rgba => bytes
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect(),
        png::ColorType::Grayscale => bytes.iter().flat_map(|&p| [p; 3]).collect(),
        png::ColorType::GrayscaleAlpha => bytes.chunks_exact(2).flat_map(|p| [p[0]; 3]).collect(),
        png::ColorType::Indexed => return Err("PNG palette not expanded".into()),
    };
    Ok(Image {
        width: info.width as usize,
        height: info.height as usize,
        rgb,
    })
}

/// RGB PSNR and mean local SSIM over non-overlapping 8x8 windows, averaged
/// across colour channels. Edge windows use their actual sample count.
fn metrics(a: &Image, b: &Image) -> Result<(f64, f64), String> {
    if a.width != b.width || a.height != b.height || a.rgb.len() != b.rgb.len() || a.rgb.is_empty()
    {
        return Err("golden and candidate dimensions differ or are empty".into());
    }
    let mse = a
        .rgb
        .iter()
        .zip(&b.rgb)
        .map(|(&a, &b)| {
            let d = f64::from(a) - f64::from(b);
            d * d
        })
        .sum::<f64>()
        / a.rgb.len() as f64;
    let psnr = if mse == 0.0 {
        f64::INFINITY
    } else {
        10.0 * (255.0 * 255.0 / mse).log10()
    };
    let mut total = 0.0;
    let mut windows = 0;
    let c1 = (0.01f64 * 255.0).powi(2);
    let c2 = (0.03f64 * 255.0).powi(2);
    for y in (0..a.height).step_by(8) {
        for x in (0..a.width).step_by(8) {
            for c in 0..3 {
                let (mut sa, mut sb, mut saa, mut sbb, mut sab, mut n) =
                    (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
                for yy in y..(y + 8).min(a.height) {
                    for xx in x..(x + 8).min(a.width) {
                        let i = (yy * a.width + xx) * 3 + c;
                        let av = f64::from(a.rgb[i]);
                        let bv = f64::from(b.rgb[i]);
                        sa += av;
                        sb += bv;
                        saa += av * av;
                        sbb += bv * bv;
                        sab += av * bv;
                        n += 1.0;
                    }
                }
                let ma = sa / n;
                let mb = sb / n;
                let va = (saa / n - ma * ma).max(0.0);
                let vb = (sbb / n - mb * mb).max(0.0);
                let cov = sab / n - ma * mb;
                total += ((2.0 * ma * mb + c1) * (2.0 * cov + c2))
                    / ((ma * ma + mb * mb + c1) * (va + vb + c2));
                windows += 1;
            }
        }
    }
    Ok((total / windows as f64, psnr))
}

#[derive(Serialize, Deserialize)]
struct Evidence {
    contract: u32,
    map: String,
    binary_sha256: String,
    png_sha256: String,
    pipeline_not_ready: u32,
    decode_errors: u32,
    #[serde(default)]
    material_stamp: Option<[u32; 4]>,
    #[serde(default)]
    visible_frames: Option<u64>,
    #[serde(default)]
    pack_hits: Option<u64>,
    #[serde(default)]
    pack_fallback: Option<u64>,
    #[serde(default)]
    raw_sources: Option<RawSources>,
}

fn sha(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn parse_evidence(log: &str, path: &Path) -> Result<(u32, u32), String> {
    let prefix = format!("visual-golden: path={} pipeline_not_ready=", path.display());
    let rows: Vec<_> = log
        .lines()
        .filter_map(|l| l.split_once(&prefix).map(|(_, r)| r))
        .collect();
    if rows.len() != 1 {
        return Err(format!(
            "{}: expected one capture evidence row, got {}",
            path.display(),
            rows.len()
        ));
    }
    let (pipeline, decode) = rows[0]
        .split_once(" decode_errors=")
        .ok_or("incomplete capture evidence")?;
    let p = pipeline
        .parse::<u32>()
        .map_err(|_| "invalid pipeline evidence")?;
    let d = decode
        .trim()
        .parse::<u32>()
        .map_err(|_| "missing/invalid shader decode evidence")?;
    if p != 0 || d != 0 {
        return Err(format!(
            "capture gate failed: PipelineNotReady={p} decode_errors={d}"
        ));
    }
    Ok((p, d))
}

fn parse_health_summary(log: &str) -> Result<u64, String> {
    let mut rows = log.lines().filter_map(|line| {
        line.split_once("visual-golden summary: visible_frames=")
            .map(|(_, row)| row)
    });
    let row = rows.next().ok_or("missing visible-world health summary")?;
    if rows.next().is_some() {
        return Err("duplicate visible-world health summary".into());
    }
    let (frames, counters) = row
        .split_once(" pipeline_not_ready=")
        .ok_or("invalid health summary")?;
    let (pipeline, decode) = counters
        .split_once(" decode_errors=")
        .ok_or("invalid health counters")?;
    let frames = frames
        .parse::<u64>()
        .map_err(|_| "invalid visible frame count")?;
    if frames == 0 || pipeline != "0" || decode.trim() != "0" {
        return Err(format!(
            "visible-world health gate failed: frames={frames} PipelineNotReady={pipeline} decode_errors={decode}"
        ));
    }
    Ok(frames)
}

fn parse_material_stamp(log: &str, map: &str) -> Result<[u32; 4], String> {
    let mut seen = None;
    for row in log
        .lines()
        .filter_map(|line| line.split_once("Material stamp ").map(|(_, row)| row))
    {
        let mut fields = row.split_whitespace();
        let mut stamp = [0u32; 4];
        for (slot, name) in stamp.iter_mut().zip(["iw4=", "iw5=", "t5=", "t6="]) {
            *slot = fields
                .next()
                .and_then(|field| field.strip_prefix(name))
                .and_then(|number| number.parse().ok())
                .ok_or("invalid material stamp")?;
        }
        if fields.next().is_some() || seen.is_some_and(|previous| previous != stamp) {
            return Err("inconsistent material stamp".into());
        }
        seen = Some(stamp);
    }
    let stamp = seen.ok_or("missing material stamp")?;
    // The locked nightshift stamp includes map-specific IW4 materials.
    // The unchanged baseline logs have 12306, 12074 and 12338 canonical
    // materials respectively; donor family counts are invariant.
    let expected = match map {
        "mp_boneyard" => Some([2569, 2517, 3072, 4148]),
        "mp_overgrown" => Some([2337, 2517, 3072, 4148]),
        "mp_nightshift" => Some([2601, 2517, 3072, 4148]),
        _ => None,
    };
    if expected.is_some_and(|expected| expected != stamp) {
        return Err(format!(
            "material stamp gate failed: {map} actual={stamp:?} expected={expected:?}"
        ));
    }
    Ok(stamp)
}

#[derive(Clone, Copy)]
enum PackMode<'a> {
    None,
    Use(&'a Path, bool),
}

fn pack_access(log: &str) -> Result<(u64, u64), String> {
    let mut rows = log.lines().filter_map(|line| {
        line.split_once("iwpack: product accesses hits=")
            .map(|(_, row)| row)
    });
    let row = rows.next().ok_or("missing iwpack access summary")?;
    if rows.next().is_some() {
        return Err("duplicate iwpack access summary".into());
    }
    let (hits, fallback) = row
        .split_once(" fallback=")
        .ok_or("invalid iwpack access summary")?;
    let hits = hits.parse::<u64>().map_err(|_| "invalid iwpack hits")?;
    let fallback = fallback
        .trim()
        .parse::<u64>()
        .map_err(|_| "invalid iwpack fallback count")?;
    if hits == 0 || fallback != 0 {
        return Err(format!(
            "iwpack product gate failed: hits={hits} fallback={fallback}"
        ));
    }
    Ok((hits, fallback))
}

#[derive(Serialize, Deserialize, Debug)]
struct RawSources {
    zones: u64,
    archives: u64,
    entries: u64,
}
impl RawSources {
    fn is_zero(&self) -> bool {
        self.zones == 0 && self.archives == 0 && self.entries == 0
    }
}
fn raw_sources(log: &str) -> Result<RawSources, String> {
    let mut rows = log.lines().filter_map(|line| {
        line.split_once("iwpack: raw sources zones=")
            .map(|(_, row)| row)
    });
    let row = rows.next().ok_or("missing iwpack raw source evidence")?;
    if rows.next().is_some() {
        return Err("duplicate iwpack raw source evidence".into());
    }
    let (zones, rest) = row
        .split_once(" archives=")
        .ok_or("invalid raw source count")?;
    let (archives, entries) = rest
        .split_once(" entries=")
        .ok_or("invalid raw archive count")?;
    let parse = |value: &str| {
        value
            .trim()
            .parse::<u64>()
            .map_err(|_| "invalid raw source count".to_string())
    };
    Ok(RawSources {
        zones: parse(zones)?,
        archives: parse(archives)?,
        entries: parse(entries)?,
    })
}

fn capture(
    root: &Path,
    bin: &Path,
    dir: &Path,
    map: &str,
    env: &crate::dotenv::Env,
    pack_mode: PackMode<'_>,
) -> Result<Evidence, String> {
    let file_map = map.replace(':', "-");
    let image = dir.join(format!("{file_map}.png"));
    let log = dir.join(format!("{file_map}.log"));
    let engine_log_path = dir.join(format!("{file_map}.engine.log"));
    // Never inherit the player's mutable display/profile settings. Golden
    // captures use a private windowed HD profile, even when gameplay runs
    // fullscreen on a different desktop resolution.
    let settings = dir.join(format!("{file_map}.settings.cfg"));
    fs::write(
        &settings,
        "resolution=1280x720\nfullscreen=false\nvsync=false\n",
    )
    .map_err(|e| format!("write golden settings: {e}"))?;
    // Exclude the wall-clock-animated menu overlay from the world reference.
    // The ordinary screenshot queue captures the first settled world frame.
    // Authority is held on the contract tick until the settled capture exits.
    let mut cmd = Command::new(bin);
    cmd.current_dir(root)
        .args(["map", map, "--cmds", "ui 0"])
        .env("IW4L_SCREENSHOT", &image)
        .env("IW4L_LOG", &engine_log_path)
        .env("IW4L_SETTINGS_PATH", &settings)
        .env("IW4L_VISUAL_GOLDEN", "1")
        .env("IW4L_TAIL_MIP_DIM", "4294967295")
        .env("IW4L_EAGER_TEX_UPLOAD", "1")
        .env("IW4L_PRESENT_MODE", "AutoNoVsync")
        .env("IW4L_BENCH", "0")
        .env("IW4L_PERF", "0")
        .stdout(Stdio::from(
            fs::File::create(&log).map_err(|e| e.to_string())?,
        ))
        .stderr(Stdio::from(
            fs::OpenOptions::new()
                .append(true)
                .open(&log)
                .map_err(|e| e.to_string())?,
        ));
    cmd.env_remove("IW4L_PACK")
        .env_remove("IW4L_PACK_STRICT")
        .env("IW4L_PACK_DISABLE_AUTO", "1");
    match pack_mode {
        PackMode::Use(pack, strict) => {
            cmd.env("IW4L_PACK", pack);
            if strict {
                cmd.env("IW4L_PACK_STRICT", "1");
            }
        }
        PackMode::None => {}
    }
    if let Some(games) = env.get("IW4L_GAMES") {
        cmd.env("IW4L_GAMES", games);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("start {}: {e}", bin.display()))?;
    let deadline = Instant::now() + Duration::from_secs(180);
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{map}: capture timed out"));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    if !status.success() {
        return Err(format!("{map}: capture exited {status}"));
    }
    // diag writes the screenshot evidence into the engine's announced log.
    let stdout = fs::read_to_string(&log).map_err(|e| e.to_string())?;
    let engine_log = stdout
        .lines()
        .find_map(|l| l.strip_prefix("log: ").and_then(|p| p.split(" (").next()))
        .ok_or("engine did not announce its log")?;
    let engine_log = root.join(engine_log);
    if engine_log != engine_log_path {
        return Err(format!("unexpected engine log: {}", engine_log.display()));
    }
    let log_text =
        fs::read_to_string(&engine_log).map_err(|e| format!("{}: {e}", engine_log.display()))?;
    let (pipeline_not_ready, decode_errors) = parse_evidence(&log_text, &image)?;
    let visible_frames = Some(parse_health_summary(&log_text)?);
    let material_stamp = Some(parse_material_stamp(&log_text, map)?);
    let (pack_hits, pack_fallback, raw_sources) = if let PackMode::Use(_, strict) = pack_mode {
        let (hits, fallback) = pack_access(&log_text)?;
        let raw = raw_sources(&log_text)?;
        println!(
            "{map}: pack hits={hits} fallback={fallback} raw zones={} archives={} entries={}",
            raw.zones, raw.archives, raw.entries
        );
        if strict && !raw.is_zero() {
            return Err("zero-parse gate failed: raw FF/IWD source access".into());
        }
        (Some(hits), Some(fallback), Some(raw))
    } else {
        (None, None, None)
    };
    read_png(&image)?;
    Ok(Evidence {
        contract: CONTRACT,
        map: map.into(),
        binary_sha256: sha(bin)?,
        png_sha256: sha(&image)?,
        pipeline_not_ready,
        decode_errors,
        material_stamp,
        visible_frames,
        pack_hits,
        pack_fallback,
        raw_sources,
    })
}

pub fn run(root: &Path, args: &[String]) -> bool {
    match run_inner(root, args) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("visual-golden: {e}");
            false
        }
    }
}

fn run_inner(root: &Path, args: &[String]) -> Result<(), String> {
    let mode = args
        .first()
        .map(String::as_str)
        .ok_or("expected record or verify")?;
    if mode != "record" && mode != "verify" {
        return Err("expected record or verify".into());
    }
    let mut dir = root.join("iw4l-artifacts/visual-golden");
    let mut bin = root.join("target/play/iw4l");
    let mut packs = None;
    let mut require_zero_parse = false;
    let mut rest = args[1..].iter();
    while let Some(arg) = rest.next() {
        if arg == "--require-zero-parse" {
            require_zero_parse = true;
            continue;
        }
        let value = rest.next().ok_or_else(|| format!("{arg} needs a value"))?;
        match arg.as_str() {
            "--dir" => dir = root.join(value),
            "--bin" => bin = root.join(value),
            "--packs" => packs = Some(root.join(value)),
            _ => return Err(format!("unknown flag {arg}")),
        }
    }
    if require_zero_parse && packs.is_none() {
        return Err("--require-zero-parse requires --packs".into());
    }
    if mode == "record" && packs.is_some() {
        return Err("record the baseline without a map pack".into());
    }
    let packs = packs
        .map(|path| path.canonicalize().map_err(|e| e.to_string()))
        .transpose()?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dir = dir.canonicalize().map_err(|e| e.to_string())?;
    let bin = bin.canonicalize().map_err(|e| e.to_string())?;
    let baseline = dir.join("baseline");
    let target = if mode == "record" {
        if baseline.exists() {
            return Err(format!(
                "{} already exists; refusing to overwrite",
                baseline.display()
            ));
        }
        dir.join(format!("recording-{}", std::process::id()))
    } else {
        dir.join(format!("candidate-{}", std::process::id()))
    };
    if target.exists() {
        return Err(format!(
            "{} already exists; refusing to overwrite",
            target.display()
        ));
    }
    fs::create_dir(&target).map_err(|e| e.to_string())?;
    let env = crate::dotenv::Env::load(root)?;
    let mut failed = Vec::new();
    for &map in MAPS {
        println!("visual-golden {mode}: {map}");
        let pack = packs.as_ref().map(|dir| dir.join(format!("{map}.iwpack")));
        let pack_mode = pack.as_deref().map_or(PackMode::None, |path| {
            PackMode::Use(path, require_zero_parse)
        });
        let evidence = match capture(root, &bin, &target, map, &env, pack_mode) {
            Ok(evidence) => evidence,
            Err(error) => {
                eprintln!("{map}: {error}");
                failed.push(map);
                continue;
            }
        };
        fs::write(
            target.join(format!("{map}.json")),
            serde_json::to_vec_pretty(&evidence).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        if mode == "verify" {
            let expected: Evidence = serde_json::from_slice(
                &fs::read(baseline.join(format!("{map}.json"))).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            let reference = baseline.join(format!("{map}.png"));
            if expected.contract != CONTRACT
                || expected.map != map
                || expected.pipeline_not_ready != 0
                || expected.decode_errors != 0
                || expected.png_sha256 != sha(&reference)?
            {
                return Err(format!("{map}: baseline evidence missing or invalid"));
            }
            let (ssim, psnr) = metrics(
                &read_png(&reference)?,
                &read_png(&target.join(format!("{map}.png")))?,
            )?;
            println!(
                "{map}: SSIM={ssim:.6} PSNR={psnr:.3} dB PipelineNotReady=0 decode_errors=0 Material stamp={:?}",
                evidence.material_stamp.expect("capture validated stamp")
            );
            if ssim < MIN_SSIM || psnr < MIN_PSNR {
                failed.push(map);
            }
        }
    }
    if !failed.is_empty() {
        return Err(format!("visual gate failed: {}", failed.join(", ")));
    }
    if mode == "record" {
        // Publish only a complete baseline; keep failed captures available for diagnosis.
        fs::rename(&target, &baseline).map_err(|e| format!("publish baseline: {e}"))?;
    }
    Ok(())
}

/// Run the cooker on one real map and publish only a completed, healthy pack.
/// The staging directory retains the screenshot and engine logs on failure.
pub fn cook_pack(root: &Path, args: &[String]) -> bool {
    let result = (|| -> Result<(), String> {
        let map = args.first().ok_or("expected map name")?;
        if map.is_empty()
            || !map
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':'))
        {
            return Err("invalid map name".into());
        }
        let mut out = root
            .join("iw4l-artifacts/packs")
            .join(format!("{}.iwpack", map.replace(':', "-")));
        let mut bin = root.join("target/play/iw4l");
        let mut rest = args[1..].iter();
        while let Some(flag) = rest.next() {
            let value = rest.next().ok_or_else(|| format!("{flag} needs a value"))?;
            match flag.as_str() {
                "--out" => out = root.join(value),
                "--bin" => bin = root.join(value),
                _ => return Err(format!("unknown flag {flag}")),
            }
        }
        if out.exists() {
            return Err(format!("{} already exists", out.display()));
        }
        let parent = out.parent().ok_or("pack path has no parent")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let parent = parent.canonicalize().map_err(|e| e.to_string())?;
        let out = parent.join(out.file_name().ok_or("missing pack file name")?);
        let stage = parent.join(format!(".cook-{}", std::process::id()));
        fs::create_dir(&stage).map_err(|e| e.to_string())?;
        let pack = stage.join("map.iwpack");
        let bin = bin.canonicalize().map_err(|e| e.to_string())?;
        let env = crate::dotenv::Env::load(root)?;
        let log = stage.join("cook.log");
        let mut command = Command::new(&bin);
        command
            .current_dir(root)
            .args(["cook-products", map])
            .arg(&pack)
            .env_remove("IW4L_PACK")
            .env_remove("IW4L_PACK_STRICT")
            .stdout(Stdio::from(
                fs::File::create(&log).map_err(|e| e.to_string())?,
            ))
            .stderr(Stdio::from(
                fs::OpenOptions::new()
                    .append(true)
                    .open(&log)
                    .map_err(|e| e.to_string())?,
            ));
        if let Some(games) = env.get("IW4L_GAMES") {
            command.env("IW4L_GAMES", games);
        }
        let status = command
            .status()
            .map_err(|e| format!("start CPU cooker: {e}"))?;
        if !status.success() {
            return Err(format!(
                "CPU cooker failed: {status}; diagnostics: {}",
                log.display()
            ));
        }
        let verification = Command::new(&bin)
            .arg("verify-pack")
            .arg(&pack)
            .current_dir(root)
            .output()
            .map_err(|e| format!("start pack verification: {e}"))?;
        fs::write(
            stage.join("verify-pack.log"),
            [
                verification.stdout.as_slice(),
                verification.stderr.as_slice(),
            ]
            .concat(),
        )
        .map_err(|e| e.to_string())?;
        if !verification.status.success() {
            return Err(format!(
                "cooked pack verification failed: {}",
                verification.status
            ));
        }
        // The target and staging file live on the same filesystem. Linking
        // atomically refuses existing destinations, unlike an overwrite rename.
        fs::hard_link(&pack, &out).map_err(|e| format!("publish {}: {e}", out.display()))?;
        fs::remove_file(&pack).map_err(|e| e.to_string())?;
        println!(
            "cooked {} ({} bytes); diagnostics: {}",
            out.display(),
            fs::metadata(&out).map_err(|e| e.to_string())?.len(),
            stage.display()
        );
        Ok(())
    })();
    match result {
        Ok(()) => true,
        Err(e) => {
            eprintln!("cook-pack: {e}");
            false
        }
    }
}
