use rune::render::{Gpu, pack_clip_radii};
use rune::wgpu;

use crate::gpu::{Engine, FieldParams, QuadParams};
use crate::reference::field_texel;
use crate::state::FieldColors;

fn test_colors() -> (FieldColors, FieldColors) {
    (
        [[0.31, 0.12, 0.09], [0.08, 0.18, 0.31], [0.35, 0.24, 0.08], [0.12, 0.28, 0.18]],
        [[0.05, 0.16, 0.32], [0.3, 0.11, 0.2], [0.12, 0.3, 0.18], [0.34, 0.2, 0.07]],
    )
}

/// The field's texels as 10-bit channels.
fn render_gpu(size: [u32; 2], params: FieldParams<'_>) -> Option<Vec<[u32; 3]>> {
    let gpu = Gpu::try_with_features(Gpu::instance(), None, wgpu::Features::empty()).ok()?;
    let mut engine = Engine::new(&gpu.device, &gpu.queue, size);
    engine.write_field(&gpu.queue, params);
    let row_bytes = size[0] * 4;
    let padded = row_bytes.div_ceil(256) * 256;
    let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ambient test readback"),
        size: u64::from(padded) * u64::from(size[1]),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("ambient test") });
    engine.draw_field(&mut encoder);
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &engine.field_texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &read,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(size[1]) },
        },
        wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
    );
    gpu.queue.submit([encoder.finish()]);

    use std::sync::{Arc, Mutex};
    let done = Arc::new(Mutex::new(false));
    let slot = Arc::clone(&done);
    read.slice(..).map_async(wgpu::MapMode::Read, move |res| {
        *slot.lock().unwrap() = res.is_ok();
    });
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
    if !*done.lock().unwrap() {
        return None;
    }
    let mapped = read.slice(..).get_mapped_range().ok()?;
    let mut out = Vec::with_capacity((size[0] * size[1]) as usize);
    for y in 0..size[1] {
        let start = (y * padded) as usize;
        out.extend(mapped[start..start + row_bytes as usize].as_chunks::<4>().0.iter().map(|texel| {
            let bits = u32::from_le_bytes(*texel);
            [bits & 1023, (bits >> 10) & 1023, (bits >> 20) & 1023]
        }));
    }
    drop(mapped);
    read.unmap();
    Some(out)
}

#[test]
fn gpu_field_matches_cpu_reference_at_sampled_points() {
    let size = [307, 192]; // 1280x800 points at the canvas's 0.24 resolution factor.
    let (from, to) = test_colors();
    for (time, mix_t, gain, motion) in [(0.0, 0.0, 0.5, 0.85), (13.75, 0.42, 0.78, 0.85), (41.2, 1.0, 1.0, 1.3)] {
        let params = FieldParams { time, mix: mix_t, gain, motion, veil: 0.0, points: [1280.0, 800.0], from: &from, to: &to };
        let Some(texels) = render_gpu(size, params) else {
            eprintln!("skipping GPU parity check: no compatible GPU device");
            return;
        };
        let samples =
            [(12, 9), (size[0] / 4, size[1] / 3), (size[0] / 2, size[1] / 2), (size[0] * 3 / 4, size[1] / 2), (size[0] - 13, size[1] - 11)];
        for (x, y) in samples {
            let reference = field_texel(x, y, size, time, mix_t, gain, motion, &from, &to);
            for channel in 0..3 {
                let gpu_value = texels[(y * size[0] + x) as usize][channel];
                let cpu_value = (reference[channel].clamp(0.0, 1.0) * 1023.0).round() as u32;
                let diff = gpu_value.abs_diff(cpu_value);
                assert!(diff <= 8, "t={time} mix={mix_t} sample=({x},{y}) channel={channel}: gpu={gpu_value} cpu={cpu_value} diff={diff}");
            }
        }
    }
}

