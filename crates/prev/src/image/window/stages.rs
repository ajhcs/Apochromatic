//! Large photos arrive in two stages: a smaller stand-in at once, and the
//! full pixels when something needs them, such as zooming in or an edit.
//! Placement, zoom and scrolling go by the full size from the start.

use std::sync::atomic::{AtomicU64, Ordering};

use prev_image::preview::{self, First};

use super::*;

/// The least long side of a stand-in: enough for a window on a plain screen.
const LEAST_SIDE: f32 = 1400.0;
/// The most, for a window over a whole high resolution screen.
const MOST_SIDE: f32 = 4096.0;

/// Tells one loading of a file from the next, so that pixels arriving late
/// never end up in a picture that was read again since.
pub(super) fn next_token() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A smaller picture to show in place of the full one.
#[derive(Debug, Clone)]
pub struct StandIn {
    handle: Handle,
    pixels: Bytes,
    width: u32,
    height: u32,
    /// How many times smaller it is. `None` for the JPEG stored in a RAW
    /// file, which the developed picture replaces as soon as it is ready.
    reduced_by: Option<u32>,
}

impl StandIn {
    fn new(preview: preview::Preview, format: ImageFormat) -> Self {
        let times = preview.width as f32 / preview.frame.width.max(1) as f32;
        let frame = preview.frame;
        let pixels = Bytes::from(frame.pixels);
        Self {
            handle: rgba_handle(frame.width, frame.height, pixels.clone()),
            pixels,
            width: frame.width,
            height: frame.height,
            reduced_by: (format == ImageFormat::Jpeg).then_some(times.round().max(1.0) as u32),
        }
    }

    #[cfg(test)]
    pub(super) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Whether it has all the pixels that a copy downscaled by `level` has.
    fn serves(&self, level: u32) -> bool {
        self.reduced_by.is_some_and(|by| by <= level)
    }
}

/// What came of reading more pixels of a file.
#[derive(Debug, Clone)]
pub enum Refined {
    Sharper(StandIn),
    Full(Box<LoadedImage>),
}

/// Reads a picture, or a stand-in with a long side of `target` pixels.
pub(super) fn load_first(path: &Path, source: Source, target: u32) -> Result<LoadedImage, String> {
    let Source::Raster(format) = source else {
        return load(path, source);
    };
    match preview::first(path, format, target).map_err(|error| error.describe())? {
        First::Whole(decoded) => Ok(loaded_frames(decoded)),
        First::Preview(preview) => {
            let (width, height) = (preview.width, preview.height);
            let thumbnail = thumbnail_of(&preview.frame, false);
            let stand_in = StandIn::new(preview, format);
            Ok(LoadedImage {
                width,
                height,
                frames: vec![(stand_in.handle.clone(), Duration::ZERO)],
                full: None,
                svg: None,
                thumbnail,
                stand_in: Some(stand_in),
            })
        }
    }
}

impl Shown {
    /// Whether the full pixels are still to be read.
    pub(super) fn awaits_full(&self) -> bool {
        self.image.full.is_none() && self.image.stand_in.is_some()
    }

    /// What to draw at `level` of a picture that came with a stand-in: never
    /// anything that is not on the GPU while something else is.
    pub(super) fn staged_handle(&self, level: u32) -> Option<&Handle> {
        let stand_in = self.image.stand_in.as_ref()?;
        if let Some(allocation) = self.levels.get(&level) {
            return Some(allocation.handle());
        }
        match &self.full_allocation {
            Some(full) if !stand_in.serves(level) => Some(full.handle()),
            _ => Some(&stand_in.handle),
        }
    }
}

impl ImageWindow {
    /// The long side a stand-in needs to fill the window.
    pub(super) fn stand_in_side(&self) -> u32 {
        let side = self.view.2.max(self.view.3) * self.device_scale;
        side.clamp(LEAST_SIDE, MOST_SIDE) as u32
    }

    /// Puts `message` off until the full pixels of the current picture are
    /// there, and has them read; `None` if they are there already.
    pub(super) fn wait_for_full(&mut self, message: Message) -> Option<Task<Message>> {
        let index = self.current;
        let shown = self.shown_mut(index).filter(|shown| shown.awaits_full())?;
        let slider = |message: &Message| matches!(message, Message::Edit(Edit::Color(_)));
        // Of a slider's many places only the last one counts.
        if slider(&message) && shown.when_full.last().is_some_and(slider) {
            shown.when_full.pop();
        }
        shown.when_full.push(message);
        Some(self.refine(index, 1))
    }

