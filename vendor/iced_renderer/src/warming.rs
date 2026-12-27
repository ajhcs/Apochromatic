//! Apochromatic: drawing on the CPU until the GPU is wanted and ready.
//!
//! Loading a graphics driver takes hundreds of milliseconds and more memory
//! than all the rest of the app. Here the secondary renderer draws from the
//! first frame. Only for a window that asks for it is the primary compositor
//! made, on a thread of its own, and that window moves over once the GPU
//! holds the pictures it shows, so that none is missing for a frame.
//!
//! Supported on Windows and on Linux X11 and Wayland windows.
use crate::core::image::{self, Allocation, Handle, Memory};
use crate::graphics::compositor::{Display, Window};
use crate::graphics::{self, Error, Settings, Shell};

use std::fmt;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

/// How long closing the app waits for a driver that is still loading: to
/// end the process in the middle of that can hang it.
const DRIVER_TIME: Duration = Duration::from_secs(3);

/// The window a surface was made for, to make another one.
pub type SharedWindow = Arc<dyn Window>;

/// The time between two pictures of the display a window is on. It is asked
/// for again now and then, as the window can move to another one.
#[derive(Debug, Default)]
pub struct Refresh(Option<(Instant, Option<Duration>)>);

impl Refresh {
    const KEPT: Duration = Duration::from_secs(1);

    /// `None` where it is not known, or where the system paces frames.
    pub fn of(&mut self, window: &SharedWindow, now: Instant) -> Option<Duration> {
        match self.0 {
            Some((asked, refresh)) if now.duration_since(asked) < Self::KEPT => refresh,
            _ => {
                let refresh = refresh(window);
                self.0 = Some((now, refresh));
                refresh
            }
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn refresh(window: &SharedWindow) -> Option<Duration> {
    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW,
        MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow,
    };

    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: plain data that is valid when zeroed, with the sizes Windows
    // asks for, passed to calls that write no more than that.
    let hertz = unsafe {
        let monitor = MonitorFromWindow(handle.hwnd.get() as _, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let mut mode: DEVMODEW = std::mem::zeroed();
        mode.dmSize = size_of::<DEVMODEW>() as u16;
        let known = GetMonitorInfoW(monitor, (&raw mut info).cast()) != 0
            && EnumDisplaySettingsW(info.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) != 0;
        if known { mode.dmDisplayFrequency } else { 0 }
    };
    Some(interval(hertz))
}

#[cfg(not(windows))]
fn refresh(_window: &SharedWindow) -> Option<Duration> {
    None
}

/// Windows gives 0 or 1 for a display that does not say its rate.
#[cfg(any(windows, test))]
fn interval(hertz: u32) -> Duration {
    Duration::from_secs(1) / if hertz > 1 { hertz } else { 60 }
}

/// The primary compositor, as far as it got.
#[derive(Debug)]
pub enum Gpu<A> {
    /// Nobody asked for it yet, or anymore.
    Asleep(Option<Leaving>),
    Warming(Warming<A>),
    Ready(A),
    Failed,
}

/// What it takes to make the primary compositor for a window.
#[allow(clippy::type_complexity)]
pub struct Start<A>(
    Box<dyn Fn(SharedWindow, Option<Leaving>) -> Option<Warming<A>> + Send + Sync>,
);

impl<A: graphics::Compositor + Send + 'static> Start<A> {
    pub fn new(settings: Settings, display: impl Display + Clone, shell: Shell) -> Self {
        Self(Box::new(move |window, leaving| {
            Warming::start(settings, display.clone(), window, shell.clone(), leaving)
        }))
    }
}

impl<A> fmt::Debug for Start<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Start")
    }
}

impl<A> Gpu<A> {
    /// Has the compositor made, if nobody did so yet.
    pub fn wake(&mut self, start: &Start<A>, window: SharedWindow) {
        if let Self::Asleep(leaving) = self {
            let leaving = leaving.take();
            *self = (start.0)(window, leaving).map_or(Self::Failed, Self::Warming);
        }
    }

    /// The compositor, once it is there.
    pub fn look(&mut self) -> Option<&mut A> {
        if let Self::Warming(warming) = self {
            *self = match warming.0.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Ok(Ok(compositor)) => Self::Ready(compositor),
                Ok(Err(error)) => {
                    log::warn!("Drawing stays on the CPU: {error}");
                    Self::Failed
                }
                Err(TryRecvError::Disconnected) => Self::Failed,
            };
        }
        match self {
            Self::Ready(compositor) => Some(compositor),
            _ => None,
        }
    }
}

impl<A: Send + 'static> Gpu<A> {
    /// Lets the compositor go, with the memory of the driver. That takes the
    /// driver a while, so a thread does it.
    pub fn sleep(&mut self) {
        if !matches!(self, Self::Ready(_)) {
            return;
        }
        let Self::Ready(compositor) = std::mem::replace(self, Self::Asleep(None)) else {
            return;
        };
        let (sender, done) = mpsc::channel();
        let started = thread::Builder::new()
            .name("graphics driver".into())
            .spawn(move || {
                drop(compositor);
                let _ = sender.send(());
            });
        if started.is_ok() {
            *self = Self::Asleep(Some(Leaving(done)));
        }
    }
}

