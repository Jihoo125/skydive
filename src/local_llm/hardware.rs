use serde::{Deserialize, Serialize};
use std::process::Command;

/// Supported native binary targets for official `llama.cpp` releases.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformTarget {
    WindowsX64,
    LinuxX64,
    MacosArm64,
    MacosX64,
    AndroidArm64,
    AndroidX64,
    Unsupported { os: String, arch: String },
}

impl PlatformTarget {
    pub fn detect() -> Self {
        Self::from_os_arch(std::env::consts::OS, std::env::consts::ARCH)
    }

    pub fn from_os_arch(os: &str, arch: &str) -> Self {
        match (os, arch) {
            ("windows", "x86_64") => Self::WindowsX64,
            ("linux", "x86_64") => Self::LinuxX64,
            ("macos", "aarch64") => Self::MacosArm64,
            ("macos", "x86_64") => Self::MacosX64,
            ("android", "aarch64") => Self::AndroidArm64,
            ("android", "x86_64") => Self::AndroidX64,
            _ => Self::Unsupported {
                os: os.to_string(),
                arch: arch.to_string(),
            },
        }
    }

    pub fn is_supported(&self) -> bool {
        !matches!(self, Self::Unsupported { .. })
    }

    pub fn executable_name(&self) -> &'static str {
        match self {
            Self::WindowsX64 => "llama-server.exe",
            _ => "llama-server",
        }
    }
}

/// Supported inference execution backends for `llama-server`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalBackend {
    Cuda,
    Vulkan,
    Cpu,
}