    /// Gets what showing a picture with a stand-in at `level` needs. `None`
    /// if a downscaled copy is to be made of the full pixels.
    pub(super) fn schedule_stages(&mut self, index: usize, level: u32) -> Option<Task<Message>> {
        let reading = self.reading_full > 0;
        let shown = self.shown_mut(index)?;
        let stand_in = shown.image.stand_in.as_ref()?;
        if shown.awaits_full() && stand_in.reduced_by.is_none() {
            // One at a time, when somebody leafs through a folder.
            return Some(if reading {
                Task::none()
            } else {
                self.refine(index, 1)
            });
        }
        if level == 1 {
            if shown.awaits_full() {
                return Some(self.refine(index, 1));
            }
            if shown.full_allocation.is_some() || shown.full_uploading {
                return Some(Task::none());
            }
            shown.full_uploading = true;
            let token = shown.token;
            let (handle, _) = shown.image.frames.first()?;
            return Some(allocate(handle.clone(), move |allocation| {
                Message::FullUploaded(index, token, allocation)
            }));
        }
        let serves = stand_in.serves(level);
        if stand_in.reduced_by == Some(level) || shown.levels.contains_key(&level) {
            // Nothing needs the full picture on the GPU any more.
            shown.full_allocation = None;
            return Some(Task::none());
        }
        if serves {
            if !shown.levels_pending.insert(level) {
                return Some(Task::none());
            }
            let stand_in = stand_in.clone();
            let times = level / stand_in.reduced_by.unwrap_or(1).max(1);
            return Some(Task::perform(
                spawn(move || downscale(&stand_in.pixels, stand_in.width, stand_in.height, times)),
                move |result| Message::LevelReady(index, level, result.ok().flatten()),
            ));
        }
        if shown.awaits_full() {
            return Some(self.refine(index, level));
        }
        None
    }

    /// Reads a stand-in sharp enough for `level`, or for 1 everything.
    fn refine(&mut self, index: usize, level: u32) -> Task<Message> {
        let Some(item) = self.items.get_mut(index) else {
            return Task::none();
        };
        let (Source::Raster(format), ItemState::Loaded(shown)) = (item.source, &mut item.state)
        else {
            return Task::none();
        };
        if shown.refining.is_some_and(|reading| reading <= level) {
            return Task::none();
        }
        shown.refining = Some(level);
        let token = shown.token;
        let path = item.path.clone();
        let target = shown.image.width.max(shown.image.height) / level;
        if level == 1 {
            self.reading_full += 1;
        }
        Task::perform(
            spawn(move || {
                if level > 1
                    && let First::Preview(preview) =
                        preview::first(&path, format, target).map_err(|error| error.describe())?
                {
                    return Ok(Refined::Sharper(StandIn::new(preview, format)));
                }
                load(&path, Source::Raster(format)).map(|image| Refined::Full(Box::new(image)))
            }),
            move |result| {
                let result = result.unwrap_or_else(|_| Err(crate::fl!("image-loading-stopped")));
                Message::Refined(index, token, level, result)
            },
        )
    }

    fn staged(&mut self, index: usize, token: u64) -> Option<&mut Shown> {
        self.shown_mut(index).filter(|shown| shown.token == token)
    }

    pub(super) fn refined(
        &mut self,
        index: usize,
        token: u64,
        level: u32,
        result: Result<Refined, String>,
    ) -> Task<Message> {
        if level == 1 {
            self.reading_full = self.reading_full.saturating_sub(1);
        }
        let Some(shown) = self.staged(index, token) else {
            // The picture was let go of; the current one may have waited.
            return self.schedule();
        };
        if shown.refining == Some(level) {
            shown.refining = None;
        }
        let image = match result {
            Ok(Refined::Full(image)) => image,
            Ok(Refined::Sharper(stand_in)) => return stand_in_task(index, token, stand_in),
            Err(error) => {
                self.items[index].state = ItemState::Failed(error);
                return Task::none();
            }
        };
        if !shown.awaits_full() {
            return Task::none();
        }
        let size = (image.width, image.height);
        let thumbnail = image.thumbnail.clone();
        let stand_in = shown.image.stand_in.take();
        shown.image = LoadedImage { stand_in, ..*image };
        let waiting = std::mem::take(&mut shown.when_full);
        self.items[index].size = Some(size);
        self.items[index].thumbnail = Some(thumbnail);
        let mut tasks = vec![self.schedule()];
        if index == self.current {
            tasks.extend(waiting.into_iter().map(|message| self.update(message)));
        }
        Task::batch(tasks)
    }

    /// Takes on a stand-in that is on the GPU, unless there is a better one.
    pub(super) fn stand_in_ready(
        &mut self,
        index: usize,
        token: u64,
        stand_in: StandIn,
        allocation: Option<Allocation>,
    ) -> Task<Message> {
        if let Some(shown) = self.staged(index, token)
            && let Some(current) = &shown.image.stand_in
            && current.width <= stand_in.width
        {
            if shown.awaits_full() {
                shown.image.frames = vec![(stand_in.handle.clone(), Duration::ZERO)];
            }
            shown.image.stand_in = Some(stand_in);
            shown.stand_in_allocation = allocation;
        }
        self.schedule()
    }

