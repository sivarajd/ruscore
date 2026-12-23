//! The SoundFonts RuScore offers, and fetching one in the background.

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// RuScore's own copies: the author of GeneralUser GS asks not to link to his files.
const DOWNLOADS: &str = "https://github.com/sivarajd/ruscore/releases/download/soundfonts-1";

/// A download that brings nothing for this long has failed.
const STALLED: Duration = Duration::from_secs(45);

/// A SoundFont the user can pick.
#[derive(Debug, PartialEq, Eq)]
pub struct FontChoice {
    pub name: &'static str,
    pub about: &'static str,
    pub license_name: &'static str,
    file: &'static str,
    bytes: u64,
    sha256: &'static str,
    license: &'static str,
}

const GENERALUSER_LICENSE: &str = include_str!("../assets/soundfonts/GeneralUser-GS-LICENSE.txt");
const MUSESCORE_LICENSE: &str = include_str!("../assets/soundfonts/MuseScore_General-LICENSE.txt");

/// The first is the suggested one.
pub static CHOICES: [FontChoice; 4] = [
    FontChoice {
        name: "GeneralUser GS",
        about: "Good sound for every instrument. A small download that loads at once.",
        license_name: "Free to use",
        file: "GeneralUser-GS.sf2",
        bytes: 32_319_396,
        sha256: "9575028c7a1f589f5770fccc8cff2734566af40cd26ed836944e9a5152688cfe",
        license: GENERALUSER_LICENSE,
    },
    FontChoice {
        name: "GeneralUser GS, compressed",
        about: "Nearly the same sound in the smallest download. It takes about a second to load each \
                time RuScore starts, and leaves out the extra variation sounds and drum kits.",
        license_name: "Free to use",
        file: "GeneralUser-GS-small.sf3",
        bytes: 9_039_296,
        sha256: "e5c5bf4098b774d47848a7e7c7ac8b585da173d2c588985aca6679d406e72663",
        license: GENERALUSER_LICENSE,
    },
    FontChoice {
        name: "MuseScore General",
        about: "The sounds of MuseScore 3, in full quality. A large download.",
        license_name: "MIT license",
        file: "MuseScore_General.sf2",
        bytes: 215_614_036,
        sha256: "ee51d2c4b1525e70f19a45909c4fd7a2e26d91d115fa89dbf5a6bc413d8b9bf3",
        license: MUSESCORE_LICENSE,
    },
    FontChoice {
        name: "MuseScore General, compressed",
        about: "The same sounds with minor compression. A smaller download, but it takes a few \
                seconds to load each time RuScore starts.",
        license_name: "MIT license",
        file: "MuseScore_General.sf3",
        bytes: 39_900_972,
        sha256: "5b85b6c2c61d10b2b91cddd41efcce7b25cd31c8271d511c73afafbef20b6fa3",
        license: MUSESCORE_LICENSE,
    },
];

impl FontChoice {
    pub fn megabytes(&self) -> u64 {
        (self.bytes + 500_000) / 1_000_000
    }

    /// Where the font is kept once downloaded.
    pub fn path(&self) -> PathBuf {
        folder().join(self.file)
    }

    pub fn is_downloaded(&self) -> bool {
        std::fs::metadata(self.path()).is_ok_and(|m| m.len() == self.bytes)
    }
}

/// Fonts are large, so on Windows they stay out of the profile that roams between computers.
fn folder() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA").filter(|f| !f.is_empty() && !cfg!(test));
    let base = match local {
        Some(local) if cfg!(windows) => PathBuf::from(local).join("RuScore"),
        _ => crate::backend::app_data_dir(),
    };
    base.join("soundfonts")
}

/// A download running in the background. Dropping it stops it.
pub struct Download {
    pub choice: &'static FontChoice,
    received: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
    done: Receiver<Result<(), String>>,
    last_progress: (u64, Instant),
}

impl Download {
    pub fn start(choice: &'static FontChoice) -> Self {
        Self::start_from(DOWNLOADS, choice)
    }