impl LocalBackend {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Cuda => "cuda",
            Self::Vulkan => "vulkan",
            Self::Cpu => "cpu",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Cuda => "NVIDIA CUDA",
            Self::Vulkan => "Vulkan GPU",
            Self::Cpu => "CPU Only",
        }
    }

    pub fn parse_loose(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "cuda" | "nvidia" => Some(Self::Cuda),
            "vulkan" | "vk" => Some(Self::Vulkan),
            "cpu" => Some(Self::Cpu),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuDeviceInfo {
    pub vendor: String,
    pub name: String,
    /// Dedicated discrete VRAM in MiB, ONLY populated when genuinely dedicated (never shared/unified RAM).
    pub dedicated_vram_mb: Option<u64>,
    /// True for integrated GPUs or shared/unified memory architectures where VRAM is not dedicated.
    pub is_integrated_or_unified: bool,
    pub cuda_compatible: bool,
    pub vulkan_compatible: bool,
    pub driver_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub os: String,
    pub arch: String,
    pub platform_supported: bool,
    pub total_ram_mb: u64,
    pub available_ram_mb: u64,
    pub gpus: Vec<GpuDeviceInfo>,
    /// Highest genuinely dedicated VRAM across detected discrete GPUs, if any.
    pub best_dedicated_vram_mb: Option<u64>,
    pub nvidia_driver_version: Option<String>,
    pub cuda_available: bool,
    pub vulkan_available: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendSelection {
    pub selected: LocalBackend,
    pub auto_recommended: LocalBackend,
    pub is_override: bool,
    pub validated: bool,
    pub warning: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitStatus {
    Recommended,
    CompatibleWithWarning,
    ExceedsMemory,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalVisionModelSpec {
    pub id: String,
    pub display_name: String,
    pub tier_label: String,
    pub architecture: String,
    pub supports_vision: bool,
    pub repo_id: String,
    pub revision: String,
    pub gguf_filename: String,
    pub mmproj_filename: String,
    pub estimated_gguf_bytes: u64,
    pub estimated_mmproj_bytes: u64,
    pub min_recommended_vram_mb: u64,
    pub min_recommended_ram_mb: u64,
    pub kv_cache_mb_per_8k_ctx: u64,
    pub min_llama_cpp_build: u32,
    pub notes: String,
}

impl LocalVisionModelSpec {
    pub fn estimated_total_download_bytes(&self) -> u64 {
        self.estimated_gguf_bytes
            .saturating_add(self.estimated_mmproj_bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRecommendation {
    pub model: LocalVisionModelSpec,
    pub fit: FitStatus,
    pub is_top_pick: bool,
    pub estimated_runtime_memory_mb: u64,
    pub recommended_gpu_layers: i32,
    pub vision_compatible: bool,
    pub warnings: Vec<String>,
    pub rationale: String,
}

/// Curated catalog of vision-capable GGUF + matching `--mmproj` local models aligned with hardware tiers.
/// Every entry explicitly pairs a GGUF weights file with its matching vision projector from the same revision.
pub fn builtin_local_vision_models() -> Vec<LocalVisionModelSpec> {
    vec![
        LocalVisionModelSpec {
            id: "qwen3.5-4b-q4".into(),
            display_name: "Qwen3.5-4B Vision (Q4_K_M)".into(),
            tier_label: "6–8 GB VRAM (Balanced Starter)".into(),
            architecture: "qwen3vl".into(),
            supports_vision: true,
            repo_id: "unsloth/Qwen3.5-4B-GGUF".into(),
            revision: "main".into(),
            gguf_filename: "Qwen3.5-4B-Q4_K_M.gguf".into(),
            mmproj_filename: "mmproj-F16.gguf".into(),
            estimated_gguf_bytes: 2_850_000_000,
            estimated_mmproj_bytes: 520_000_000,
            min_recommended_vram_mb: 5_500,
            min_recommended_ram_mb: 8_192,
            kv_cache_mb_per_8k_ctx: 512,
            min_llama_cpp_build: 4800,
            notes: "Fast desktop vision model sized for 6–8 GB GPUs or 16 GB RAM CPU/Vulkan systems.".into(),
        },
        LocalVisionModelSpec {
            id: "qwen3.5-9b-q4".into(),
            display_name: "Qwen3.5-9B Vision (Q4_K_M)".into(),
            tier_label: "8–12 GB VRAM (Optional Step-Up)".into(),
            architecture: "qwen3vl".into(),
            supports_vision: true,
            repo_id: "unsloth/Qwen3.5-9B-GGUF".into(),
            revision: "main".into(),
            gguf_filename: "Qwen3.5-9B-Q4_K_M.gguf".into(),
            mmproj_filename: "mmproj-F16.gguf".into(),
            estimated_gguf_bytes: 5_800_000_000,
            estimated_mmproj_bytes: 620_000_000,
            min_recommended_vram_mb: 8_192,
            min_recommended_ram_mb: 12_288,
            kv_cache_mb_per_8k_ctx: 768,
            min_llama_cpp_build: 4800,
            notes: "Stronger UI reasoning on 8 GB+ VRAM when memory permits; may need partial CPU offload on tight 8 GB cards.".into(),
        },
        LocalVisionModelSpec {
            id: "qwen3.5-27b-q4".into(),
            display_name: "Qwen3.5-27B Vision (Q4_K_M)".into(),
            tier_label: "16–24 GB VRAM (High Accuracy)".into(),
            architecture: "qwen3vl".into(),
            supports_vision: true,
            repo_id: "unsloth/Qwen3.5-27B-GGUF".into(),
            revision: "main".into(),
            gguf_filename: "Qwen3.5-27B-Q4_K_M.gguf".into(),
            mmproj_filename: "mmproj-F16.gguf".into(),
            estimated_gguf_bytes: 16_600_000_000,
            estimated_mmproj_bytes: 850_000_000,
            min_recommended_vram_mb: 16_384,
            min_recommended_ram_mb: 24_576,
            kv_cache_mb_per_8k_ctx: 1_536,
            min_llama_cpp_build: 4800,
            notes: "High-precision desktop planning and visual grounding for 16–24 GB dedicated GPUs.".into(),
        },
        LocalVisionModelSpec {
            id: "qwen4-35b-a3b-q4".into(),
            display_name: "Qwen4-35B-A3B MoE Vision (Q4_K_M)".into(),
            tier_label: "High System RAM / Unified Memory (32 GB+)".into(),
            architecture: "qwen4moe_vl".into(),
            supports_vision: true,
            repo_id: "unsloth/Qwen4-35B-A3B-GGUF".into(),
            revision: "main".into(),
            gguf_filename: "Qwen4-35B-A3B-Q4_K_M.gguf".into(),
            mmproj_filename: "mmproj-F16.gguf".into(),
            estimated_gguf_bytes: 21_400_000_000,
            estimated_mmproj_bytes: 950_000_000,
            min_recommended_vram_mb: 24_576,
            min_recommended_ram_mb: 32_768,
            kv_cache_mb_per_8k_ctx: 1_536,
            min_llama_cpp_build: 5000,
            notes: "Optional sparse MoE tier for high system RAM (32–64 GB+) or large unified memory workstations.".into(),
        },
    ]
}

pub fn find_model_spec(model_id: &str) -> Option<LocalVisionModelSpec> {
    let q = model_id.trim().to_ascii_lowercase();
    builtin_local_vision_models()
        .into_iter()
        .find(|m| m.id.to_ascii_lowercase() == q)
}

/// Verifies that a model entry has explicit vision support, a matching `.gguf` projector,
/// and meets minimum `llama.cpp` release requirements when a build number is known.
pub fn verify_model_vision_compatibility(
    model: &LocalVisionModelSpec,
    llama_build_number: Option<u32>,
) -> Result<(), String> {
    if !model.supports_vision {
        return Err(format!(
            "Model '{}' is marked text-only and does not support vision/image inputs.",
            model.display_name
        ));
    }
    if model.gguf_filename.trim().is_empty()
        || !model.gguf_filename.to_ascii_lowercase().ends_with(".gguf")
    {
        return Err(format!(
            "Model '{}' has an invalid GGUF weights filename '{}'.",
            model.display_name, model.gguf_filename
        ));
    }
    if model.mmproj_filename.trim().is_empty()
        || !model.mmproj_filename.to_ascii_lowercase().ends_with(".gguf")
    {
        return Err(format!(
            "Model '{}' is missing a compatible GGUF vision projector (--mmproj).",
            model.display_name
        ));
    }
    if model.repo_id.trim().is_empty() || model.revision.trim().is_empty() {
        return Err(format!(
            "Model '{}' must declare both a repository ID and revision so GGUF and mmproj stay paired.",
            model.display_name
        ));
    }
    if let Some(build) = llama_build_number {
        if build < model.min_llama_cpp_build {
            return Err(format!(
                "Model '{}' ({}) requires llama.cpp build >= b{}, but installed build is b{}.",
                model.display_name, model.architecture, model.min_llama_cpp_build, build
            ));
        }
    }
    Ok(())
}

/// Parses numeric llama.cpp build tag like `"b5120"` -> `Some(5120)`.
pub fn parse_llama_build_number(tag: &str) -> Option<u32> {
    let trimmed = tag.trim().trim_start_matches(['b', 'B', 'v', 'V']);
    let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u32>().ok()
    }
}

/// Estimates runtime memory footprint in MiB including GGUF weights, vision projector,
/// scaled KV cache for `context_size`, and OS/runtime headroom (~1024 MiB).
pub fn estimate_runtime_memory_mb(model: &LocalVisionModelSpec, context_size: u32) -> u64 {
    let gguf_mb = model.estimated_gguf_bytes / (1024 * 1024);
    let mmproj_mb = model.estimated_mmproj_bytes / (1024 * 1024);
    let ctx = context_size.clamp(2048, 65536) as u64;
    let kv_mb = ((model.kv_cache_mb_per_8k_ctx * ctx) + 4096) / 8192;
    let os_overhead_mb = 1024;
    gguf_mb + mmproj_mb + kv_mb + os_overhead_mb
}

/// Selects the highest-priority valid inference backend (`CUDA > Vulkan > CPU`)
/// and validates optional manual user overrides gracefully.
pub fn select_best_backend(
    hw: &HardwareProfile,
    override_backend: Option<LocalBackend>,
) -> BackendSelection {
    let auto_recommended = if hw.platform_supported && hw.cuda_available {
        LocalBackend::Cuda
    } else if hw.platform_supported && hw.vulkan_available {
        LocalBackend::Vulkan
    } else {
        LocalBackend::Cpu
    };

    let auto_reason = match auto_recommended {
        LocalBackend::Cuda => format!(
            "Compatible NVIDIA GPU & driver ({}) detected; CUDA selected for fastest local vision inference.",
            hw.nvidia_driver_version.as_deref().unwrap_or("active")
        ),
        LocalBackend::Vulkan => {
            "CUDA unavailable; Vulkan runtime & compatible GPU detected.".into()
        }
        LocalBackend::Cpu => {
            "No usable CUDA or Vulkan GPU backend detected; falling back safely to CPU inference."
                .into()
        }
    };

    if let Some(manual) = override_backend {
        let (validated, warning) = match manual {
            LocalBackend::Cuda => {
                if hw.cuda_available {
                    (true, None)
                } else {
                    (
                        false,
                        Some(
                            "CUDA override selected, but no compatible NVIDIA GPU/driver was detected. Startup may fail; switch to Vulkan or CPU if needed."
                                .into(),
                        ),
                    )
                }
            }
            LocalBackend::Vulkan => {
                if hw.vulkan_available {
                    (true, None)
                } else {
                    (
                        false,
                        Some(
                            "Vulkan override selected, but no Vulkan runtime/device was detected. Switch to CPU if initialization fails."
                                .into(),
                        ),
                    )
                }
            }
            LocalBackend::Cpu => (true, None),
        };
        BackendSelection {
            selected: manual,
            auto_recommended,
            is_override: true,
            validated,
            warning,
            reason: format!("Manual backend override: {}.", manual.label()),
        }
    } else {
        BackendSelection {
            selected: auto_recommended,
            auto_recommended,
            is_override: false,
            validated: hw.platform_supported,
            warning: if hw.platform_supported {
                None
            } else {
                Some(format!(
                    "Platform {}/{} is not supported for prebuilt llama.cpp binaries.",
                    hw.os, hw.arch
                ))
            },
            reason: auto_reason,
        }
    }
}

/// Recommends vision models ranked and annotated for the user's detected hardware, backend, and context window.
pub fn recommend_models(
    hw: &HardwareProfile,
    backend: LocalBackend,
    context_size: u32,
    llama_build_number: Option<u32>,
) -> Vec<ModelRecommendation> {
    let models = builtin_local_vision_models();
    let vram_mb = match backend {
        LocalBackend::Cpu => 0,
        LocalBackend::Cuda | LocalBackend::Vulkan => hw.best_dedicated_vram_mb.unwrap_or(0),
    };
    let ram_mb = hw.total_ram_mb;
    let has_only_integrated_gpu = hw.best_dedicated_vram_mb.is_none()
        && hw.gpus.iter().any(|g| g.is_integrated_or_unified);

    let mut recs: Vec<ModelRecommendation> = models
        .into_iter()
        .map(|model| {
            let runtime_mb = estimate_runtime_memory_mb(&model, context_size);
            let compat = verify_model_vision_compatibility(&model, llama_build_number);
            let mut warnings = Vec::new();
            let vision_compatible = match &compat {
                Ok(()) => true,
                Err(msg) => {
                    warnings.push(msg.clone());
                    false
                }
            };

            let (fit, gpu_layers, rationale) = match backend {
                LocalBackend::Cuda | LocalBackend::Vulkan if vram_mb > 0 => {
                    // Reserve 1024 MiB of discrete VRAM headroom for desktop display compositor / driver spikes
                    let comfortable_vram_mb = runtime_mb.saturating_add(1024);
                    if vram_mb >= comfortable_vram_mb {
                        (
                            FitStatus::Recommended,
                            99,
                            format!(
                                "Fits comfortably in dedicated VRAM (~{} MB needed vs {} MB VRAM) with full GPU offload.",
                                runtime_mb, vram_mb
                            ),
                        )
                    } else if vram_mb >= 4_096 && ram_mb >= runtime_mb {
                        let gguf_mb = (model.estimated_gguf_bytes / (1024 * 1024)).max(1);
                        let usable_vram = vram_mb.saturating_sub(1_280);
                        let partial_layers = if vram_mb >= runtime_mb {
                            99
                        } else {
                            (((usable_vram as f64 / gguf_mb as f64) * 32.0).floor() as i32)
                                .clamp(4, 36)
                        };
                        warnings.push(format!(
                            "Tight VRAM budget: estimated memory (~{} MB with {} ctx + mmproj + OS overhead) leaves little headroom on {} MB VRAM; partial GPU offload (-ngl {}) or reducing context size may be needed.",
                            runtime_mb, context_size, vram_mb, partial_layers
                        ));
                        (
                            FitStatus::CompatibleWithWarning,
                            partial_layers,
                            format!(
                                "Fits tightly using {} MB VRAM + {} MB system RAM (-ngl {}).",
                                vram_mb, ram_mb, partial_layers
                            ),
                        )
                    } else {
                        warnings.push(format!(
                            "May exceed available memory: requires ~{} MB total (weights + vision projector + KV cache + OS overhead), detected {} MB VRAM / {} MB RAM.",
                            runtime_mb, vram_mb, ram_mb
                        ));
                        (
                            FitStatus::ExceedsMemory,
                            0,
                            "Insufficient VRAM and system RAM for comfortable inference.".into(),
                        )
                    }
                }
                _ => {
                    if has_only_integrated_gpu && backend != LocalBackend::Cpu {
                        warnings.push(
                            "Integrated or unified GPU memory detected; not counted as dedicated VRAM. Memory is shared with the OS."
                                .into(),
                        );
                    }
                    // High-RAM / unified-memory or CPU execution path
                    let effective_budget_mb = (ram_mb as f64 * 0.80) as u64;
                    if effective_budget_mb >= runtime_mb {
                        let is_high_ram_tier = model.id == "qwen4-35b-a3b-q4";
                        let fit = if is_high_ram_tier && ram_mb >= 32_768 {
                            FitStatus::Recommended
                        } else if model.id == "qwen3.5-4b-q4" {
                            FitStatus::Recommended
                        } else {
                            warnings.push(
                                "Running a large model without dedicated VRAM uses system RAM and will have noticeably higher latency."
                                    .into(),
                            );
                            FitStatus::CompatibleWithWarning
                        };
                        let ngl = if backend == LocalBackend::Vulkan && has_only_integrated_gpu {
                            // Conservative partial offload for integrated Vulkan GPUs
                            16
                        } else {
                            0
                        };
                        (
                            fit,
                            ngl,
                            format!(
                                "Fits in system RAM (~{} MB needed of {} MB total).",
                                runtime_mb, ram_mb
                            ),
                        )
                    } else {
                        warnings.push(format!(
                            "Exceeds safe available system RAM (~{} MB required including KV cache, projector, and OS headroom; system has {} MB RAM).",
                            runtime_mb, ram_mb
                        ));
                        (
                            FitStatus::ExceedsMemory,
                            0,
                            "Not enough available memory for this model tier.".into(),
                        )
                    }
                }
            };

            let final_fit = if !vision_compatible {
                FitStatus::ExceedsMemory
            } else {
                fit
            };

            ModelRecommendation {
                model,
                fit: final_fit,
                is_top_pick: false,
                estimated_runtime_memory_mb: runtime_mb,
                recommended_gpu_layers: gpu_layers,
                vision_compatible,
                warnings,
                rationale,
            }
        })
        .collect();

    // Pick single top recommendation aligned with Section 3.3 tiers:
    // - 16–24 GB+ VRAM -> Qwen3.5-27B Q4
    // - 6–15 GB VRAM -> Qwen3.5-4B (or 9B if >= 10 GB VRAM cleanly fits)
    // - High system RAM (>= 32 GB) with no 16 GB+ discrete GPU -> Qwen4-35B-A3B if fits, else Qwen3.5-4B
    // - Otherwise -> Qwen3.5-4B
    let preferred_id = if vram_mb >= 18_500 {
        "qwen3.5-27b-q4"
    } else if vram_mb >= 10_000 {
        "qwen3.5-9b-q4"
    } else if vram_mb >= 5_500 {
        "qwen3.5-4b-q4"
    } else if ram_mb >= 32_768 {
        "qwen4-35b-a3b-q4"
    } else {
        "qwen3.5-4b-q4"
    };

    let top_idx = recs
        .iter()
        .position(|r| r.model.id == preferred_id && r.fit != FitStatus::ExceedsMemory)
        .or_else(|| recs.iter().position(|r| r.fit == FitStatus::Recommended))
        .or_else(|| {
            recs.iter()
                .position(|r| r.fit == FitStatus::CompatibleWithWarning)
        })
        .or_else(|| if recs.is_empty() { None } else { Some(0) });

    if let Some(idx) = top_idx {
        recs[idx].is_top_pick = true;
    }

    recs
}

/// Parses `nvidia-smi --query-gpu=name,memory.total,memory.free,driver_version --format=csv,noheader,nounits`.
pub fn parse_nvidia_smi_csv(raw: &str) -> Vec<GpuDeviceInfo> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split(',').map(|s| s.trim()).collect();
        if cols.len() < 4 {
            continue;
        }
        let name = cols[0].to_string();
        let total_mb = cols[1].parse::<u64>().ok();
        let driver = cols[3].to_string();
        // CUDA 12 builds require NVIDIA driver >= 525 (conservative check; still parse major)
        let driver_major = driver
            .split('.')
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let cuda_ok = driver_major >= 525;
        out.push(GpuDeviceInfo {
            vendor: "NVIDIA".into(),
            name,
            dedicated_vram_mb: total_mb,
            is_integrated_or_unified: false,
            cuda_compatible: cuda_ok,
            vulkan_compatible: true,
            driver_version: if driver.is_empty() {
                None
            } else {
                Some(driver)
            },
        });
    }
    out
}

/// Parses Linux `/proc/meminfo` returning `(total_mb, available_mb)`.
pub fn parse_proc_meminfo(raw: &str) -> (u64, u64) {
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    let mut free_kb = 0u64;
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest
                .split_whitespace()
                .next()
                .and_then(|n| n.parse::<u64>().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest
                .split_whitespace()
                .next()
                .and_then(|n| n.parse::<u64>().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemFree:") {
            free_kb = rest
                .split_whitespace()
                .next()
                .and_then(|n| n.parse::<u64>().ok())
                .unwrap_or(0);
        }
    }
    let avail = if avail_kb > 0 { avail_kb } else { free_kb };
    (total_kb / 1024, avail / 1024)
}

/// Parses `vulkaninfo --summary` output into GPU devices (marking integrated GPUs conservatively).
pub fn parse_vulkaninfo_summary(raw: &str) -> Vec<GpuDeviceInfo> {
    let mut out = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cur_integrated = false;

    let flush = |out: &mut Vec<GpuDeviceInfo>, name: &mut Option<String>, integrated: &mut bool| {
        if let Some(n) = name.take() {
            let lower = n.to_ascii_lowercase();
            let is_cpu_sw = lower.contains("llvmpipe")
                || lower.contains("swiftshader")
                || lower.contains("microsoft basic render");
            if !is_cpu_sw {
                let vendor = if lower.contains("nvidia") {
                    "NVIDIA"
                } else if lower.contains("amd") || lower.contains("radeon") {
                    "AMD"
                } else if lower.contains("intel") {
                    "Intel"
                } else {
                    "GPU"
                };
                out.push(GpuDeviceInfo {
                    vendor: vendor.into(),
                    name: n,
                    dedicated_vram_mb: None,
                    is_integrated_or_unified: *integrated
                        || lower.contains("uhd graphics")
                        || lower.contains("iris")
                        || lower.contains("radeon graphics")
                        || lower.contains("vega")
                        || lower.contains("apple"),
                    cuda_compatible: false,
                    vulkan_compatible: true,
                    driver_version: None,
                });
            }
        }
        *integrated = false;
    };

    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with("GPU") && t.ends_with(':') {
            flush(&mut out, &mut cur_name, &mut cur_integrated);
        } else if let Some((_, rhs)) = t.split_once("deviceName") {
            let val = rhs.trim().trim_start_matches('=').trim();
            if !val.is_empty() {
                cur_name = Some(val.to_string());
            }
        } else if t.contains("deviceType") {
            let upper = t.to_ascii_uppercase();
            if upper.contains("INTEGRATED_GPU") || upper.contains("CPU") {
                cur_integrated = true;
            }
        }
    }
    flush(&mut out, &mut cur_name, &mut cur_integrated);
    out
}

/// Parses macOS `system_profiler SPDisplaysDataType -json` GPU entries into `GpuDeviceInfo`.
pub fn parse_macos_gpu_json(raw_json: &str) -> Vec<GpuDeviceInfo> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_json) else {
        return Vec::new();
    };
    let Some(gpus) = val.get("SPDisplaysDataType").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let vram_re = regex::Regex::new(r"(?i)(\d+)\s*(GB|MB)").expect("valid macos vram regex");
    let mut out = Vec::new();
    for g in gpus {
        let name = g
            .get("sppci_model")
            .or_else(|| g.get("_name"))
            .and_then(|v| v.as_str())
            .unwrap_or("macOS GPU")
            .to_string();
        let lower = name.to_ascii_lowercase();
        let vram_raw = g
            .get("spdisplays_vram")
            .or_else(|| g.get("spdisplays_vram_shared"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let is_shared = g.get("spdisplays_vram_shared").is_some()
            || lower.contains("intel")
            || lower.contains("uhd")
            || lower.contains("iris");
        let vram_mb = vram_re.captures(vram_raw).map(|c| {
            let n: u64 = c[1].parse().unwrap_or(0);
            if c[2].eq_ignore_ascii_case("GB") {
                n * 1024
            } else {
                n
            }
        });
        let vendor = if lower.contains("amd") || lower.contains("radeon") {
            "AMD"
        } else if lower.contains("intel") {
            "Intel"
        } else if lower.contains("nvidia") {
            "NVIDIA"
        } else {
            "Apple/Other"
        };
        out.push(GpuDeviceInfo {
            vendor: vendor.into(),
            name,
            dedicated_vram_mb: if is_shared { None } else { vram_mb },
            is_integrated_or_unified: is_shared,
            cuda_compatible: false,
            vulkan_compatible: false,
            driver_version: None,
        });
    }
    out
}

fn detect_system_ram_mb() -> (u64, u64) {
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        let ok = unsafe { GlobalMemoryStatusEx(&mut status).is_ok() };
        if ok {
            let total_mb = status.ullTotalPhys / (1024 * 1024);
            let avail_mb = status.ullAvailPhys / (1024 * 1024);
            return (total_mb, avail_mb);
        }
        (0, 0)
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        if let Ok(raw) = std::fs::read_to_string("/proc/meminfo") {
            return parse_proc_meminfo(&raw);
        }
        (0, 0)
    }
    #[cfg(target_os = "macos")]
    {
        let total_mb = run_probe_command("/usr/sbin/sysctl", &["-n", "hw.memsize"])
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|b| b / (1024 * 1024))
            .unwrap_or(0);
        let avail_mb = (total_mb * 3) / 5;
        (total_mb, avail_mb)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
    {
        (0, 0)
    }
}

fn run_probe_command(program: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn detect_vulkan_runtime_present() -> bool {
    #[cfg(windows)]
    {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        std::path::Path::new(&root)
            .join("System32")
            .join("vulkan-1.dll")
            .is_file()
    }
    #[cfg(target_os = "linux")]
    {
        [
            "/usr/lib/x86_64-linux-gnu/libvulkan.so.1",
            "/usr/lib64/libvulkan.so.1",
            "/usr/lib/libvulkan.so.1",
            "/lib/x86_64-linux-gnu/libvulkan.so.1",
        ]
        .iter()
        .any(|p| std::path::Path::new(p).exists())
    }
    #[cfg(target_os = "android")]
    {
        [
            "/system/lib64/libvulkan.so",
            "/vendor/lib64/libvulkan.so",
            "/system/lib/libvulkan.so",
        ]
        .iter()
        .any(|p| std::path::Path::new(p).exists())
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
    {
        false
    }
}

/// Probes local system hardware safely without requiring elevated privileges or crashing when drivers are missing.
pub fn detect_hardware_profile() -> HardwareProfile {
    let target = PlatformTarget::detect();
    let (total_ram_mb, available_ram_mb) = detect_system_ram_mb();
    let mut gpus = Vec::new();
    let mut notes = Vec::new();

    // 1. NVIDIA GPU / CUDA detection via nvidia-smi (no shell interpolation)
    if let Some(csv) = run_probe_command(
        "nvidia-smi",
        &[
            "--query-gpu=name,memory.total,memory.free,driver_version",
            "--format=csv,noheader,nounits",
        ],
    ) {
        let nvidia_gpus = parse_nvidia_smi_csv(&csv);
        if !nvidia_gpus.is_empty() {
            if nvidia_gpus.iter().all(|g| !g.cuda_compatible) {
                notes.push(
                    "NVIDIA GPU detected, but driver version appears older than CUDA 12 minimum (525+); falling back to Vulkan or CPU."
                        .into(),
                );
            }
            gpus.extend(nvidia_gpus);
        }
    }

    // 2. Vulkan detection via vulkaninfo --summary (if installed) + runtime library check
    let vulkan_lib_present = detect_vulkan_runtime_present();
    if let Some(vk_out) = run_probe_command("vulkaninfo", &["--summary"]) {
        for vk_gpu in parse_vulkaninfo_summary(&vk_out) {
            let already = gpus
                .iter()
                .any(|g| g.name.eq_ignore_ascii_case(&vk_gpu.name));
            if !already {
                gpus.push(vk_gpu);
            }
        }
    }

    // 3. Linux sysfs fallback for AMD/Intel discrete VRAM when vulkaninfo isn't installed
    #[cfg(target_os = "linux")]
    {
        if gpus.is_empty() {
            if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
                for entry in entries.flatten() {
                    let fname = entry.file_name().to_string_lossy().to_string();
                    if !fname.starts_with("card") || fname.contains('-') {
                        continue;
                    }
                    let vram_path = entry.path().join("device/mem_info_vram_total");
                    if let Ok(raw) = std::fs::read_to_string(&vram_path) {
                        if let Ok(bytes) = raw.trim().parse::<u64>() {
                            let mb = bytes / (1024 * 1024);
                            // Only treat >= 2048 MB sysfs VRAM as likely dedicated discrete GPU
                            let is_discrete = mb >= 2048;
                            gpus.push(GpuDeviceInfo {
                                vendor: "GPU".into(),
                                name: format!("DRM Device ({})", fname),
                                dedicated_vram_mb: if is_discrete { Some(mb) } else { None },
                                is_integrated_or_unified: !is_discrete,
                                cuda_compatible: false,
                                vulkan_compatible: vulkan_lib_present,
                                driver_version: None,
                            });
                        }
                    }
                }
            }
        }
    }

    // 3b. macOS GPU detection via system_profiler SPDisplaysDataType -json
    #[cfg(target_os = "macos")]
    {
        if let Some(json_out) =
            run_probe_command("/usr/sbin/system_profiler", &["SPDisplaysDataType", "-json"])
        {
            for mac_gpu in parse_macos_gpu_json(&json_out) {
                if !gpus
                    .iter()
                    .any(|g| g.name.eq_ignore_ascii_case(&mac_gpu.name))
                {
                    gpus.push(mac_gpu);
                }
            }
        }
    }

    // 3c. Android SoC Vulkan detection (mobile unified memory is never treated as dedicated VRAM)
    #[cfg(target_os = "android")]
    {
        if gpus.is_empty() && vulkan_lib_present {
            gpus.push(GpuDeviceInfo {
                vendor: "Mobile SoC".into(),
                name: "Android Vulkan GPU (Unified Memory)".into(),
                dedicated_vram_mb: None,
                is_integrated_or_unified: true,
                cuda_compatible: false,
                vulkan_compatible: true,
                driver_version: None,
            });
            notes.push(
                "Android mobile SoC shares system RAM with the GPU; unified memory is not counted as dedicated discrete VRAM."
                    .into(),
            );
        }
    }

    let nvidia_driver_version = gpus
        .iter()
        .find(|g| g.vendor == "NVIDIA")
        .and_then(|g| g.driver_version.clone());

    let cuda_available = gpus.iter().any(|g| g.cuda_compatible);
    let vulkan_available =
        vulkan_lib_present && (gpus.iter().any(|g| g.vulkan_compatible) || cfg!(windows));

    let best_dedicated_vram_mb = gpus
        .iter()
        .filter(|g| !g.is_integrated_or_unified)
        .filter_map(|g| g.dedicated_vram_mb)
        .max();

    if gpus.is_empty() {
        notes.push(
            "No discrete GPU detected via nvidia-smi or vulkaninfo; Open Skydive will use Vulkan (if available) or CPU inference."
                .into(),
        );
    }

    HardwareProfile {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        platform_supported: target.is_supported(),
        total_ram_mb,
        available_ram_mb,
        gpus,
        best_dedicated_vram_mb,
        nvidia_driver_version,
        cuda_available,
        vulkan_available,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_hw(
        os: &str,
        arch: &str,
        ram_mb: u64,
        vram_mb: Option<u64>,
        cuda: bool,
        vulkan: bool,
        integrated_only: bool,
    ) -> HardwareProfile {
        let mut gpus = Vec::new();
        if let Some(v) = vram_mb {
            gpus.push(GpuDeviceInfo {
                vendor: if cuda { "NVIDIA".into() } else { "AMD".into() },
                name: if cuda {
                    "NVIDIA GeForce RTX".into()
                } else {
                    "AMD Radeon RX".into()
                },
                dedicated_vram_mb: Some(v),
                is_integrated_or_unified: false,
                cuda_compatible: cuda,
                vulkan_compatible: vulkan,
                driver_version: if cuda { Some("560.94".into()) } else { None },
            });
        } else if integrated_only {
            gpus.push(GpuDeviceInfo {
                vendor: "Intel".into(),
                name: "Intel Iris Xe Graphics".into(),
                dedicated_vram_mb: None,
                is_integrated_or_unified: true,
                cuda_compatible: false,
                vulkan_compatible: vulkan,
                driver_version: None,
            });
        }
        HardwareProfile {
            os: os.into(),
            arch: arch.into(),
            platform_supported: PlatformTarget::from_os_arch(os, arch).is_supported(),
            total_ram_mb: ram_mb,
            available_ram_mb: (ram_mb * 3) / 4,
            gpus,
            best_dedicated_vram_mb: vram_mb,
            nvidia_driver_version: if cuda { Some("560.94".into()) } else { None },
            cuda_available: cuda,
            vulkan_available: vulkan,
            notes: Vec::new(),
        }
    }

    #[test]
    fn detects_supported_and_unsupported_os_arch_targets() {
        assert_eq!(
            PlatformTarget::from_os_arch("windows", "x86_64"),
            PlatformTarget::WindowsX64
        );
        assert_eq!(
            PlatformTarget::from_os_arch("linux", "x86_64"),
            PlatformTarget::LinuxX64
        );
        assert_eq!(
            PlatformTarget::from_os_arch("macos", "aarch64"),
            PlatformTarget::MacosArm64
        );
        assert_eq!(
            PlatformTarget::from_os_arch("macos", "x86_64"),
            PlatformTarget::MacosX64
        );
        assert_eq!(
            PlatformTarget::from_os_arch("android", "aarch64"),
            PlatformTarget::AndroidArm64
        );
        assert_eq!(
            PlatformTarget::from_os_arch("android", "x86_64"),
            PlatformTarget::AndroidX64
        );
        assert!(PlatformTarget::MacosArm64.is_supported());
        assert!(PlatformTarget::MacosX64.is_supported());
        assert!(PlatformTarget::AndroidArm64.is_supported());
        assert!(PlatformTarget::AndroidX64.is_supported());
        assert!(!PlatformTarget::from_os_arch("freebsd", "x86_64").is_supported());
        assert_eq!(PlatformTarget::WindowsX64.executable_name(), "llama-server.exe");
        assert_eq!(PlatformTarget::LinuxX64.executable_name(), "llama-server");
        assert_eq!(PlatformTarget::MacosArm64.executable_name(), "llama-server");
        assert_eq!(PlatformTarget::MacosX64.executable_name(), "llama-server");
        assert_eq!(PlatformTarget::AndroidArm64.executable_name(), "llama-server");
        assert_eq!(PlatformTarget::AndroidX64.executable_name(), "llama-server");

        let mac_gpus = parse_macos_gpu_json(
            r#"{"SPDisplaysDataType":[{"sppci_model":"AMD Radeon Pro 5500M","spdisplays_vram":"8 GB"},{"sppci_model":"Intel UHD Graphics 630","spdisplays_vram_shared":"1536 MB"}]}"#,
        );
        assert_eq!(mac_gpus.len(), 2);
        assert_eq!(mac_gpus[0].dedicated_vram_mb, Some(8192));
        assert!(!mac_gpus[0].is_integrated_or_unified);
        assert_eq!(mac_gpus[1].dedicated_vram_mb, None);
        assert!(mac_gpus[1].is_integrated_or_unified);
    }

    #[test]
    fn prioritizes_cuda_then_vulkan_then_cpu_and_validates_overrides() {
        let cuda_hw = sample_hw("windows", "x86_64", 32_768, Some(16_384), true, true, false);
        let sel = select_best_backend(&cuda_hw, None);
        assert_eq!(sel.selected, LocalBackend::Cuda);
        assert!(sel.validated);
        assert!(!sel.is_override);

        let vk_hw = sample_hw("linux", "x86_64", 16_384, Some(8_192), false, true, false);
        let sel_vk = select_best_backend(&vk_hw, None);
        assert_eq!(sel_vk.selected, LocalBackend::Vulkan);
        assert!(sel_vk.validated);

        let cpu_hw = sample_hw("linux", "x86_64", 16_384, None, false, false, false);
        let sel_cpu = select_best_backend(&cpu_hw, None);
        assert_eq!(sel_cpu.selected, LocalBackend::Cpu);
        assert!(sel_cpu.validated);

        // Overriding to CUDA on CPU-only machine produces warning & validated=false
        let bad_override = select_best_backend(&cpu_hw, Some(LocalBackend::Cuda));
        assert_eq!(bad_override.selected, LocalBackend::Cuda);
        assert!(bad_override.is_override);
        assert!(!bad_override.validated);
        assert!(bad_override.warning.is_some());
    }

    #[test]
    fn parses_nvidia_smi_meminfo_and_vulkaninfo_gracefully() {
        let gpus = parse_nvidia_smi_csv("NVIDIA GeForce RTX 4070, 12288, 11800, 560.94\n");
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].dedicated_vram_mb, Some(12288));
        assert!(gpus[0].cuda_compatible);

        // Old NVIDIA driver < 525 should not be marked CUDA 12 compatible
        let old = parse_nvidia_smi_csv("NVIDIA GTX 1060, 6144, 5900, 470.199\n");
        assert_eq!(old.len(), 1);
        assert!(!old[0].cuda_compatible);

        let (tot, avail) = parse_proc_meminfo(
            "MemTotal:       32854016 kB\nMemFree:         2048000 kB\nMemAvailable:   24576000 kB\n",
        );
        assert_eq!(tot, 32084);
        assert_eq!(avail, 24000);

        let vk = parse_vulkaninfo_summary(
            "GPU0:\n\tdeviceType = PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU\n\tdeviceName = Intel(R) Iris(R) Xe Graphics\nGPU1:\n\tdeviceType = PHYSICAL_DEVICE_TYPE_CPU\n\tdeviceName = llvmpipe (LLVM 15)\n",
        );
        assert_eq!(vk.len(), 1);
        assert!(vk[0].is_integrated_or_unified);
        assert_eq!(vk[0].dedicated_vram_mb, None);
    }

    #[test]
    fn recommends_models_by_vram_tier_and_warns_on_insufficient_memory() {
        // 8 GB VRAM -> Qwen3.5-4B top pick, Qwen3.5-9B compatible with warning, 27B exceeds/warns
        let hw_8gb = sample_hw("windows", "x86_64", 16_384, Some(8_192), true, true, false);
        let recs_8 = recommend_models(&hw_8gb, LocalBackend::Cuda, 8192, Some(5100));
        let top_8 = recs_8.iter().find(|r| r.is_top_pick).unwrap();
        assert_eq!(top_8.model.id, "qwen3.5-4b-q4");
        assert_eq!(top_8.fit, FitStatus::Recommended);

        let r9 = recs_8.iter().find(|r| r.model.id == "qwen3.5-9b-q4").unwrap();
        assert_eq!(r9.fit, FitStatus::CompatibleWithWarning);
        assert!(!r9.warnings.is_empty());

        let r27 = recs_8.iter().find(|r| r.model.id == "qwen3.5-27b-q4").unwrap();
        assert_eq!(r27.fit, FitStatus::ExceedsMemory);
        assert!(!r27.warnings.is_empty());

        // 24 GB VRAM -> Qwen3.5-27B top pick
        let hw_24gb = sample_hw("windows", "x86_64", 32_768, Some(24_576), true, true, false);
        let recs_24 = recommend_models(&hw_24gb, LocalBackend::Cuda, 8192, Some(5100));
        let top_24 = recs_24.iter().find(|r| r.is_top_pick).unwrap();
        assert_eq!(top_24.model.id, "qwen3.5-27b-q4");
        assert_eq!(top_24.fit, FitStatus::Recommended);

        // 64 GB high system RAM / unified memory without discrete GPU -> Qwen4-35B-A3B top pick
        let hw_unified = sample_hw("linux", "x86_64", 65_536, None, false, true, true);
        let recs_u = recommend_models(&hw_unified, LocalBackend::Vulkan, 8192, Some(5100));
        let top_u = recs_u.iter().find(|r| r.is_top_pick).unwrap();
        assert_eq!(top_u.model.id, "qwen4-35b-a3b-q4");
        assert_eq!(top_u.fit, FitStatus::Recommended);
        // Must warn that integrated GPU is not dedicated VRAM
        assert!(top_u.warnings.iter().any(|w| w.contains("Integrated or unified")));

        // Low-RAM 4 GB machine -> every model warns / exceeds memory
        let hw_low = sample_hw("linux", "x86_64", 4_096, None, false, false, false);
        let recs_low = recommend_models(&hw_low, LocalBackend::Cpu, 8192, Some(5100));
        assert!(recs_low.iter().all(|r| r.fit == FitStatus::ExceedsMemory));
        assert!(recs_low.iter().all(|r| !r.warnings.is_empty()));
    }

    #[test]
    fn rejects_text_only_or_incompatible_vision_models() {
        let mut bad = builtin_local_vision_models()[0].clone();
        bad.supports_vision = false;
        assert!(verify_model_vision_compatibility(&bad, Some(5100)).is_err());

        let mut no_mmproj = builtin_local_vision_models()[0].clone();
        no_mmproj.mmproj_filename = "".into();
        assert!(verify_model_vision_compatibility(&no_mmproj, Some(5100)).is_err());

        let good = builtin_local_vision_models()[0].clone();
        assert!(verify_model_vision_compatibility(&good, Some(5100)).is_ok());
        assert!(verify_model_vision_compatibility(&good, Some(3000)).is_err());
    }
}