    pub(super) fn full_uploaded(
        &mut self,
        index: usize,
        token: u64,
        allocation: Option<Allocation>,
    ) -> Task<Message> {
        if let Some(shown) = self.staged(index, token) {
            shown.full_uploading = false;
            if shown.image.stand_in.is_none() {
                // Edited since.
                return Task::none();
            }
            if allocation.is_none() {
                // Without room for it on the GPU, draw it as it comes.
                shown.image.stand_in = None;
            }
            shown.full_allocation = allocation;
        }
        self.schedule()
    }
}

/// Uploads a stand-in and keeps it on the GPU, as something to show while
/// other sizes of the picture are on their way.
fn stand_in_task(index: usize, token: u64, stand_in: StandIn) -> Task<Message> {
    allocate(stand_in.handle.clone(), move |allocation| {
        Message::StandInReady(index, token, stand_in.clone(), allocation)
    })
}

/// The upload of a picture's first stand-in.
pub(super) fn upload(index: usize, shown: &Shown) -> Task<Message> {
    match &shown.image.stand_in {
        Some(stand_in) => stand_in_task(index, shown.token, stand_in.clone()),
        None => Task::none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prev_image::encode::encode_rgba;

    /// A photo large enough for a stand-in, and its pixels.
    fn window() -> (tempfile::TempDir, ImageWindow, Vec<u8>) {
        let (width, height) = (3600u32, 2400u32);
        let rgba: Vec<u8> = (0..width * height)
            .flat_map(|at| [(at % width / 16) as u8, (at / width / 10) as u8, 90, 255])
            .collect();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("photo.jpg");
        let bytes = encode_rgba(width, height, &rgba, SaveFormat::Jpeg { quality: 90 }).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let source = Source::Raster(ImageFormat::Jpeg);
        let (mut window, _) = ImageWindow::open(vec![(path.clone(), source)]);
        window.view = (0.0, 0.0, 900.0, 700.0);
        let first = load_first(&path, source, window.stand_in_side());
        let _ = window.update(Message::Loaded(0, first));
        let full = load(&path, source).unwrap().full.unwrap().to_vec();
        (folder, window, full)
    }

    fn deliver_full(window: &mut ImageWindow) {
        let item = &window.items[0];
        let image = load(&item.path, item.source).unwrap();
        let token = window.shown().unwrap().token;
        let _ = window.update(Message::Refined(
            0,
            token,
            1,
            Ok(Refined::Full(Box::new(image))),
        ));
    }

    #[test]
    fn a_large_photo_opens_small_at_its_true_size() {
        let (_folder, mut window, _) = window();
        let shown = window.shown().unwrap();
        assert!(shown.awaits_full() && shown.is_editable());
        assert_eq!(window.items[0].size, Some((3600, 2400)));
        assert_eq!(shown.image.stand_in.as_ref().unwrap().width, 1800);
        assert_eq!(shown.refining, None, "enough for the window");
        let placement = window.placement().unwrap();

        // At actual size every pixel counts. Nothing moves when they come.
        let _ = window.update(Message::ActualSize);
        assert_eq!(window.shown().unwrap().refining, Some(1));
        let zoomed = window.placement().unwrap();
        deliver_full(&mut window);
        let shown = window.shown().unwrap();
        assert!(!shown.awaits_full() && shown.full_uploading);
        let after = window.placement().unwrap();
        assert_eq!((after.image, after.zoom), (zoomed.image, zoomed.zoom));
        let _ = window.update(Message::FitToWindow);
        assert_eq!(window.placement().unwrap().image, placement.image);
        // The stand-in shows until the full picture is on the GPU.
        let handle = &window
            .shown()
            .unwrap()
            .image
            .stand_in
            .as_ref()
            .unwrap()
            .handle;
        assert_eq!(window.display_handle().unwrap().id(), handle.id());
    }

    #[test]
    fn edits_wait_for_the_full_pixels() {
        let (_folder, mut window, full) = window();
        let _ = window.update(Message::Edit(Edit::RotateRight));
        assert!(window.shown().unwrap().editor.is_none());
        for exposure in [0.1, 0.2] {
            let color = ColorAdjust {
                exposure,
                ..ColorAdjust::default()
            };
            let _ = window.update(Message::Edit(Edit::Color(color)));
        }
        assert_eq!(window.shown().unwrap().when_full.len(), 2);
        deliver_full(&mut window);
        let shown = window.shown().unwrap();
        let editor = shown.editor.as_ref().unwrap();
        assert_eq!(editor.output_size(), (2400, 3600));
        assert!((editor.stack.current_color().exposure - 0.2).abs() < 1e-6);
        assert!(shown.when_full.is_empty());
        assert_eq!(shown.current_frame().unwrap().pixels, full);
    }

    #[test]
    fn late_pixels_of_an_earlier_reading_are_dropped() {
        let (_folder, mut window, _) = window();
        let _ = window.update(Message::ActualSize);
        let token = window.shown().unwrap().token;
        let _ = window.update(Message::Refined(0, token + 1000, 1, Err("late".into())));
        assert!(window.shown().unwrap().awaits_full());
    }
}