    pub(crate) fn start_from(base: &str, choice: &'static FontChoice) -> Self {
        let url = format!("{base}/{}", choice.file);
        let received = Arc::new(AtomicU64::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));
        let (tx, done) = std::sync::mpsc::channel();
        let (count, stop) = (received.clone(), cancelled.clone());
        std::thread::spawn(move || {
            let _ = tx.send(fetch(&url, choice, &choice.path(), &count, &stop));
        });
        Self { choice, received, cancelled, done, last_progress: (0, Instant::now()) }
    }

    /// Between 0 and 1.
    pub fn progress(&self) -> f32 {
        self.received.load(Ordering::Relaxed) as f32 / self.choice.bytes as f32
    }

    /// The outcome, once there is one.
    pub fn poll(&mut self) -> Option<Result<(), String>> {
        match self.done.try_recv() {
            Ok(result) => return Some(result),
            Err(TryRecvError::Disconnected) => {
                return Some(Err("The download stopped unexpectedly.".into()));
            }
            Err(TryRecvError::Empty) => {}
        }
        let received = self.received.load(Ordering::Relaxed);
        if received != self.last_progress.0 {
            self.last_progress = (received, Instant::now());
        }
        // The last bytes may still be on their way to a slow disk.
        let waiting = received < self.choice.bytes;
        (waiting && self.last_progress.1.elapsed() > STALLED)
            .then(|| Err("The connection stopped responding.".into()))
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// Download to a temporary file, and put it in place only if it is exactly the font expected.
fn fetch(
    url: &str,
    choice: &FontChoice,
    dest: &Path,
    received: &AtomicU64,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    let folder = dest.parent().ok_or("There is no folder to save to.")?;
    let cannot_save = |e: std::io::Error| format!("The file could not be saved: {e}");
    std::fs::create_dir_all(folder).map_err(cannot_save)?;
    remove_leftovers(folder);

    // A cancelled download may still be winding down, so each has a file of its own.
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let part = folder.join(format!("{}-{count}.part", std::process::id()));
    let result = fetch_part(url, choice, &part, received, cancelled).and_then(|()| {
        // The license has to come along with every copy.
        std::fs::write(folder.join(format!("{}-LICENSE.txt", choice.file)), choice.license)
            .and_then(|()| std::fs::rename(&part, dest))
            .map_err(cannot_save)
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

fn fetch_part(
    url: &str,
    choice: &FontChoice,
    part: &Path,
    received: &AtomicU64,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .user_agent("RuScore")
        .timeout_resolve(Some(Duration::from_secs(15)))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .build()
        .into();
    let response = agent.get(url).call().map_err(|e| match e {
        ureq::Error::StatusCode(code) => format!("The server answered with error {code}."),
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => {
            "The server could not be reached. Check the internet connection.".to_string()
        }
        other => format!("The server could not be reached: {other}"),
    })?;

    let mut body = response.into_body().into_reader();
    let cannot_save = |e: std::io::Error| format!("The file could not be saved: {e}");
    let mut file = std::fs::File::create(part).map_err(cannot_save)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut total = 0;
    loop {
        let read = body.read(&mut buffer).map_err(|e| format!("The connection was lost: {e}"))?;
        if cancelled.load(Ordering::Relaxed) {
            return Err("Cancelled.".into());
        }
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > choice.bytes {
            break;
        }
        hash.update(&buffer[..read]);
        file.write_all(&buffer[..read]).map_err(cannot_save)?;
        received.store(total, Ordering::Relaxed);
    }
    if total < choice.bytes {
        return Err("The connection was lost before the end.".into());
    }
    let sum: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    if total != choice.bytes || sum != choice.sha256 {
        return Err("The downloaded file is not the expected one, so it was not kept.".into());
    }
    file.sync_all().map_err(cannot_save)
}

/// Remove what a download left behind when RuScore was closed in the middle of it.
fn remove_leftovers(folder: &Path) {
    let old = |path: &Path| {
        let age = path.metadata().ok()?.modified().ok()?.elapsed().ok()?;
        Some(age > Duration::from_secs(3600))
    };
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "part") && old(&path) == Some(true) {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::net::TcpListener;

    /// "hello", which is no font but will do for downloading.
    static HELLO: FontChoice = FontChoice {
        name: "Hello",
        about: "",
        license_name: "",
        file: "hello.sf2",
        bytes: 5,
        sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
        license: "Do as you like.",
    };

    /// Answer one request with `reply`, then hang up, or go quiet if `stay`.
    pub(crate) fn serve(reply: &'static str, stay: bool) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 2048]);
            stream.write_all(reply.as_bytes()).unwrap();
            if stay {
                std::thread::sleep(Duration::from_secs(20));
            }
        });
        url
    }

    fn fetch_hello(base: &str, name: &str) -> (Result<(), String>, PathBuf) {
        let folder = std::env::temp_dir().join(format!("ruscore_font_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let dest = folder.join(HELLO.file);
        let (count, stop) = (AtomicU64::new(0), AtomicBool::new(false));
        let result = fetch(&format!("{base}/hello.sf2"), &HELLO, &dest, &count, &stop);
        let parts = std::fs::read_dir(&folder).unwrap().flatten();
        let parts = parts.filter(|e| e.path().extension().is_some_and(|e| e == "part")).count();
        assert_eq!(parts, 0, "nothing half-done is left");
        (result, dest)
    }

    #[test]
    fn a_good_download_is_kept_with_its_license() {
        let base = serve("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello", false);
        let (result, dest) = fetch_hello(&base, "good");
        assert_eq!(result, Ok(()));
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello");
        let license = dest.with_file_name("hello.sf2-LICENSE.txt");
        assert_eq!(std::fs::read_to_string(license).unwrap(), HELLO.license);
        std::fs::remove_dir_all(dest.parent().unwrap()).ok();
    }

    #[test]
    fn a_bad_download_is_not_kept() {
        for (name, reply, reason) in [
            ("missing", "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n", "error 404"),
            ("cut", "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhel", "connection was lost"),
            ("short", "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nhel", "connection was lost"),
            ("other", "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\njello", "not the expected one"),
            ("long", "HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nhello!", "not the expected one"),
        ] {
            let (result, dest) = fetch_hello(&serve(reply, false), name);
            let error = result.expect_err(name);
            assert!(error.contains(reason), "{name}: {error}");
            assert!(!dest.exists(), "{name}");
            std::fs::remove_dir_all(dest.parent().unwrap()).ok();
        }
    }

    #[test]
    fn no_connection_is_explained() {
        // A port that was free a moment ago has nobody listening.
        let address = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let (result, dest) = fetch_hello(&format!("http://{address}"), "offline");
        assert!(result.unwrap_err().contains("could not be reached"));
        std::fs::remove_dir_all(dest.parent().unwrap()).ok();
    }

    #[test]
    fn a_silent_server_counts_as_failed() {
        let base = serve("HTTP/1.1 200 OK\r\nContent-Length: 32319396\r\n\r\nhel", true);
        let mut download = Download::start_from(&base, &CHOICES[0]);
        assert_eq!(download.poll(), None);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(download.poll(), None);
        assert!(download.progress() > 0.0);
        let Some(long_ago) = Instant::now().checked_sub(STALLED * 2) else { return };
        download.last_progress.1 = long_ago;
        assert!(download.poll().unwrap().unwrap_err().contains("stopped responding"));
    }

    #[test]
    #[ignore = "downloads nearly 300 MB; run it after changing a font or where it is published"]
    fn the_published_fonts_download_and_open() {
        for choice in &CHOICES {
            let mut download = Download::start(choice);
            let result = loop {
                if let Some(result) = download.poll() {
                    break result;
                }
                std::thread::sleep(Duration::from_millis(100));
            };
            assert_eq!(result, Ok(()), "{}", choice.name);
            assert!(choice.is_downloaded());
            assert!(ruscore_audio::LoadedSoundFont::open(&choice.path()).is_ok(), "{}", choice.name);
            std::fs::remove_file(choice.path()).ok();
        }
    }
}
