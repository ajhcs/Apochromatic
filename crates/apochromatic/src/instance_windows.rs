//! Single instance on Windows: the first `Apochromatic` owns a named pipe, later
//! launches send their file paths to it and exit.
//!
//! Pipes cannot be half closed, so a request is its length (four bytes,
//! little endian) and then NUL-terminated absolute paths in UTF-8; an
//! empty request asks for a new window. The owner acknowledges with `ok`.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Stream, prelude::*};

const ACK: &[u8] = b"ok";
const MAX_REQUEST: u32 = 1 << 20;
/// How long a launch waits for the running app. One that is being killed
/// keeps its pipe for as long as the graphics driver takes to let go, which
/// can be many seconds, and never answers.
const ANSWER_TIME: Duration = Duration::from_secs(1);
/// How long a launch tries to take over from an app that is going.
const TAKE_OVER: Duration = Duration::from_secs(2);
const TRY_AGAIN: Duration = Duration::from_millis(20);

pub enum Role {
    /// This process owns the pipe and should serve requests.
    Primary(Listener),
    /// Another process took the request.
    Forwarded,
}

pub struct Listener {
    listener: interprocess::local_socket::Listener,
}

/// The pipe's name: one per user, and apart for development builds and
/// hidden runs.
pub fn pipe_name() -> String {
    // Never the user's own instance; see `hidden_run`.
    if let Some(folder) = apochromatic_store::paths::hidden_run() {
        let folder = folder.to_string_lossy();
        return format!(
            "Apochromatic-hidden-{}",
            folder.replace(['\\', '/', ':'], "-")
        );
    }
    let app = if apochromatic_store::paths::PRODUCTION {
        "Apochromatic"
    } else {
        "Apochromatic-dev"
    };
    let user = std::env::var("USERNAME").unwrap_or_default();
    format!("{app}-{user}-instance")
}

/// Becomes the primary instance, or hands `paths` to the running one.
pub fn claim_or_forward(name: &str, paths: &[PathBuf]) -> io::Result<Role> {
    let request = encode(paths)?;
    let end = Instant::now() + TAKE_OVER;
    loop {
        if let Some(listener) = claim(name)? {
            return Ok(Role::Primary(listener));
        }
        match forward_in_time(name, &request) {
            Ok(()) => return Ok(Role::Forwarded),
            // The owner is quitting or has just quit; try to take over, or
            // to reach who did.
            Err(error) if owner_is_gone(&error) && Instant::now() < end => {
                std::thread::sleep(TRY_AGAIN);
            }
            Err(error) => return Err(error),
        }
    }
}

/// Becomes the primary instance, unless there is one.
pub fn claim(name: &str) -> io::Result<Option<Listener>> {
    let pipe = name.to_ns_name::<GenericNamespaced>()?;
    match ListenerOptions::new().name(pipe).create_sync() {
        Ok(listener) => Ok(Some(Listener { listener })),
        // Windows refuses a second pipe of the same name with "access is
        // denied", other systems with "address in use".
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// Whether the pipe went away, before or while it was asked.
fn owner_is_gone(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::BrokenPipe | io::ErrorKind::UnexpectedEof
    )
}

/// Pipes have no time limit of their own, so another thread waits.
fn forward_in_time(name: &str, request: &[u8]) -> io::Result<()> {
    allow_foreground();
    let (sender, answer) = mpsc::channel();
    let (name, request) = (name.to_owned(), request.to_vec());
    std::thread::Builder::new()
        .name("forward".into())
        .spawn(move || sender.send(forward(&name, &request)))?;
    answer.recv_timeout(ANSWER_TIME).unwrap_or_else(|_| {
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "running instance does not answer",
        ))
    })
}

fn forward(name: &str, request: &[u8]) -> io::Result<()> {
    let mut stream = Stream::connect(name.to_ns_name::<GenericNamespaced>()?)?;
    let length = u32::try_from(request.len()).map_err(io::Error::other)?;
    stream.write_all(&length.to_le_bytes())?;
    stream.write_all(request)?;
    stream.flush()?;
    let mut reply = [0; 2];
    stream.read_exact(&mut reply)?;
    if reply == ACK {
        Ok(())
    } else {
        Err(io::Error::other("running instance did not acknowledge"))
    }
}

/// Lets the running Apochromatic bring the window it opens to the front. Windows
/// only allows that to the program in front, which is this launch.
#[allow(unsafe_code)]
fn allow_foreground() {
    if apochromatic_store::paths::hidden_run().is_some() {
        return;
    }
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    // SAFETY: takes no pointers; failing only leaves the window behind.
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
}

