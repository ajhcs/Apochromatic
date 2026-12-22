//! prev: drawing on the CPU while the GPU gets ready.
//!
//! Loading a graphics driver takes hundreds of milliseconds, and iced drew
//! nothing until it was done. Here the secondary renderer draws from the
//! first frame, the primary compositor is made on a thread of its own, and
//! each window moves over once the GPU holds the pictures it shows, so that
//! none is missing for a frame.
//!
//! Only on Windows, where a window can go from one to the other: GDI draws
//! until the first frame of a swapchain is presented.
use crate::core::image::{self, Allocation, Handle, Memory};
use crate::graphics::compositor::{Display, Window};
use crate::graphics::{self, Error, Settings, Shell};

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread;
use std::time::Duration;

/// How long closing the app waits for a driver that is still loading: to
/// end the process in the middle of that can hang it.
const DRIVER_TIME: Duration = Duration::from_secs(3);

/// The primary compositor, as far as it got.
#[derive(Debug)]
pub enum Gpu<A> {
    Warming(Warming<A>),
    Ready(A),
    Failed,
}

impl<A> Gpu<A> {
    pub fn is_warming(&self) -> bool {
        matches!(self, Self::Warming(_))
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

/// A compositor being made on another thread.
#[derive(Debug)]
pub struct Warming<A>(Receiver<Result<A, Error>>);

impl<A: graphics::Compositor + Send + 'static> Warming<A> {
    /// Starts making the compositor, or gives nothing where that has to
    /// happen on the thread of the windows.
    pub fn start(
        settings: Settings,
        display: impl Display + Clone,
        window: impl Window + Clone,
        shell: Shell,
    ) -> Option<Self> {
        let window = AnyThread::new(window)?;
        let (sender, receiver) = mpsc::channel();
        let make = move || {
            let compositor = A::with_backend(settings, display, window, shell.clone(), None);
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

    impl<W> AnyThread<W> {
        pub fn new(_window: W) -> Option<Self> {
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
    fn a_driver_that_fails_or_dies_leaves_the_cpu_drawing() {
        let (sender, receiver) = mpsc::channel::<Result<u8, Error>>();
        let mut gpu = Gpu::Warming(Warming(receiver));
        assert!(gpu.look().is_none() && gpu.is_warming());
        drop(sender);
        assert!(gpu.look().is_none() && !gpu.is_warming());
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
