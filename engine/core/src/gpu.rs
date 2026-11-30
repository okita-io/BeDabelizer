//! GPU compute through wgpu (Metal on macOS, Vulkan on Linux, Direct3D 12 on Windows).
//!
//! The GPU is off until the user switches it on in Settings. When it is on, operations
//! marked `gpu` in their spec run their heavy step here: today the separable blur behind
//! Blur (Gaussian), Blur (box), both Sharpens, Drop shadow and Glow. Everything else, and
//! any image the GPU cannot take, stays on the CPU, which is also the reference.
//!
//! A GPU result can differ from the CPU by one level on a small share of pixels: the GPU
//! adds in 32-bit floats and rounds each pixel on its own, where the CPU uses 64-bit
//! floats and carries rounding error from pixel to pixel.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{Value, json};
use wgpu::util::DeviceExt;

/// Images smaller than this stay on the CPU, where copying to the GPU and back would cost
/// more than it saves.
pub const MIN_PIXELS: u64 = 256 * 1024;

/// 0 not read yet, 1 off, 2 on.
static ENABLED: AtomicU8 = AtomicU8::new(0);

/// Whether the user switched the GPU on. Tests start with it off.
#[must_use]
pub fn enabled() -> bool {
    match ENABLED.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let on = !cfg!(test) && crate::components::choices().gpu;
            ENABLED.store(if on { 2 } else { 1 }, Ordering::Relaxed);
            on
        }
    }
}

/// Switch the GPU path on or off for this process. Settings stores the choice.
pub fn set_enabled(on: bool) {
    ENABLED.store(if on { 2 } else { 1 }, Ordering::Relaxed);
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    width: u32,
    height: u32,
    rad: u32,
    pad: u32,
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    horizontal: wgpu::ComputePipeline,
    vertical: wgpu::ComputePipeline,
    info: wgpu::AdapterInfo,
    max_binding: u64,
    /// Set by the device's error handler; a result is dropped when it is.
    failed: Arc<AtomicBool>,
    /// One job at a time, so parallel batch workers do not all hold image-sized buffers.
    busy: Mutex<()>,
}

fn gpu() -> Result<&'static Gpu, &'static str> {
    static GPU: OnceLock<Result<Gpu, String>> = OnceLock::new();
    GPU.get_or_init(open).as_ref().map_err(String::as_str)
}

fn open() -> Result<Gpu, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .map_err(|err| format!("no usable GPU: {err}"))?;
    let limits = adapter.limits();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("BeDabelizer"),
        required_limits: limits.clone(),
        ..Default::default()
    }))
    .map_err(|err| format!("the GPU would not start: {err}"))?;
    let failed = Arc::new(AtomicBool::new(false));
    {
        let failed = failed.clone();
        device.on_uncaptured_error(Arc::new(move |_err: wgpu::Error| {
            failed.store(true, Ordering::SeqCst);
        }));
    }
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("blur"),
        source: wgpu::ShaderSource::Wgsl(include_str!("gpu.wgsl").into()),
    });
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    };
    let storage = |read_only| wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("blur"),
        entries: &[
            entry(
                0,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
            entry(1, storage(true)),
            entry(2, storage(true)),
            entry(3, storage(false)),
            entry(4, storage(false)),
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("blur"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = |name| {
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(name),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some(name),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        })
    };
    let horizontal = pipeline("horizontal");
    let vertical = pipeline("vertical");
    let max_binding = limits
        .max_storage_buffer_binding_size
        .min(limits.max_buffer_size);
    Ok(Gpu {
        info: adapter.get_info(),
        device,
        queue,
        layout,
        horizontal,
        vertical,
        max_binding,
        failed,
        busy: Mutex::new(()),
    })
}

/// What Settings shows: whether a GPU was found, its name, and the switch.
#[must_use]
pub fn status_json() -> Value {
    match gpu() {
        Ok(gpu) => json!({
            "enabled": enabled(),
            "available": true,
            "adapter": gpu.info.name,
            "backend": format!("{:?}", gpu.info.backend),
            "reason": null,
        }),
        Err(reason) => json!({
            "enabled": enabled(),
            "available": false,
            "adapter": null,
            "backend": null,
            "reason": reason,
        }),
    }
}