#[test]
fn the_small_pass_carries_the_veil() {
    let (size, points) = ([307, 192], [1280.0, 800.0]);
    let (from, to) = test_colors();
    let at = |veil| render_gpu(size, FieldParams { time: 13.75, mix: 0.4, gain: 1.0, motion: 1.0, veil, points, from: &from, to: &to });
    let (Some(bare), Some(veiled)) = (at(0.0), at(1.0)) else {
        eprintln!("skipping veil check: no compatible GPU device");
        return;
    };
    // Bottom centre: the vertical gradient's 0.5, the horizontal one's 0.08 and the radial one's
    // own share, as one group alpha over the field.
    let (x, y) = (size[0] / 2, size[1] - 1);
    let p = [(x as f32 + 0.5) / size[0] as f32, (y as f32 + 0.5) / size[1] as f32];
    let radial = 0.36 * (((p[0] - 0.8) / 1.1).hypot((p[1] - 0.04) / 0.85) / 0.8).min(1.0);
    let vertical = 0.2 + 0.3 * (p[1] - 0.46) / 0.54;
    let alpha = 1.0 - (1.0 - vertical) * (1.0 - radial) * (1.0 - 0.08);
    let index = (y * size[0] + x) as usize;
    for (channel, &value) in bare[index].iter().enumerate() {
        let wanted = value as f32 + (0.01292 * 1023.0 - value as f32) * alpha;
        let got = veiled[index][channel] as f32;
        assert!((got - wanted).abs() <= 2.0, "channel {channel}: {got} for {wanted}");
    }
}

#[test]
fn quad_shader_applies_a_rounded_clip() {
    let size = [100_u32, 100_u32];
    let gpu = match Gpu::try_with_features(Gpu::instance(), None, wgpu::Features::empty()) {
        Ok(gpu) => gpu,
        Err(_) => {
            eprintln!("skipping rounded-clip check: no compatible GPU device");
            return;
        }
    };
    let mut engine = Engine::new(&gpu.device, &gpu.queue, [240, 140]);
    let clip = [0.0, 0.0, size[0] as f32, size[1] as f32];
    engine.write_quad(
        &gpu.queue,
        QuadParams {
            rect: [0.0, 0.0, size[0] as f32, size[1] as f32],
            target_size: size,
            scale: 1.0,
            srgb_blend: true,
            clip,
            fade: [0, 0, 0, pack_clip_radii(clip, [20.0; 4])],
            opacity: 1.0,
            fade_stops: [0.0, 0.0],
        },
    );
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ambient rounded clip test"),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ambient rounded clip test"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        engine.draw_prepared_quad(&gpu.device, &mut pass, wgpu::TextureFormat::Rgba8Unorm);
    }
    let row_bytes = size[0] * 4;
    let padded = row_bytes.div_ceil(256) * 256;
    let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ambient rounded clip readback"),
        size: u64::from(padded) * u64::from(size[1]),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: &target, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo {
            buffer: &read,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(size[1]) },
        },
        wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
    );
    gpu.queue.submit([encoder.finish()]);
    read.slice(..).map_async(wgpu::MapMode::Read, |_| ());
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
    let alpha_at = |x: u32, y: u32| {
        let mapped = read.slice(..).get_mapped_range().ok();
        mapped.map(|bytes| bytes[(y * padded + x * 4 + 3) as usize])
    };
    let corner = alpha_at(1, 1);
    let centre = alpha_at(50, 50);
    read.unmap();
    assert_eq!(corner, Some(0), "a pixel outside the rounded corner must stay transparent");
    assert_eq!(centre, Some(255), "the centre must remain opaque");
}

#[test]
fn low_resolution_sizing_matches_the_electron_canvas() {
    assert_eq!(crate::gpu::small_size(800.0, 500.0), [240, 140]);
    assert_eq!(crate::gpu::small_size(1280.0, 800.0), [307, 192]);
    assert_eq!(crate::gpu::small_size(2560.0, 1440.0), [614, 346]);
}

fn ambient_view(ui: &cadence_ui::Ui, cx: &mut rune::Cx<cadence_ui::Ui>) -> rune::El {
    crate::field(ui, cx)
}

