//! Low-overhead audio peak capture for sound-reactive mouse RGB effects.
//!
//! Uses Windows Core Audio (`IMMDeviceEnumerator` + `IAudioMeterInformation`)
//! to read hardware/OS-mixed peak levels without heavy FFT overhead, keeping
//! background tray CPU usage minimal.

pub use mouse_core::AudioSource;

#[derive(Debug, Clone, Copy)]
pub struct AudioSample {
    pub raw_peak: f32,
    pub smoothed: f32,
    pub available: bool,
}

impl Default for AudioSample {
    fn default() -> Self {
        Self {
            raw_peak: 0.0,
            smoothed: 0.0,
            available: false,
        }
    }
}

#[cfg(windows)]
mod win_wasapi {
    use super::AudioSample;
    use mouse_core::AudioSource;
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::{
        IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eConsole, eMultimedia, eRender,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    };

    pub struct PeakReader {
        source: AudioSource,
        meter: Option<IAudioMeterInformation>,
        com_initialized: bool,
        smoothed: f32,
        reacquire_ticks: u32,
    }

    impl PeakReader {
        pub fn new(source: AudioSource) -> Self {
            let ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
            let mut r = Self {
                source,
                meter: None,
                com_initialized: ok,
                smoothed: 0.0,
                reacquire_ticks: 0,
            };
            r.acquire();
            r
        }

        pub fn set_source(&mut self, source: AudioSource) {
            if self.source != source {
                self.source = source;
                self.meter = None;
                self.smoothed = 0.0;
                self.acquire();
            }
        }

        fn acquire(&mut self) {
            let flow = match self.source {
                AudioSource::SystemOutput => eRender,
                AudioSource::Microphone => eCapture,
            };
            let meter = unsafe {
                CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .and_then(|en| {
                        en.GetDefaultAudioEndpoint(flow, eMultimedia)
                            .or_else(|_| en.GetDefaultAudioEndpoint(flow, eConsole))
                    })
                    .and_then(|dev| dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None))
            };
            self.meter = meter.ok();
            self.reacquire_ticks = 0;
        }

        pub fn sample(&mut self, gain: f32) -> AudioSample {
            self.reacquire_ticks += 1;
            if self.meter.is_none() || self.reacquire_ticks >= 250 {
                self.acquire();
            }
            let Some(m) = &self.meter else {
                self.smoothed *= 0.85;
                return AudioSample {
                    raw_peak: 0.0,
                    smoothed: self.smoothed,
                    available: false,
                };
            };

            match unsafe { m.GetPeakValue() } {
                Ok(raw) => {
                    let scaled = (raw * gain.clamp(0.3, 4.0)).clamp(0.0, 1.0);
                    if scaled > self.smoothed {
                        self.smoothed = self.smoothed * 0.35 + scaled * 0.65;
                    } else {
                        self.smoothed = self.smoothed * 0.80 + scaled * 0.20;
                    }
                    AudioSample {
                        raw_peak: raw,
                        smoothed: self.smoothed,
                        available: true,
                    }
                }
                Err(_) => {
                    self.meter = None;
                    self.smoothed *= 0.85;
                    AudioSample {
                        raw_peak: 0.0,
                        smoothed: self.smoothed,
                        available: false,
                    }
                }
            }
        }
    }

    impl Drop for PeakReader {
        fn drop(&mut self) {
            self.meter = None;
            if self.com_initialized {
                unsafe { CoUninitialize() };
            }
        }
    }
}

#[cfg(not(windows))]
mod fallback {
    use super::AudioSample;
    pub use mouse_core::AudioSource;

    pub struct PeakReader {
        _source: AudioSource,
    }

    impl PeakReader {
        pub fn new(source: AudioSource) -> Self {
            Self { _source: source }
        }
        pub fn set_source(&mut self, source: AudioSource) {
            self._source = source;
        }
        pub fn sample(&mut self, _gain: f32) -> AudioSample {
            AudioSample::default()
        }
    }
}

#[cfg(windows)]
pub use win_wasapi::PeakReader;
#[cfg(not(windows))]
pub use fallback::PeakReader;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_reader_smoke_test() {
        let mut reader = PeakReader::new(AudioSource::SystemOutput);
        let s1 = reader.sample(1.25);
        assert!((0.0..=1.0).contains(&s1.smoothed));
        reader.set_source(AudioSource::Microphone);
        let s2 = reader.sample(1.0);
        assert!((0.0..=1.0).contains(&s2.smoothed));
    }
}
