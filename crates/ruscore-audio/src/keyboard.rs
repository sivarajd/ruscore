//! MIDI keyboards: which are plugged in, and the keys played on the one in use.
//!
//! A thread looks for keyboards and opens the chosen one, so that plugging one in later, or
//! pulling it out and in again, needs nothing from the user and never holds up the window.

use std::any::Any;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often to look whether a keyboard came or went.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// Whether this build can read MIDI keyboards.
pub const SUPPORTED: bool = cfg!(windows);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    /// A key went down, by its MIDI number.
    Pressed(u8),
    Released(u8),
    /// The keyboard went away or was changed: no key is down any more.
    AllReleased,
}

/// The keyboard to listen to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum KeyboardChoice {
    /// The first one found.
    #[default]
    Automatic,
    Off,
    Named(String),
}

impl KeyboardChoice {
    pub fn from_setting(text: &str) -> Self {
        match text.trim() {
            "off" => Self::Off,
            named => named.strip_prefix("name:").map_or(Self::Automatic, |n| Self::Named(n.trim().to_string())),
        }
    }

    pub fn to_setting(&self) -> String {
        match self {
            Self::Automatic => "auto".into(),
            Self::Off => "off".into(),
            Self::Named(name) => format!("name:{name}"),
        }
    }

    fn pick<'a>(&self, found: &'a [String]) -> Option<&'a String> {
        match self {
            Self::Automatic => found.first(),
            Self::Off => None,
            Self::Named(name) => found.iter().find(|f| *f == name),
        }
    }
}

/// What is known about the keyboards right now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyboardState {
    pub found: Vec<String>,
    /// The one whose keys are heard.
    pub connected: Option<String>,
    /// Why the wanted one is not.
    pub problem: Option<String>,
}

type Heard = Box<dyn Fn(KeyEvent) + Send + Sync>;
/// An open keyboard, closed by dropping it.
type Connection = Box<dyn Any>;

/// The system's way to list and open keyboards, replaced in tests.
trait Ports: Send + 'static {
    fn names(&self) -> Vec<String>;
    fn open(&self, name: &str, heard: Heard) -> Result<Connection, String>;
}

pub struct Keyboards {
    choice: Sender<KeyboardChoice>,
    events: Receiver<KeyEvent>,
    state: Arc<Mutex<KeyboardState>>,
}

impl Keyboards {
    /// Start listening. `wake` is called from another thread when there is something new.
    pub fn listen(choice: KeyboardChoice, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self::listen_to(system::System, choice, Arc::new(wake), LOOK_EVERY)
    }