/// The blur behind `filters::separable` on the GPU, or `None` to use the CPU: when the
/// GPU is off, missing or fails, or the image is too small or too large for it.
pub(crate) fn separable(
    pixels: &[u8],
    width: u32,
    height: u32,
    weights: &[f64],
) -> Option<Vec<u8>> {
    if !enabled() {
        return None;
    }
    run_separable(pixels, width, height, weights)
}

fn run_separable(pixels: &[u8], width: u32, height: u32, weights: &[f64]) -> Option<Vec<u8>> {
    let count = u64::from(width) * u64::from(height);
    if count < MIN_PIXELS || pixels.len() as u64 != count * 4 || weights.is_empty() {
        return None;
    }
    let gpu = gpu().ok()?;
    // The horizontal pass keeps a float RGBA value per pixel.
    if count * 16 > gpu.max_binding {
        return None;
    }
    let _one_at_a_time = gpu
        .busy
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    gpu.failed.store(false, Ordering::SeqCst);
    let device = &gpu.device;
    let floats: Vec<f32> = weights.iter().map(|&weight| weight as f32).collect();
    let params = Params {
        width,
        height,
        rad: u32::try_from(weights.len() / 2).ok()?,
        pad: 0,
    };
    let init = |contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let uniform = init(bytemuck::bytes_of(&params), wgpu::BufferUsages::UNIFORM);
    let weights = init(bytemuck::cast_slice(&floats), wgpu::BufferUsages::STORAGE);
    let source = init(pixels, wgpu::BufferUsages::STORAGE);
    let empty = |size, usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let middle = empty(count * 16, wgpu::BufferUsages::STORAGE);
    let target = empty(
        count * 4,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let readback = empty(
        count * 4,
        wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
    );
    fn bind(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry {
            binding,
            resource: buffer.as_entire_binding(),
        }
    }
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &gpu.layout,
        entries: &[
            bind(0, &uniform),
            bind(1, &weights),
            bind(2, &source),
            bind(3, &middle),
            bind(4, &target),
        ],
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    for pipeline in [&gpu.horizontal, &gpu.vertical] {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(width.div_ceil(16), height.div_ceil(16), 1);
    }
    encoder.copy_buffer_to_buffer(&target, 0, &readback, 0, count * 4);
    gpu.queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result.is_ok());
    });
    device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
    if !receiver.recv().unwrap_or(false) || gpu.failed.load(Ordering::SeqCst) {
        return None;
    }
    let out = slice.get_mapped_range().ok()?.to_vec();
    readback.unmap();
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(width: u32, height: u32) -> Vec<u8> {
        let mut seed = 7u32;
        (0..width * height * 4)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn small_images_and_a_switched_off_gpu_stay_on_the_cpu() {
        assert!(!enabled(), "tests start with the GPU off");
        let big = noise(640, 480);
        assert_eq!(separable(&big, 640, 480, &[0.25, 0.5, 0.25]), None);
        assert_eq!(run_separable(&noise(8, 8), 8, 8, &[0.25, 0.5, 0.25]), None);
    }

    /// Runs where a GPU is present; prints and passes where there is none.
    #[test]
    fn the_gpu_blur_matches_the_cpu_within_one_level() {
        if let Err(reason) = gpu() {
            eprintln!("skipped: {reason}");
            return;
        }
        let (width, height) = (640u32, 480u32);
        let pixels = noise(width, height);
        for radius in [1.0, 4.0] {
            let weights = crate::filters::kernel_for_tests(radius);
            let cpu = crate::filters::separable_for_tests(&pixels, width, height, &weights);
            let gpu = run_separable(&pixels, width, height, &weights).expect("the GPU ran");
            // The CPU puts the image's total rounding drift back into its brightest
            // sample of each channel, so up to four samples can differ by more.
            let far = cpu
                .iter()
                .zip(&gpu)
                .filter(|(a, b)| a.abs_diff(**b) > 1)
                .count();
            let differing = cpu.iter().zip(&gpu).filter(|(a, b)| a != b).count();
            eprintln!(
                "radius {radius}: {differing} of {} samples differ, {far} by more than 1",
                cpu.len()
            );
            assert!(
                far <= 4,
                "radius {radius}: {far} samples differ by more than 1"
            );
            assert!(
                differing * 2 < cpu.len(),
                "radius {radius}: {differing} of {} samples differ",
                cpu.len()
            );
            let again = run_separable(&pixels, width, height, &weights).unwrap();
            assert_eq!(gpu, again, "the same input gives the same result");
        }
    }
}