fn encode(paths: &[PathBuf]) -> io::Result<Vec<u8>> {
    let mut request = Vec::new();
    for path in paths {
        let absolute = std::path::absolute(path)?;
        let text = absolute
            .to_str()
            .ok_or_else(|| io::Error::other(format!("{} is not a valid name", path.display())))?;
        request.extend_from_slice(text.as_bytes());
        request.push(0);
    }
    Ok(request)
}

fn decode(request: &[u8]) -> Vec<PathBuf> {
    request
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .filter_map(|part| std::str::from_utf8(part).ok())
        .map(PathBuf::from)
        .collect()
}

fn serve(stream: &mut Stream) -> io::Result<Vec<PathBuf>> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    if length > MAX_REQUEST {
        return Err(io::Error::other("request too large"));
    }
    let mut request = vec![0; length as usize];
    stream.read_exact(&mut request)?;
    Ok(decode(&request))
}

impl Listener {
    /// Serves requests on a background thread, calling `on_request` for each.
    /// One it does not take, because the app is closing, is not
    /// acknowledged, and the launch it came from opens the files itself.
    pub fn spawn(self, on_request: impl Fn(Vec<PathBuf>) -> bool + Send + 'static) {
        std::thread::Builder::new()
            .name("Apochromatic-instance".into())
            .spawn(move || {
                for stream in self.listener.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let Ok(paths) = serve(&mut stream) else {
                        continue;
                    };
                    if !on_request(paths) {
                        continue;
                    }
                    let _ = stream.write_all(ACK);
                    let _ = stream.flush();
                }
            })
            .expect("spawn instance listener thread");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_launch_forwards_paths() {
        let name = format!("Apochromatic-test-{}", std::process::id());
        let Role::Primary(listener) = claim_or_forward(&name, &[]).unwrap() else {
            panic!("first launch must be primary");
        };
        let (sender, receiver) = mpsc::channel();
        listener.spawn(move |paths| sender.send(paths).is_ok());

        let files = [
            PathBuf::from(r"C:\Temp\a b.pdf"),
            PathBuf::from("relative.png"),
        ];
        assert!(matches!(
            claim_or_forward(&name, &files).unwrap(),
            Role::Forwarded
        ));
        let received = receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(received[0], PathBuf::from(r"C:\Temp\a b.pdf"));
        assert!(received[1].is_absolute() && received[1].ends_with("relative.png"));

        assert!(matches!(
            claim_or_forward(&name, &[]).unwrap(),
            Role::Forwarded
        ));
        assert!(
            receiver
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_closing_app_does_not_swallow_files() {
        let name = format!("Apochromatic-test-closing-{}", std::process::id());
        let Role::Primary(listener) = claim_or_forward(&name, &[]).unwrap() else {
            panic!("first launch must be primary");
        };
        listener.spawn(|_| false);
        // An error, on which a launch goes on without the other instance.
        assert!(claim_or_forward(&name, &[PathBuf::from("a.pdf")]).is_err());
    }

    #[test]
    fn a_launch_takes_over_from_an_app_that_goes() {
        let name = format!("Apochromatic-test-going-{}", std::process::id());
        let owner = claim(&name).unwrap().unwrap();
        assert!(claim(&name).unwrap().is_none());
        let launch = std::thread::spawn({
            let name = name.clone();
            move || claim_or_forward(&name, &[PathBuf::from("a.pdf")]).unwrap()
        });
        // Hears the launch and hangs up, as an app does that is going.
        drop(owner.listener.accept().unwrap());
        drop(owner);
        assert!(matches!(launch.join().unwrap(), Role::Primary(_)));
    }

    #[test]
    fn a_launch_does_not_wait_for_an_instance_that_never_answers() {
        let name = format!("Apochromatic-test-stuck-{}", std::process::id());
        // Owns the pipe and serves nobody, as a process being killed does.
        let _owner = claim_or_forward(&name, &[]).unwrap();
        let start = std::time::Instant::now();
        assert!(claim_or_forward(&name, &[PathBuf::from("a.pdf")]).is_err());
        assert!(start.elapsed() < ANSWER_TIME * 3);
    }

    #[test]
    fn decode_ignores_empty_segments() {
        assert_eq!(
            decode(b"C:\\a\0\0C:\\b\0"),
            vec![PathBuf::from(r"C:\a"), PathBuf::from(r"C:\b")]
        );
        assert!(decode(b"").is_empty());
    }
}