    fn listen_to(ports: impl Ports, first: KeyboardChoice, wake: Arc<dyn Fn() + Send + Sync>, look_every: Duration) -> Self {
        let (choice, choices) = channel();
        let (heard, events) = channel();
        let state = Arc::new(Mutex::new(KeyboardState::default()));
        let shared = state.clone();
        std::thread::spawn(move || {
            let mut choice = first;
            let mut open: Option<(String, Connection)> = None;
            loop {
                let found = ports.names();
                let wanted = choice.pick(&found).cloned();
                if open.as_ref().map(|(name, _)| name) != wanted.as_ref() && open.take().is_some() {
                    let _ = heard.send(KeyEvent::AllReleased);
                }
                let mut problem = None;
                if let (Some(name), None) = (wanted, &open) {
                    let (heard, wake) = (heard.clone(), wake.clone());
                    let tell = move |event| {
                        if heard.send(event).is_ok() {
                            wake();
                        }
                    };
                    match ports.open(&name, Box::new(tell)) {
                        Ok(connection) => open = Some((name, connection)),
                        Err(e) => problem = Some(e),
                    }
                }
                let connected = open.as_ref().map(|(name, _)| name.clone());
                let now = KeyboardState { found, connected, problem };
                let before = std::mem::replace(&mut *shared.lock().unwrap(), now.clone());
                if before != now {
                    wake();
                }
                match choices.recv_timeout(look_every) {
                    Ok(next) => choice = next,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Self { choice, events, state }
    }

    pub fn choose(&self, choice: KeyboardChoice) {
        let _ = self.choice.send(choice);
    }

    /// The keys played since the last call.
    pub fn poll(&self) -> Vec<KeyEvent> {
        self.events.try_iter().collect()
    }

    pub fn state(&self) -> KeyboardState {
        self.state.lock().unwrap().clone()
    }
}

/// The key played with a short MIDI message, on whichever channel.
#[cfg_attr(not(windows), allow(dead_code))]
fn key_event(status: u8, key: u8, velocity: u8) -> Option<KeyEvent> {
    match (status & 0xF0, velocity) {
        (0x80, _) | (0x90, 0) => Some(KeyEvent::Released(key & 0x7F)),
        (0x90, _) => Some(KeyEvent::Pressed(key & 0x7F)),
        _ => None,
    }
}

#[cfg(windows)]
mod system {
    use super::{key_event, Connection, Heard, Ports};
    use windows_sys::Win32::Media::Audio::{
        midiInClose, midiInGetDevCapsW, midiInGetNumDevs, midiInOpen, midiInStart, midiInStop, CALLBACK_FUNCTION,
        HMIDIIN, MIDIINCAPSW,
    };
    use windows_sys::Win32::Media::{MM_MIM_DATA, MMSYSERR_ALLOCATED, MMSYSERR_NOERROR, MMSYSERR_NOMEM};

    pub struct System;

    fn name_of(device: u32) -> Option<String> {
        let mut caps = MIDIINCAPSW::default();
        // SAFETY: `caps` is writable and of the size given.
        let result = unsafe { midiInGetDevCapsW(device as usize, &mut caps, size_of::<MIDIINCAPSW>() as u32) };
        let name = caps.szPname; // The struct is packed, so no reference into it.
        let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        (result == MMSYSERR_NOERROR).then(|| String::from_utf16_lossy(&name[..end]).trim().to_string())
    }

    fn devices() -> impl Iterator<Item = (u32, String)> {
        // SAFETY: takes nothing and only counts.
        let count = unsafe { midiInGetNumDevs() };
        (0..count).filter_map(|device| Some((device, name_of(device)?)))
    }

    impl Ports for System {
        fn names(&self) -> Vec<String> {
            devices().map(|(_, name)| name).collect()
        }

        fn open(&self, name: &str, heard: Heard) -> Result<Connection, String> {
            let device = devices().find(|(_, n)| n == name).ok_or("it was unplugged")?.0;
            let heard = Box::into_raw(Box::new(heard));
            // From here on dropping it closes what is open and frees `heard`.
            let mut open = Open { handle: std::ptr::null_mut(), heard };
            // SAFETY: `heard` lives until the device is closed, after which it is not called.
            let result = unsafe {
                midiInOpen(&mut open.handle, device, on_message as *const () as usize, heard as usize, CALLBACK_FUNCTION)
            };
            match result {
                MMSYSERR_NOERROR => {}
                // Windows says "no memory" as well for a keyboard that another program has.
                MMSYSERR_ALLOCATED | MMSYSERR_NOMEM => return Err("another program is using it".into()),
                code => return Err(format!("Windows error {code}")),
            }
            // SAFETY: the handle was just opened.
            match unsafe { midiInStart(open.handle) } {
                MMSYSERR_NOERROR => Ok(Box::new(open)),
                code => Err(format!("Windows error {code}")),
            }
        }
    }

    struct Open {
        /// Null while the device is not open.
        handle: HMIDIIN,
        heard: *mut Heard,
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: the handle is open or null, and once it is closed nothing uses `heard`.
            unsafe {
                if !self.handle.is_null() {
                    midiInStop(self.handle);
                    if midiInClose(self.handle) != MMSYSERR_NOERROR {
                        return; // Still open, so `heard` has to stay.
                    }
                }
                drop(Box::from_raw(self.heard));
            }
        }
    }

    unsafe extern "system" fn on_message(_: HMIDIIN, message: u32, heard: usize, data: usize, _time: usize) {
        if message == MM_MIM_DATA {
            let [status, key, velocity, _] = (data as u32).to_le_bytes();
            if let Some(event) = key_event(status, key, velocity) {
                // SAFETY: this is the pointer given to `midiInOpen`, valid while it is open.
                unsafe { (*(heard as *const Heard))(event) };
            }
        }
    }
}

#[cfg(not(windows))]
mod system {
    use super::{Connection, Heard, Ports};

    pub struct System;

    impl Ports for System {
        fn names(&self) -> Vec<String> {
            Vec::new()
        }

        fn open(&self, _: &str, _: Heard) -> Result<Connection, String> {
            Err("not possible on this system yet".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Fake {
        plugged: Arc<Mutex<Vec<&'static str>>>,
        busy: Arc<Mutex<bool>>,
        open: Arc<Mutex<Option<Heard>>>,
    }

    struct Closing(Fake);

    impl Drop for Closing {
        fn drop(&mut self) {
            *self.0.open.lock().unwrap() = None;
        }
    }

    impl Ports for Fake {
        fn names(&self) -> Vec<String> {
            self.plugged.lock().unwrap().iter().map(|n| n.to_string()).collect()
        }

        fn open(&self, _: &str, heard: Heard) -> Result<Connection, String> {
            if *self.busy.lock().unwrap() {
                return Err("busy".into());
            }
            *self.open.lock().unwrap() = Some(heard);
            Ok(Box::new(Closing(self.clone())))
        }
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        for _ in 0..400 {
            if done() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("waited in vain: {what}");
    }

    #[test]
    fn keyboards_come_go_and_can_be_chosen() {
        let fake = Fake::default();
        let woken = Arc::new(Mutex::new(0));
        let count = woken.clone();
        let wake = Arc::new(move || *count.lock().unwrap() += 1);
        let keys = Keyboards::listen_to(fake.clone(), KeyboardChoice::Automatic, wake, Duration::from_millis(5));
        let connected = |name: Option<&str>| keys.state().connected.as_deref() == name;
        let plug = |names: &[&'static str]| *fake.plugged.lock().unwrap() = names.to_vec();

        *fake.busy.lock().unwrap() = true;
        plug(&["Piano"]);
        until("the problem", || keys.state().problem.as_deref() == Some("busy"));
        *fake.busy.lock().unwrap() = false;
        until("the first one", || connected(Some("Piano")) && keys.state().problem.is_none());
        let before = *woken.lock().unwrap();
        fake.open.lock().unwrap().as_ref().unwrap()(KeyEvent::Pressed(60));
        assert_eq!(keys.poll(), [KeyEvent::Pressed(60)]);
        assert!(*woken.lock().unwrap() > before);

        plug(&[]);
        until("it was unplugged", || connected(None));
        assert_eq!(keys.poll(), [KeyEvent::AllReleased]);
        plug(&["Pads", "Piano"]);
        until("another one", || connected(Some("Pads")));
        keys.choose(KeyboardChoice::Named("Piano".into()));
        until("the chosen one", || connected(Some("Piano")));
        keys.choose(KeyboardChoice::Off);
        until("off", || connected(None) && keys.state().found.len() == 2);
        assert!(fake.open.lock().unwrap().is_none());
        keys.choose(KeyboardChoice::Automatic);
        until("back on", || connected(Some("Pads")));
        drop(keys);
        until("closed at the end", || fake.open.lock().unwrap().is_none());
    }

    #[test]
    fn only_keys_are_heard() {
        assert_eq!(key_event(0x93, 60, 80), Some(KeyEvent::Pressed(60)));
        assert_eq!(key_event(0x93, 60, 0), Some(KeyEvent::Released(60)));
        assert_eq!(key_event(0x80, 60, 64), Some(KeyEvent::Released(60)));
        // Pedal, clock and the "still here" that many keyboards send all the time.
        assert_eq!([0xB0, 0xF8, 0xFE].map(|status| key_event(status, 64, 127)), [None; 3]);
    }

    #[test]
    fn choices_survive_the_settings_file() {
        for choice in [KeyboardChoice::Automatic, KeyboardChoice::Off, KeyboardChoice::Named("off".into())] {
            assert_eq!(KeyboardChoice::from_setting(&choice.to_setting()), choice);
        }
        assert_eq!(KeyboardChoice::from_setting(""), KeyboardChoice::Automatic);
    }

    #[test]
    fn the_system_can_be_asked_for_keyboards() {
        let names = system::System.names();
        println!("keyboards here: {names:?}");
        assert!(system::System.open("no such keyboard", Box::new(|_| {})).is_err());
    }
}
