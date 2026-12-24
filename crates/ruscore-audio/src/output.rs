//! The open sound device, and noticing when it goes away or another one takes over.

use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::cpal::Device;
use rodio::{OutputStream, OutputStreamHandle, PlayError, Sink, Source, StreamError};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// Time between two looks at which device sound should go to.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// A sound device in use. It stays with that device until dropped.
pub(crate) struct Output {
    _stream: OutputStream,
    handle: OutputStreamHandle,
    device: Option<String>,
    /// Dangling once the thread that feeds the device has ended.
    alive: Weak<()>,
    pub sink: Sink,
    pub preview: Sink,
}

impl Output {
    pub fn open() -> Result<Self, StreamError> {
        // Asked before opening: if the device changes in between, it is noticed later.
        let device = default_device_name();
        let (stream, handle) = OutputStream::try_default()?;
        let new_sink = || Sink::try_new(&handle).map_err(|_| StreamError::NoDevice);
        let (sink, preview) = (new_sink()?, new_sink()?);
        let token = Arc::new(());
        let alive = Arc::downgrade(&token);
        handle.play_raw(Heartbeat(token)).map_err(|_| StreamError::NoDevice)?;
        Ok(Self { _stream: stream, handle, device, alive, sink, preview })
    }

    /// Whether sound should now go elsewhere, given the current default device.
    pub fn is_outdated(&self, default: Option<&str>) -> bool {
        self.alive.strong_count() == 0 || default.is_some_and(|name| self.device.as_deref() != Some(name))
    }

    pub fn device(&self) -> Option<String> {
        self.device.clone()
    }

    /// Drop what is playing and start afresh. A stopped [`Sink`] is not used again: it waits for
    /// the device to finish the old sound, for ever if the device is gone.
    pub fn renew_sink(&mut self) -> Result<&Sink, PlayError> {
        self.sink = Sink::try_new(&self.handle)?;
        Ok(&self.sink)
    }

    /// Like [`Self::renew_sink`], for previews.
    pub fn renew_preview(&mut self) -> Result<&Sink, PlayError> {
        self.preview = Sink::try_new(&self.handle)?;
        Ok(&self.preview)
    }

    /// Leave this in the state that unplugging the device does.
    #[cfg(test)]
    pub fn unplug(&mut self) {
        self.alive = Weak::new();
        for sink in [&mut self.sink, &mut self.preview] {
            let busy = !sink.empty();
            *sink = Sink::new_idle().0;
            if busy {
                sink.append(rodio::source::Zero::<f32>::new(1, 44_100));
            }
        }
    }
}

/// Silence that is dropped together with the thread that plays it.
struct Heartbeat(#[allow(dead_code)] Arc<()>);

impl Iterator for Heartbeat {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        Some(0.0)
    }
}

impl Source for Heartbeat {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        1
    }

    fn sample_rate(&self) -> u32 {
        44_100
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

fn default_device_name() -> Option<String> {
    // `cpal` panics if the device goes away while it is asked for its name.
    std::panic::catch_unwind(|| rodio::cpal::default_host().default_output_device().and_then(|d: Device| d.name().ok()))
        .ok()
        .flatten()
}

/// Keeps track of the default device on a thread of its own, as asking can take a while.
pub(crate) struct DefaultDevice(Arc<Mutex<Option<String>>>);

impl DefaultDevice {
    pub fn watch(now: Option<String>) -> Self {
        let name = Arc::new(Mutex::new(now));
        let shared = Arc::downgrade(&name);
        std::thread::spawn(move || loop {
            std::thread::sleep(LOOK_EVERY);
            let latest = default_device_name();
            let Some(name) = shared.upgrade() else { break };
            *name.lock().unwrap() = latest;
        });
        Self(name)
    }

    pub fn name(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }

    /// Tell what was just found out by opening the device.
    pub fn set(&self, name: Option<String>) {
        *self.0.lock().unwrap() = name;
    }
}