fn headless_window(playing: bool) -> Result<rune::tooling::HeadlessStepper<cadence_ui::Ui>, String> {
    use cadence_protocol::Backend;
    use cadence_ui::Storage;

    let backend: std::sync::Arc<dyn Backend> = cadence_mock::MockBackend::new(cadence_mock::MockOptions::default());
    let mut ui = cadence_ui::Ui::new(backend, Storage::in_memory());
    if playing {
        ui.player.snapshot.status = cadence_protocol::PlaybackStatus::Playing;
        // The field only runs where it shows.
        ui.set_now_playing_open(true);
    }
    crate::install(&mut ui);
    let spec = rune::AppSpec {
        setup: Some(cadence_ui::Ui::setup),
        poll: Some(cadence_ui::Ui::poll),
        ..rune::AppSpec::without_init("Cadence ambient test", (1280.0, 800.0), ambient_view)
    };
    spec.with_init(move || ui)
        .compositor(crate::AmbientCompositor::new())
        .headless_stepper(rune::tooling::HeadlessStepperConfig::default().fps(60.0).scale(2.0))
}

fn reset_stats(stepper: &mut rune::tooling::HeadlessStepper<cadence_ui::Ui>) {
    stepper.state_mut().feature_mut::<crate::state::AmbientState>().stats = crate::AmbientStats::default();
}

fn settle_resting_field(stepper: &mut rune::tooling::HeadlessStepper<cadence_ui::Ui>) {
    stepper.step_frames(240).expect("settle the resting field");
}

#[test]
fn keyed_live_ticks_drive_thirty_paint_only_field_passes_per_second() {
    let mut stepper = match headless_window(true) {
        Ok(stepper) => stepper,
        Err(err) => {
            eprintln!("skipping headless pacing check: {err}");
            return;
        }
    };
    stepper.runtime_mut().window_focus(true);
    stepper.step_frame().expect("initial frame");
    let quiet = stepper.step_frame().expect("frame before the first tick");
    let ticked = stepper.step_frame().expect("first field tick");
    assert_eq!(quiet.cache_misses, 0, "an unticked frame reuses the retained paint");
    assert!(ticked.cache_misses > 0, "the Live tick repaints without a view rebuild");
    // The liquid and the veil arrive at the display's rate.
    stepper.step_frames(120).expect("the page has arrived");
    reset_stats(&mut stepper);
    let rebuilds = stepper.runtime().stats.rebuilds;
    let commits = stepper.runtime().stats.commits;
    stepper.step_frames(60).expect("one simulated second");
    let stats = crate::stats(stepper.state());
    assert!((28..=31).contains(&stats.field_passes), "expected about 30 field passes in one second, got {stats:?}");
    assert_eq!(stepper.runtime().stats.rebuilds, rebuilds, "Live ticks must not rebuild the view");
    assert_eq!(stepper.runtime().stats.commits, commits, "Live ticks must not commit the view");
    assert!(stepper.runtime().wake_deadline().is_some(), "playing keeps its keyed wake armed");
    assert!(stats.quad_draws >= stats.frames, "every drawn frame still covers the slot");
}

#[test]
fn paused_field_disarms_its_wake_and_draws_no_more_small_passes() {
    let mut stepper = match headless_window(false) {
        Ok(stepper) => stepper,
        Err(err) => {
            eprintln!("skipping headless pacing check: {err}");
            return;
        }
    };
    stepper.runtime_mut().window_focus(true);
    stepper.step_frame().expect("initial frame");
    settle_resting_field(&mut stepper);
    reset_stats(&mut stepper);
    let rebuilds = stepper.runtime().stats.rebuilds;
    stepper.step_frames(60).expect("one simulated second");
    let stats = crate::stats(stepper.state());
    assert_eq!(stats.field_passes, 0, "paused field passes: {stats:?}");
    assert_eq!(stepper.runtime().wake_deadline(), None);
    assert_eq!(stepper.runtime().stats.rebuilds, rebuilds);
}

