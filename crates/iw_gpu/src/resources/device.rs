//! Native GPU initialization and ownership. The window/render scheduler is
//! deliberately not part of this API.
use wgpu::*;

#[derive(Clone, Debug)]
pub struct GpuOptions {
    pub required: Features,
    pub required_limits: Limits,
    pub power: PowerPreference,
    pub adapter_name: Option<String>,
    pub force_fallback: bool,
    pub maximum_capabilities: bool,
}

impl Default for GpuOptions {
    fn default() -> Self {
        Self {
            required: Features::empty(),
            required_limits: Limits::default(),
            power: PowerPreference::HighPerformance,
            adapter_name: None,
            force_fallback: false,
            maximum_capabilities: true,
        }
    }
}

impl GpuOptions {
    pub fn from_env() -> Self {
        Self {
            power: PowerPreference::from_env().unwrap_or(PowerPreference::HighPerformance),
            adapter_name: std::env::var("WGPU_ADAPTER_NAME")
                .ok()
                .map(|name| name.to_lowercase()),
            force_fallback: std::env::var("WGPU_FORCE_FALLBACK_ADAPTER")
                .is_ok_and(|value| !matches!(value.as_str(), "" | "0" | "false")),
            maximum_capabilities: !std::env::var("WGPU_SETTINGS_PRIO").is_ok_and(|value| {
                matches!(value.to_ascii_lowercase().as_str(), "webgpu" | "webgl2")
            }),
            ..Default::default()
        }
    }

    /// Request the minimum descriptor-chunk capabilities explicitly even in
    /// the conservative settings mode.
    pub fn retained_renderer() -> Self {
        let mut options = Self::from_env();
        options.required = Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
            | Features::TEXTURE_FORMAT_16BIT_NORM
            | Features::FLOAT32_FILTERABLE
            | Features::TEXTURE_COMPRESSION_BC
            | Features::POLYGON_MODE_LINE
            | Features::TEXTURE_BINDING_ARRAY
            | Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING
            | Features::PARTIALLY_BOUND_BINDING_ARRAY
            | Features::INDIRECT_FIRST_INSTANCE
            | Features::MULTI_DRAW_INDIRECT_COUNT;
        options.required_limits = retained_renderer_limits();
        options
    }
}

/// One descriptor chunk needs at most sixteen sampled textures and four
/// samplers in the conservative profile; additional resident textures use
/// another chunk instead of enlarging every pipeline layout.
pub fn retained_renderer_limits() -> Limits {
    Limits {
        max_sampled_textures_per_shader_stage: 16,
        max_samplers_per_shader_stage: 16,
        max_binding_array_elements_per_shader_stage: 20,
        max_binding_array_sampler_elements_per_shader_stage: 4,
        ..Limits::default()
    }
}

/// Report incompatible limits before any pipeline or resource is created.
pub fn validate_required_limits(required: &Limits, available: &Limits) -> Result<(), String> {
    let mut missing = Vec::new();
    required.check_limits_with_fail_fn(available, false, |name, need, have| {
        missing.push(format!("{name}: required {need}, available {have}"));
    });
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing.join("; "))
    }
}

pub struct GpuRuntime {
    pub instance: Instance,
    pub adapter: Adapter,
    pub device: Device,
    pub queue: Queue,
    pub info: AdapterInfo,
}

impl GpuRuntime {
    pub async fn open(options: &GpuOptions) -> Result<Self, String> {
        let mut desc = InstanceDescriptor::new_without_display_handle();
        // Native runtime backends; GL is available only by an explicit
        // WGPU_BACKEND override on platforms where it was compiled.
        desc.backends = Backends::VULKAN | Backends::METAL | Backends::DX12;
        // Retained GPU-written indirect commands use wgpu's standard
        // validation in release too. Disabling it made map replacement
        // intermittently lose the device on the pipelined renderer.
        let desc = desc.with_env();
        let backends = desc.backends;
        let instance = Instance::new(desc);
        let named = if let Some(name) = &options.adapter_name {
            instance
                .enumerate_adapters(backends)
                .await
                .into_iter()
                .find(|adapter| adapter.get_info().name.to_lowercase().contains(name))
        } else {
            None
        };
        let adapter = match named {
            Some(adapter) => adapter,
            None => instance
                .request_adapter(&RequestAdapterOptions {
                    power_preference: options.power,
                    compatible_surface: None,
                    force_fallback_adapter: options.force_fallback,
                    apply_limit_buckets: false,
                })
                .await
                .map_err(|error| format!("GPU adapter: {error}"))?,
        };
        let info = adapter.get_info();
        let missing = options.required - adapter.features();
        if !missing.is_empty() {
            return Err(format!(
                "GPU {} lacks required features: {missing:?}",
                info.name
            ));
        }
        let mut features = if options.maximum_capabilities {
            adapter.features() - Features::all_experimental_mask()
        } else {
            Features::empty()
        };
        // Avoid PCIe-mapped primary buffers on discrete hardware.
        if info.device_type == DeviceType::DiscreteGpu {
            features.remove(Features::MAPPABLE_PRIMARY_BUFFERS);
        }
        features.remove(Features::PASSTHROUGH_SHADERS);
        features |= options.required;
        let available = adapter.limits();
        validate_required_limits(&options.required_limits, &available)
            .map_err(|error| format!("GPU {} lacks required limits: {error}", info.name))?;
        let limits = if options.maximum_capabilities {
            available
        } else {
            options.required_limits.clone()
        };
        let (device, queue) = adapter
            .request_device(&DeviceDescriptor {
                label: Some("native runtime GPU"),
                required_features: features,
                required_limits: limits,
                ..Default::default()
            })
            .await
            .map_err(|error| format!("GPU device {}: {error}", info.name))?;
        device.set_device_lost_callback(|reason, message| {
            if reason != DeviceLostReason::Destroyed {
                diag::error!(Launch, "native GPU device lost: {reason:?}: {message}");
            }
        });
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            info,
        })
    }
}