/// A compositor being let go on another thread.
#[derive(Debug)]
pub struct Leaving(Receiver<()>);

impl Drop for Leaving {
    fn drop(&mut self) {
        // At once when it is done.
        let _ = self.0.recv_timeout(DRIVER_TIME);
    }
}

/// A compositor being made on another thread.
#[derive(Debug)]
pub struct Warming<A>(Receiver<Result<A, Error>>);

impl<A: graphics::Compositor + Send + 'static> Warming<A> {
    /// Starts making the compositor, or gives nothing where that has to
    /// happen on the thread of the windows. One still being let go is gone
    /// before the new one is made.
    pub fn start(
        settings: Settings,
        display: impl Display + Clone,
        window: impl Window + Clone,
        shell: Shell,
        leaving: Option<Leaving>,
    ) -> Option<Self> {
        let window = AnyThread::new(window)?;
        let (sender, receiver) = mpsc::channel();
        let make = move || {
            drop(leaving);
            // Apochromatic: even enumerating CPU adapters can load LLVM.
            // Only automatic handoffs use this worker. An explicit wgpu
            // selection still goes straight to the requested backend.
            #[cfg(target_os = "linux")]
            if !graphics::render_budget::hardware_possible(std::path::Path::new("/dev")) {
                log::info!(target: "startup", "no accessible GPU device; skipping driver");
                let _ = sender.send(Err(Error::BackendError(
                    "no accessible GPU device".into(),
                )));
                shell.request_redraw();
                return;
            }
            log::info!(target: "startup", "requesting hardware acceleration");
            let compositor = A::with_backend(
                settings, display, window, shell.clone(), Some("wgpu-hardware"),
            );
            let _ = sender.send(graphics::futures::futures::executor::block_on(compositor));
            // The next frame picks it up.
            shell.request_redraw();
        };
        let _ = thread::Builder::new()
            .name("graphics driver".into())
            .spawn(make)
            .ok()?;
        Some(Self(receiver))
    }
}

impl<A> Drop for Warming<A> {
    fn drop(&mut self) {
        // At once when the compositor was taken or its thread is gone.
        let _ = self.0.recv_timeout(DRIVER_TIME);
    }
}

/// Whether a compositor for `window` can be made on another thread.
pub fn is_possible(window: impl Window) -> bool {
    AnyThread::new(window).is_some()
}

/// A window whose handle other threads may ask for, which winit refuses.
#[derive(Clone)]
struct AnyThread<W> {
    #[cfg(windows)]
    handle: raw_window_handle::Win32WindowHandle,
    window: W,
}

#[cfg(windows)]
mod any_thread {
    use super::AnyThread;
    use raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
        WindowHandle,
    };

    impl<W: HasWindowHandle> AnyThread<W> {
        pub fn new(window: W) -> Option<Self> {
            let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
                return None;
            };
            Some(Self { handle, window })
        }
    }

    impl<W> HasWindowHandle for AnyThread<W> {
        #[allow(unsafe_code)]
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            // SAFETY: a swapchain can be made for a window of another
            // thread, and `window` keeps this one from being destroyed.
            Ok(unsafe { WindowHandle::borrow_raw(self.handle.into()) })
        }
    }

    impl<W: HasDisplayHandle> HasDisplayHandle for AnyThread<W> {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            self.window.display_handle()
        }
    }
}

#[cfg(not(windows))]
mod any_thread {
    use super::AnyThread;
    use raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
    };

    impl<W: HasWindowHandle> AnyThread<W> {
        pub fn new(window: W) -> Option<Self> {
            #[cfg(target_os = "linux")]
            {
                use raw_window_handle::RawWindowHandle;
                if matches!(
                    window.window_handle().ok()?.as_raw(),
                    RawWindowHandle::Xlib(_)
                        | RawWindowHandle::Xcb(_)
                        | RawWindowHandle::Wayland(_)
                ) {
                    return Some(Self { window });
                }
            }
            let _ = window;
            None
        }
    }

    impl<W: HasWindowHandle> HasWindowHandle for AnyThread<W> {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            self.window.window_handle()
        }
    }

    impl<W: HasDisplayHandle> HasDisplayHandle for AnyThread<W> {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            self.window.display_handle()
        }
    }
}

/// The pictures a window draws and holds while it is drawn on the CPU.
#[derive(Debug, Clone, Default)]
pub struct Pictures {
    drawn: Vec<Handle>,
    held: Arc<Mutex<Vec<Weak<Memory>>>>,
}

impl Pictures {
    /// A new frame starts.
    pub fn reset(&mut self) {
        self.drawn.clear();
    }

    pub fn draw(&mut self, handle: &Handle) {
        if self.drawn.iter().all(|drawn| drawn.id() != handle.id()) {
            self.drawn.push(handle.clone());
        }
    }

