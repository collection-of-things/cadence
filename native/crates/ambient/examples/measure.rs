//! Offscreen-only measurements for the ambient field. Run with:
//! `cargo run -p cadence-ambient --example measure`.

use std::sync::Arc;

use cadence_ambient::{AmbientCompositor, AmbientStats, field, install, measure_gpu_passes, stats};
use cadence_mock::{MockBackend, MockOptions};
use cadence_protocol::{Backend, PlaybackStatus};
use cadence_ui::{Storage, Ui};
use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};
use rune::{AppSpec, Cx, El};

const SIZES: [[f32; 2]; 2] = [[1280.0, 800.0], [2560.0, 1440.0]];
const SCALE: f32 = 2.0;
const CPU_FRAMES: usize = 180;
const CPU_DISCARD: usize = 20;
const GPU_ITERATIONS: u32 = 64;

fn view(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    field(ui, cx)
}

fn test_ui(playing: bool) -> Ui {
    let backend: Arc<dyn Backend> = MockBackend::new(MockOptions::default());
    let mut ui = Ui::new(backend, Storage::in_memory());
    if playing {
        ui.player.snapshot.status = PlaybackStatus::Playing;
    }
    install(&mut ui);
    ui
}

fn stepper(size: [f32; 2], playing: bool) -> Result<HeadlessStepper<Ui>, String> {
    let ui = test_ui(playing);
    let spec = AppSpec {
        setup: Some(Ui::setup),
        poll: Some(Ui::poll),
        ..AppSpec::new("Cadence ambient measurement", (size[0], size[1]), || unreachable!("state is supplied"), view)
    };
    spec.with_state(ui)
        .compositor(AmbientCompositor::new())
        .headless_stepper(HeadlessStepperConfig::default().size(size[0], size[1]).scale(SCALE).fps(60.0).gpu_timestamps(true))
}

#[derive(Clone, Copy, Debug, Default)]
struct CpuMeasurement {
    mean_total_cpu_ms: f64,
    p90_total_cpu_ms: f64,
    compositor_cpu_ms: f64,
    frames: u64,
    field_passes: u64,
    quad_draws: u64,
}

fn cpu_measurement(size: [f32; 2]) -> Result<CpuMeasurement, String> {
    let mut stepper = stepper(size, true)?;
    stepper.runtime_mut().window_focus(true);
    stepper.step_frame()?;
    stepper.step_frames(CPU_DISCARD)?;
    let before = stats(stepper.state());
    let mut samples = Vec::with_capacity(CPU_FRAMES);
    for _ in 0..CPU_FRAMES {
        samples.push(stepper.step_frame()?.total_cpu_ms());
    }
    samples.sort_unstable_by(f64::total_cmp);
    let after = stats(stepper.state());
    let frames = after.frames - before.frames;
    let mean = samples.iter().sum::<f64>() / samples.len() as f64;
    let p90 = samples[(samples.len() * 9 / 10).min(samples.len() - 1)];
    Ok(CpuMeasurement {
        mean_total_cpu_ms: mean,
        p90_total_cpu_ms: p90,
        compositor_cpu_ms: (after.render_cpu_ms - before.render_cpu_ms) / frames as f64,
        frames,
        field_passes: after.field_passes - before.field_passes,
        quad_draws: after.quad_draws - before.quad_draws,
    })
}

/// Counts the frames a real window host would draw: after the first painted frame, advance only
/// to Rune's wake deadlines instead of manufacturing a frame at every display tick.
fn scheduled_frames_in_ten_seconds(size: [f32; 2], playing: bool, focused: bool) -> Result<u64, String> {
    let mut stepper = stepper(size, playing)?;
    stepper.runtime_mut().window_focus(focused);
    stepper.step_frame()?;
    // Measure the steady-state scheduler, not the one-time fade-in from the Electron-compatible
    // initial gain of zero. Four simulated seconds settle that resting gain/move morph.
    stepper.step_frames(240)?;
    let end = stepper.runtime().clock() + 10.0;
    let mut frames = 0_u64;
    for _ in 0..2_000 {
        let Some(deadline) = stepper.runtime().wake_deadline() else { break };
        if deadline > end + 1e-9 {
            break;
        }
        let now = stepper.runtime().clock();
        let dt = (deadline - now).max(0.0);
        stepper.runtime_mut().frame(dt);
        frames += 1;
    }
    Ok(frames)
}

fn print_stats_diff(name: &str, before: AmbientStats, after: AmbientStats) {
    println!(
        "  {name}: frames={} field_passes={} quad_draws={}",
        after.frames - before.frames,
        after.field_passes - before.field_passes,
        after.quad_draws - before.quad_draws
    );
}

fn print_gpu(size: [f32; 2], name: &str, liquid: bool) -> Result<(), String> {
    let gpu = measure_gpu_passes(size, SCALE, GPU_ITERATIONS, liquid)?;
    let ms = |value: Option<f64>| value.map_or("unavailable".to_string(), |ms| format!("{ms:.4}"));
    println!(
        "size {}x{}pt {} target={}x{}px field={}x{} texture={} bytes",
        size[0], size[1], name, gpu.target_pixels[0], gpu.target_pixels[1], gpu.field_size[0], gpu.field_size[1], gpu.field_texture_bytes
    );
    println!("  gpu small_pass_ms={} quad_ms={}", ms(gpu.small_pass_ms), ms(gpu.quad_ms));
    println!("  gpu empty_pass_baseline_ms={}", ms(gpu.empty_pass_ms));
    Ok(())
}

fn main() -> Result<(), String> {
    println!("cadence ambient offscreen measurement (scale {SCALE:.1})");
    println!("gpu timings amortize {GPU_ITERATIONS} back-to-back timestamped passes; quad subtracts an empty-pass baseline");
    for size in SIZES {
        print_gpu(size, "calm", false)?;
        print_gpu(size, "liquid", true)?;
        let cpu = cpu_measurement(size)?;
        println!(
            "  cpu headless_total_mean_ms={:.4} p90_ms={:.4} compositor_mean_ms={:.4} over {} stepped frames",
            cpu.mean_total_cpu_ms, cpu.p90_total_cpu_ms, cpu.compositor_cpu_ms, cpu.frames
        );
        println!("  stepped playing sample: field_passes={} quad_draws={}", cpu.field_passes, cpu.quad_draws);
    }

    println!("frames a window host is asked to draw in 10 s after the first settled frame:");
    for (name, playing, focused) in [("playing focused", true, true), ("paused", false, true), ("playing unfocused", true, false)] {
        let frames = scheduled_frames_in_ten_seconds(SIZES[0], playing, focused)?;
        println!("  {name}: {frames}");
    }

    // A paused stepped-frame sample is not how a real host behaves (it would not draw at all), but
    // it verifies that any unrelated repaint reuses the texture without another field pass.
    let mut paused = stepper(SIZES[0], false)?;
    paused.runtime_mut().window_focus(true);
    paused.step_frame()?;
    paused.step_frames(240)?;
    let before = stats(paused.state());
    paused.step_frames(60)?;
    print_stats_diff("paused unrelated stepped frames", before, stats(paused.state()));
    Ok(())
}
