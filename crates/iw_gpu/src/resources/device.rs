//! Native GPU initialization and ownership. The window/render scheduler is
//! deliberately not part of this API.
use wgpu::*;

#[derive(Clone, Debug)]
pub struct GpuOptions {
    pub required: Features,
    pub power: PowerPreference,
    pub adapter_name: Option<String>,
    pub force_fallback: bool,
    pub maximum_capabilities: bool,
}

impl Default for GpuOptions {
    fn default() -> Self {
        Self {
            required: Features::empty(),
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
        features |= options.required;
        let limits = if options.maximum_capabilities {
            adapter.limits()
        } else {
            Limits::default()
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