    pub fn hold(&self, allocation: &Allocation) {
        let mut held = locked(&self.held);
        held.retain(|memory| memory.strong_count() > 0);
        held.push(allocation.downgrade());
    }

    /// Every picture the GPU has to hold before it draws the window, and
    /// for as long as what it stands for is held.
    fn wanted(&self) -> Vec<(Handle, Option<Weak<Memory>>)> {
        let held = locked(&self.held);
        let held = held.iter().filter_map(|memory| {
            let handle = Allocation::upgrade(memory)?.handle().clone();
            Some((handle, Some(memory.clone())))
        });
        let drawn = self.drawn.iter().map(|handle| (handle.clone(), None));
        held.chain(drawn).collect()
    }
}

/// A picture on the GPU, for a window that asked for it on the CPU.
#[derive(Debug)]
pub struct Held {
    _gpu: Allocation,
    /// The allocation the window has. `None` for a picture only drawn,
    /// which the renderer keeps for as long as each frame draws it.
    cpu: Option<Weak<Memory>>,
}

impl Held {
    pub fn is_wanted(&self) -> bool {
        self.cpu
            .as_ref()
            .is_some_and(|memory| memory.strong_count() > 0)
    }
}

/// A renderer taking in a window's pictures.
#[derive(Debug)]
pub struct Moving<R> {
    renderer: R,
    probe: Option<Handle>,
    waiting: usize,
    loaded: Arc<Mutex<Vec<Option<Held>>>>,
}

impl<R: image::Renderer<Handle = Handle>> Moving<R> {
    pub fn new(mut renderer: R, pictures: &Pictures) -> Self {
        let wanted = pictures.wanted();
        let loaded = Arc::new(Mutex::new(Vec::with_capacity(wanted.len())));
        let waiting = wanted.len();
        let probe = wanted.first().map(|(handle, _)| handle.clone());
        for (handle, cpu) in wanted {
            let loaded = loaded.clone();
            renderer.allocate_image(&handle, move |allocation| {
                let held = allocation.ok().map(|_gpu| Held { _gpu, cpu });
                locked(&loaded).push(held);
            });
        }
        Self {
            renderer,
            probe,
            waiting,
            loaded,
        }
    }

    /// Whether every picture was uploaded, or cannot be.
    pub fn is_ready(&self) -> bool {
        // Measuring makes the renderer look at what its worker finished.
        if let Some(probe) = &self.probe {
            let _ = self.renderer.measure_image(probe);
        }
        locked(&self.loaded).len() >= self.waiting
    }

    pub fn finish(self) -> (R, Vec<Held>) {
        let loaded = std::mem::take(&mut *locked(&self.loaded));
        (self.renderer, loaded.into_iter().flatten().collect())
    }
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compositor_let_go_is_gone_before_the_next_is_made() {
        struct Slow(Arc<Mutex<bool>>);
        impl Drop for Slow {
            fn drop(&mut self) {
                thread::sleep(Duration::from_millis(50));
                *locked(&self.0) = true;
            }
        }
        let gone = Arc::new(Mutex::new(false));
        let mut gpu = Gpu::Ready(Slow(gone.clone()));
        gpu.sleep();
        assert!(matches!(gpu, Gpu::Asleep(Some(_))));
        assert!(!*locked(&gone), "the window waited for the driver");
        drop(gpu);
        assert!(*locked(&gone));
    }

    #[test]
    fn a_display_without_a_rate_counts_as_60_hz() {
        assert_eq!(interval(165), Duration::from_secs(1) / 165);
        assert_eq!(interval(0), interval(60));
        assert_eq!(interval(1), interval(60));
    }

    #[test]
    fn a_driver_that_fails_or_dies_leaves_the_cpu_drawing() {
        let (sender, receiver) = mpsc::channel::<Result<u8, Error>>();
        let mut gpu = Gpu::Warming(Warming(receiver));
        assert!(gpu.look().is_none() && matches!(gpu, Gpu::Warming(_)));
        drop(sender);
        assert!(gpu.look().is_none() && matches!(gpu, Gpu::Failed));
    }

    #[test]
    fn a_driver_that_loaded_is_taken_once() {
        let (sender, receiver) = mpsc::channel::<Result<u8, Error>>();
        let mut gpu = Gpu::Warming(Warming(receiver));
        sender.send(Ok(7)).unwrap();
        assert_eq!(gpu.look(), Some(&mut 7));
        assert_eq!(gpu.look(), Some(&mut 7));
    }

    #[test]
    fn a_picture_is_wanted_once_a_frame_and_not_after_it() {
        let mut pictures = Pictures::default();
        let handle = Handle::from_rgba(1, 1, vec![0; 4]);
        pictures.draw(&handle);
        pictures.draw(&handle);
        assert_eq!(pictures.wanted().len(), 1);
        pictures.reset();
        assert!(pictures.wanted().is_empty());
    }
}
