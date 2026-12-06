use mouse_core::{
    AudioSource, HardwareEvent, LiveLightingParams, MouseDriver, MouseStateSnapshot, RgbColor,
    SoundReactiveMode,
};
use mouse_devices::gm320::constants::MODE_LED_OFF;
use mouse_devices::open_first_or_offline;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum BgCommand {
    Reload,
    SendLiveLighting(LiveLightingParams),
    Save {
        draft: MouseStateSnapshot,
        original: MouseStateSnapshot,
        ext_dirty: bool,
    },
    SyncRuntime(MouseStateSnapshot),
    UpdateAudioReactive {
        active: bool,
        source: AudioSource,
        sound_mode: SoundReactiveMode,
        gain: f32,
        cycle_colors: Vec<RgbColor>,
        cycle_mask: u8,
        speed: u8,
    },
    Shutdown,
}

#[derive(Debug)]
pub enum BgEvent {
    Loaded {
        connected: bool,
        snapshot: Option<MouseStateSnapshot>,
        status: String,
        permission_denied_path: Option<String>,
    },
    RuntimeSynced(MouseStateSnapshot),
    Saved {
        snapshot: MouseStateSnapshot,
        message: String,
    },
    Error(String),
    ConnectionChanged(bool),
    Hardware(HardwareEvent),
    AudioLevel(f32),
}