#[test]
fn unfocused_playback_ticks_at_ten_hz() {
    let mut stepper = match headless_window(true) {
        Ok(stepper) => stepper,
        Err(err) => {
            eprintln!("skipping headless unfocused pacing check: {err}");
            return;
        }
    };
    stepper.runtime_mut().window_focus(false);
    stepper.step_frame().expect("initial frame");
    stepper.step_frame().expect("focus state reaches the compositor");
    stepper.step_frames(120).expect("the page has arrived");
    reset_stats(&mut stepper);
    stepper.step_frames(60).expect("one simulated second");
    let stats = crate::stats(stepper.state());
    assert!((9..=11).contains(&stats.field_passes), "expected about 10 unfocused field passes in one second, got {stats:?}");
    assert!(stepper.runtime().wake_deadline().is_some());
}

#[test]
fn the_light_of_the_pages_drifts_at_fifteen_hz_and_rests_with_the_music() {
    let mut stepper = match headless_window(true) {
        Ok(stepper) => stepper,
        Err(err) => {
            eprintln!("skipping headless closed-page pacing check: {err}");
            return;
        }
    };
    stepper.runtime_mut().window_focus(true);
    stepper.step_frames(120).expect("the page has arrived");
    assert!(stepper.runtime().wake_deadline().is_some());
    let look = crate::PageLook::side([1.4, 0.1], 0.9, 0.8);
    crate::light(stepper.state(), look);
    stepper.state_mut().set_now_playing_open(false);
    settle_resting_field(&mut stepper);
    reset_stats(&mut stepper);
    stepper.step_frames(60).expect("one simulated second");
    let stats = crate::stats(stepper.state());
    assert!((14..=16).contains(&stats.field_passes), "expected about 15 passes in one second, got {stats:?}");

    stepper.state_mut().player.snapshot.status = cadence_protocol::PlaybackStatus::Paused;
    settle_resting_field(&mut stepper);
    settle_resting_field(&mut stepper);
    reset_stats(&mut stepper);
    stepper.step_frames(60).expect("one simulated second");
    let stats = crate::stats(stepper.state());
    assert_eq!(stats.field_passes, 0, "the light still moves without music: {stats:?}");
    assert_eq!(stepper.runtime().wake_deadline(), None);
}

#[test]
fn hiding_playback_disarms_the_field_wake() {
    let mut stepper = match headless_window(true) {
        Ok(stepper) => stepper,
        Err(err) => {
            eprintln!("skipping headless visibility pacing check: {err}");
            return;
        }
    };
    stepper.runtime_mut().window_focus(true);
    stepper.step_frame().expect("initial frame");
    assert!(stepper.runtime().wake_deadline().is_some());
    stepper.runtime_mut().set_live_visible(false);
    stepper.step_frame().expect("hidden frame");
    assert_eq!(stepper.runtime().wake_deadline(), None);
    stepper.runtime_mut().set_live_visible(true);
    stepper.step_frame().expect("shown frame");
    assert!(stepper.runtime().wake_deadline().is_some());
}

#[test]
fn reduced_motion_and_disabled_background_settle_then_stop_the_small_pass() {
    for reduced in [true, false] {
        let mut stepper = match headless_window(true) {
            Ok(stepper) => stepper,
            Err(err) => {
                eprintln!("skipping headless still-mode pacing check: {err}");
                return;
            }
        };
        stepper.runtime_mut().window_focus(true);
        stepper.step_frame().expect("initial frame");
        if reduced {
            stepper.runtime_mut().set_system_reduced_motion(true);
        } else {
            stepper.state_mut().prefs.moving_background = false;
        }
        // The way from the pages' calm motion to Now Playing's is the longest, a little over four seconds.
        stepper.step_frames(300).expect("settle the still field");
        assert_eq!(stepper.runtime().wake_deadline(), None, "reduced={reduced}");
        reset_stats(&mut stepper);
        stepper.step_frames(60).expect("one settled second");
        let stats = crate::stats(stepper.state());
        assert_eq!(stats.field_passes, 0, "reduced={reduced} stats={stats:?}");
    }
}