pub fn spawn_hardware_worker<W>(
    wake: W,
    rx: mpsc::Receiver<BgCommand>,
    tx: mpsc::Sender<BgEvent>,
    stop_flag: Arc<AtomicBool>,
) -> thread::JoinHandle<()>
where
    W: Fn() + Send + 'static,
{
    thread::Builder::new()
        .name("openmouse-hw".into())
        .spawn(move || {
            let mut driver: Box<dyn MouseDriver> = open_first_or_offline();
            let mut prev_conn = driver.is_connected();
            let mut last_load_ok = false;
            let mut perm_denied_path: Option<String> = None;
            let mut last_known_snap: Option<MouseStateSnapshot> = None;

            let mut audio_active = false;
            let mut audio_source = AudioSource::SystemOutput;
            let mut sound_mode = SoundReactiveMode::Wave;
            let mut audio_gain = 1.25f32;
            let mut audio_palette = vec![
                RgbColor::new(255, 69, 82),
                RgbColor::new(34, 211, 238),
                RgbColor::new(168, 85, 247),
            ];
            let mut audio_mask = 0x7Fu8;
            let mut audio_speed = 3u8;
            let mut reader: Option<mouse_audio::PeakReader> = None;
            let mut beat_idx = 0usize;
            let mut last_sent_mode = 255u8;
            let mut last_sent_bright = 255u8;
            let mut last_sent_speed = 255u8;
            let mut last_sent_count = 255u8;
            let mut last_sent_color = 255usize;
            let mut prev_audio_lvl = 0.0f32;
            let mut peak_hist = [0.0f32; 20];
            let mut peak_hist_pos = 0usize;
            let mut wave_cur_leds = 0u8;
            let mut flicker_on = false;
            let mut last_flicker_toggle = Instant::now();
            let mut last_starlight_tx = Instant::now();
            let mut last_conn_poll = Instant::now();
            let mut last_sync_poll = Instant::now();
            let mut last_audio_tick = Instant::now();

            while !stop_flag.load(Ordering::Relaxed) {
                while let Ok(cmd) = rx.try_recv() {
                    match cmd {
                        BgCommand::Shutdown => return,
                        BgCommand::Reload => {
                            driver = open_first_or_offline();
                            if driver.is_connected() {
                                prev_conn = true;
                                match driver.read_state() {
                                    Ok(snap) => {
                                        let id = driver.identity();
                                        last_load_ok = true;
                                        perm_denied_path = None;
                                        last_known_snap = Some(snap.clone());
                                        let _ = tx.send(BgEvent::Loaded {
                                            connected: true,
                                            snapshot: Some(snap),
                                            status: format!(
                                                "Connected · {} ({:04X}:{:04X})",
                                                id.name.trim(),
                                                id.vid,
                                                id.pid
                                            ),
                                            permission_denied_path: None,
                                        });
                                    }
                                    Err(e) => {
                                        last_load_ok = false;
                                        let p_path = e.permission_path().map(str::to_string);
                                        perm_denied_path = p_path.clone();
                                        let status = if let Some(ref path) = p_path {
                                            format!("USB permission denied ({path})")
                                        } else {
                                            format!("Read error: {e}")
                                        };
                                        let _ = tx.send(BgEvent::Loaded {
                                            connected: false,
                                            snapshot: None,
                                            status,
                                            permission_denied_path: p_path,
                                        });
                                    }
                                }
                            } else {
                                prev_conn = false;
                                last_load_ok = false;
                                perm_denied_path = None;
                                last_known_snap = None;
                                let _ = tx.send(BgEvent::Loaded {
                                    connected: false,
                                    snapshot: None,
                                    status: "Mouse disconnected · offline preview mode".into(),
                                    permission_denied_path: None,
                                });
                            }
                            wake();
                        }
                        BgCommand::SendLiveLighting(params) => {
                            if let Err(e) = driver.set_live_lighting(&params) {
                                let _ = tx.send(BgEvent::Error(e.to_string()));
                                wake();
                            }
                        }
                        BgCommand::Save {
                            draft,
                            original,
                            ext_dirty,
                        } => match driver.save_state(&draft, &original, ext_dirty) {
                            Ok(msg) => {
                                let final_snap = driver.read_state().unwrap_or(draft);
                                last_known_snap = Some(final_snap.clone());
                                let _ = tx.send(BgEvent::Saved {
                                    snapshot: final_snap,
                                    message: msg,
                                });
                                wake();
                            }
                            Err(e) => {
                                let _ = tx.send(BgEvent::Error(e.to_string()));
                                wake();
                            }
                        },
                        BgCommand::SyncRuntime(cur) => {
                            if let Ok(Some(synced)) = driver.read_runtime_sync(&cur) {
                                last_known_snap = Some(synced.clone());
                                let _ = tx.send(BgEvent::RuntimeSynced(synced));
                                wake();
                            }
                        }
                        BgCommand::UpdateAudioReactive {
                            active,
                            source,
                            sound_mode: sm,
                            gain,
                            cycle_colors,
                            cycle_mask,
                            speed,
                        } => {
                            audio_active = active;
                            audio_source = source;
                            sound_mode = sm;
                            audio_gain = gain;
                            audio_palette = cycle_colors;
                            audio_mask = cycle_mask;
                            audio_speed = speed;
                            last_sent_mode = 255;
                            last_sent_bright = 255;
                            last_sent_speed = 255;
                            last_sent_count = 255;
                            last_sent_color = 255;
                            wave_cur_leds = 0;
                            flicker_on = false;
                            if !audio_active {
                                reader = None;
                            } else if let Some(r) = &mut reader {
                                r.set_source(audio_source);
                            }
                        }
                    }
                }

                if last_conn_poll.elapsed() >= Duration::from_secs(2) {
                    last_conn_poll = Instant::now();
                    let now_conn = driver.is_connected();
                    if now_conn != prev_conn {
                        prev_conn = now_conn;
                        if !now_conn {
                            last_load_ok = false;
                            perm_denied_path = None;
                            last_known_snap = None;
                        }
                        let _ = tx.send(BgEvent::ConnectionChanged(now_conn));
                        wake();
                    } else if now_conn
                        && !last_load_ok
                        && let Some(ref p) = perm_denied_path
                        && mouse_devices::gm320::is_hid_path_accessible(p)
                    {
                        perm_denied_path = None;
                        let _ = tx.send(BgEvent::ConnectionChanged(true));
                        wake();
                    }
                }

                // Background safety sync (~1s) ensures hardware DPI/Profile clicks always mirror to UI
                if prev_conn && last_load_ok && last_sync_poll.elapsed() >= Duration::from_millis(950) {
                    last_sync_poll = Instant::now();
                    if let Some(ref cur) = last_known_snap
                        && let Ok(Some(synced)) = driver.read_runtime_sync(cur)
                    {
                        last_known_snap = Some(synced.clone());
                        let _ = tx.send(BgEvent::RuntimeSynced(synced));
                        wake();
                    }
                }

                // Sound-reactive loop (~20 Hz): official GM320 Wave / Flicker / Starlight + adaptive peak gain
                if audio_active && last_audio_tick.elapsed() >= Duration::from_millis(50) {
                    last_audio_tick = Instant::now();
                    let r = reader.get_or_insert_with(|| mouse_audio::PeakReader::new(audio_source));
                    let sample = r.sample(audio_gain);
                    peak_hist[peak_hist_pos] = sample.raw_peak;
                    peak_hist_pos = (peak_hist_pos + 1) % peak_hist.len();

                    let mut min_p = f32::MAX;
                    let mut max_p = 0.0f32;
                    for &v in &peak_hist {
                        min_p = min_p.min(v);
                        max_p = max_p.max(v);
                    }
                    let lvl = if sample.raw_peak <= 0.0015 && sample.smoothed < 0.01 {
                        0.0
                    } else if (max_p - min_p) > 0.004 {
                        let norm = ((sample.raw_peak - min_p) / (max_p - min_p)).clamp(0.0, 1.0);
                        ((norm * 0.55 + sample.smoothed * 0.45) * (audio_gain / 1.25).clamp(0.5, 2.5))
                            .clamp(0.0, 1.0)
                    } else {
                        sample.smoothed
                    };

                    if lvl - prev_audio_lvl > 0.09 && lvl > 0.16 {
                        beat_idx = beat_idx.wrapping_add(1);
                    }
                    prev_audio_lvl = lvl;
                    let _ = tx.send(BgEvent::AudioLevel(lvl));

                    let enabled: Vec<RgbColor> = audio_palette
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| ((audio_mask >> i) & 1) != 0)
                        .map(|(_, c)| *c)
                        .collect();
                    let pal = if enabled.is_empty() {
                        &audio_palette
                    } else {
                        &enabled
                    };

                    match sound_mode {
                        SoundReactiveMode::Wave => {
                            // Official Wave VU meter: Neon (mode 6) stepping active LED count 0..11
                            let target_leds = if lvl < 0.02 {
                                0u8
                            } else {
                                (1 + (lvl * 10.5).floor() as u8).clamp(1, 11)
                            };
                            if target_leds > wave_cur_leds {
                                wave_cur_leds = (wave_cur_leds + 2).min(target_leds);
                            } else if target_leds < wave_cur_leds {
                                wave_cur_leds = wave_cur_leds.saturating_sub(1).max(target_leds);
                            }
                            let hw_mode = if wave_cur_leds == 0 { MODE_LED_OFF } else { 6u8 };
                            let dyn_count = wave_cur_leds.max(1);
                            let spd = audio_speed.clamp(1, 3);
                            if hw_mode != last_sent_mode || dyn_count != last_sent_count {
                                last_sent_mode = hw_mode;
                                last_sent_count = dyn_count;
                                let p = LiveLightingParams {
                                    mode_id: hw_mode,
                                    speed: spd,
                                    brightness: 7,
                                    rgb: None,
                                    direction: 1,
                                    symmetry: false,
                                    overwrite: false,
                                    single_color: false,
                                    cycle_mask: audio_mask,
                                    led_count: dyn_count,
                                };
                                let _ = driver.set_live_lighting(&p);
                            }
                        }
                        SoundReactiveMode::Flicker => {
                            // Official Flicker: beats alternate Static Light On (mode 2) <-> Off (14), cycling palette
                            if lvl < 0.02 {
                                flicker_on = false;
                                if last_sent_mode != MODE_LED_OFF {
                                    last_sent_mode = MODE_LED_OFF;
                                    let p = LiveLightingParams {
                                        mode_id: MODE_LED_OFF,
                                        speed: audio_speed,
                                        brightness: 0,
                                        rgb: None,
                                        direction: 0,
                                        symmetry: false,
                                        overwrite: false,
                                        single_color: false,
                                        cycle_mask: audio_mask,
                                        led_count: 11,
                                    };
                                    let _ = driver.set_live_lighting(&p);
                                }
                            } else {
                                let interval_ms = (440.0 / (1.0 + lvl * 5.0)).clamp(75.0, 440.0) as u64;
                                if last_flicker_toggle.elapsed() >= Duration::from_millis(interval_ms) {
                                    last_flicker_toggle = Instant::now();
                                    flicker_on = !flicker_on;
                                    if flicker_on {
                                        beat_idx = beat_idx.wrapping_add(1);
                                    }
                                    let col_idx = if pal.is_empty() { 0 } else { beat_idx % pal.len() };
                                    let hw_mode = if flicker_on { 2u8 } else { MODE_LED_OFF };
                                    let q_bright = (3 + (lvl * 4.0).round() as u8).clamp(3, 7);
                                    if hw_mode != last_sent_mode
                                        || col_idx != last_sent_color
                                        || q_bright != last_sent_bright
                                    {
                                        last_sent_mode = hw_mode;
                                        last_sent_color = col_idx;
                                        last_sent_bright = q_bright;
                                        let p = LiveLightingParams {
                                            mode_id: hw_mode,
                                            speed: audio_speed.clamp(1, 5),
                                            brightness: q_bright,
                                            rgb: if flicker_on {
                                                pal.get(col_idx).copied()
                                            } else {
                                                None
                                            },
                                            direction: 0,
                                            symmetry: false,
                                            overwrite: false,
                                            single_color: flicker_on,
                                            cycle_mask: audio_mask,
                                            led_count: 11,
                                        };
                                        let _ = driver.set_live_lighting(&p);
                                    }
                                }
                            }
                        }
                        SoundReactiveMode::Starlight => {
                            // Official Starlight: Mono Water (mode 4) when quiet, hardware Flicker (mode 8) scaled by sound
                            if last_starlight_tx.elapsed() >= Duration::from_millis(95) {
                                let (hw_mode, dyn_speed, dyn_bright, sym) = if lvl < 0.025 {
                                    (4u8, 0u8, 4u8, true)
                                } else {
                                    let spd = (audio_speed.min(2) + (lvl * 4.0).round() as u8).min(5);
                                    let br = (5 + (lvl * 2.0).round() as u8).min(7);
                                    (8u8, spd, br, false)
                                };
                                if hw_mode != last_sent_mode
                                    || dyn_speed != last_sent_speed
                                    || dyn_bright != last_sent_bright
                                {
                                    last_starlight_tx = Instant::now();
                                    last_sent_mode = hw_mode;
                                    last_sent_speed = dyn_speed;
                                    last_sent_bright = dyn_bright;
                                    let p = LiveLightingParams {
                                        mode_id: hw_mode,
                                        speed: dyn_speed,
                                        brightness: dyn_bright,
                                        rgb: None,
                                        direction: 0,
                                        symmetry: sym,
                                        overwrite: false,
                                        single_color: false,
                                        cycle_mask: audio_mask,
                                        led_count: 11,
                                    };
                                    let _ = driver.set_live_lighting(&p);
                                }
                            }
                        }
                    }
                    wake();
                }

                thread::sleep(Duration::from_millis(if audio_active { 15 } else { 80 }));
            }
        })
        .expect("spawn openmouse-hw thread")
}