#[test]
fn shell_clip_corners_reach_the_effect_slot() {
    fn clipped_view(ui: &cadence_ui::Ui, cx: &mut rune::Cx<cadence_ui::Ui>) -> rune::El {
        rune::el()
            .w_full()
            .h_full()
            .child(rune::el().absolute(20.0, 10.0).size(300.0, 200.0).clip_corners([14.0; 4]).child(crate::field(ui, cx)))
    }

    use cadence_protocol::Backend;
    use cadence_ui::Storage;

    let backend: std::sync::Arc<dyn Backend> = cadence_mock::MockBackend::new(cadence_mock::MockOptions::default());
    let mut ui = cadence_ui::Ui::new(backend, Storage::in_memory());
    crate::install(&mut ui);
    let spec = rune::AppSpec {
        setup: Some(cadence_ui::Ui::setup),
        poll: Some(cadence_ui::Ui::poll),
        ..rune::AppSpec::without_init("Cadence ambient clip test", (1280.0, 800.0), clipped_view)
    };
    let mut stepper = match spec
        .with_init(move || ui)
        .compositor(crate::AmbientCompositor::new())
        .headless_stepper(rune::tooling::HeadlessStepperConfig::default().fps(60.0).scale(2.0))
    {
        Ok(stepper) => stepper,
        Err(err) => {
            eprintln!("skipping rounded-slot check: {err}");
            return;
        }
    };
    stepper.step_frame().expect("layout the clipped field");
    let slot = stepper.runtime().effect_slot(crate::FIELD_MARK).expect("the field has an effect slot");
    assert_eq!(slot.rect, [40.0, 20.0, 2560.0, 1600.0], "the crop must not resize the window-sized field");
    assert_eq!(slot.instance.clip, [40.0, 20.0, 640.0, 420.0]);
    assert_eq!(rune::render::unpack_clip_radii(slot.instance.fade[3]), [28.0; 4]);
}

#[test]
fn veil_tweens_into_now_playing_and_snaps_back() {
    let theme = cadence_ui::Theme::default();
    let mut state = crate::state::AmbientState::new(&theme);
    let input = |immersive| crate::state::Inputs {
        pace: 1.0,
        on_beat: false,
        playing: false,
        immersive,
        moving_background: true,
        reduced_motion: false,
        focused: true,
        idle: false,
        moves: true,
        field: crate::state::field_colors(&theme),
        tones: theme.tones,
        page_light: cadence_ui::Room::default().light(),
        scrolled: 0.0,
    };
    state.step(input(true), 0.0);
    assert_eq!(state.veil, 0.3, "an already immersive first frame has no enter transition");

    let mut state = crate::state::AmbientState::new(&theme);
    state.step(input(false), 0.0);
    state.step(input(true), 0.1);
    let halfway = 1.0 + (0.3 - 1.0) * rune::Easing::EASE_OUT.eval(0.5);
    assert!((state.veil - halfway).abs() < 0.0001, "veil={} halfway={halfway}", state.veil);
    state.step(input(true), 0.1);
    assert_eq!(state.veil, 0.3);
    state.step(input(false), 0.0);
    assert_eq!(state.veil, 1.0);
}

#[test]
fn state_starts_at_the_fixed_headless_phase() {
    let state = crate::state::AmbientState::new(&cadence_ui::Theme::default());
    assert_eq!(state.time, 0.0);
    assert_eq!(state.gain, 0.0);
}

#[test]
fn no_input_counts_idle_from_installation() {
    if rune::last_input().is_some() {
        eprintln!("skipping no-input idle check because this test thread already received input");
        return;
    }
    assert!(!crate::state::idle_since(std::time::Instant::now()));
    assert!(crate::state::idle_since(std::time::Instant::now() - std::time::Duration::from_secs(41)));
}
