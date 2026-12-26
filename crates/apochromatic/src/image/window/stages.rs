//! Large photos arrive in two stages: a smaller stand-in at once, and the
//! full pixels when something needs them, such as zooming in or an edit.
//! Of a RAW file the camera's own JPEG is the picture as long as it has the
//! pixels; looking at it never changes its colors by itself.
//! Placement, zoom and scrolling go by the full size from the start.

use std::sync::atomic::{AtomicU64, Ordering};

use apochromatic_image::preview::{self, First};

use super::*;

/// The least long side of a stand-in: enough for a window on a plain screen.
const LEAST_SIDE: f32 = 1400.0;
/// The most, for a window over a whole high resolution screen.
const MOST_SIDE: f32 = 4096.0;

/// What `refine` reads when everything is needed. The other values are the
/// levels of the view.
const EVERYTHING: u32 = 0;
/// A camera's JPEG may be this much smaller than the developed picture, which
/// often has a few more pixels along the edges, and still count as whole.
const CAMERA_SLACK: f32 = 1.015;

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
    /// How many times smaller it is, rounded for a camera's JPEG.
    reduced_by: u32,
    /// Whether it is the JPEG a camera stored in a RAW file, whose colors
    /// differ from those of the developed picture.
    camera: bool,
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
            reduced_by: times.round().max(1.0) as u32,
            camera: format == ImageFormat::Raw,
        }
    }

    #[cfg(test)]
    pub(super) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Whether it has the pixels for a view at `level`, whose long side is
    /// `needed`: as many as a copy downscaled by `level`, or from a camera as
    /// many as show.
    fn serves(&self, level: u32, needed: f32) -> bool {
        if self.camera {
            // A little more slack than in reading, so that rounding never
            // has the same JPEG read again.
            self.width.max(self.height) as f32 * (CAMERA_SLACK + 0.005) >= needed
        } else {
            self.reduced_by <= level
        }
    }
}

/// What came of reading more pixels of a file.
#[derive(Debug, Clone)]
pub enum Refined {
    Sharper(StandIn),
    Full(Box<LoadedImage>),
}

/// Something that needs the full pixels.
pub(super) enum Awaited {
    Edit(Edit),
    Export(PendingExport),
    Print,
    Markup,
}

/// Something to do once the full pixels are there, with the choices of the
/// moment the user asked for it.
pub(super) struct Waiting {
    awaited: Awaited,
    selection: Option<Selection>,
    size_input: (String, String),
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

/// Reads more pixels of a picture whose long side is `long`: for `level` a
/// sharper stand-in where there is one, else all of them.
fn read_more(
    path: &Path,
    format: ImageFormat,
    level: u32,
    long: u32,
    needed: f32,
) -> Result<Refined, String> {
    let sharper = if level == EVERYTHING {
        None
    } else if format == ImageFormat::Raw {
        let slack = |pixels: f32| (pixels / CAMERA_SLACK) as u32;
        let target = slack(long as f32 / level as f32);
        preview::camera(path, target, slack(needed)).map_err(|error| error.describe())?
    } else {
        match preview::first(path, format, long / level).map_err(|error| error.describe())? {
            First::Preview(preview) => Some(preview),
            First::Whole(decoded) => return Ok(Refined::Full(Box::new(loaded_frames(decoded)))),
        }
    };
    match sharper {
        Some(preview) => Ok(Refined::Sharper(StandIn::new(preview, format))),
        None => load(path, Source::Raster(format)).map(|image| Refined::Full(Box::new(image))),
    }
}

impl Shown {
    /// Whether the full pixels are still to be read.
    pub(super) fn awaits_full(&self) -> bool {
        self.image.full.is_none() && self.image.stand_in.is_some()
    }

    /// Whether something will be done once the full pixels are there.
    pub(super) fn waits_for_full(&self) -> bool {
        !self.when_full.is_empty()
    }

    /// What to draw at `level` of a picture that came with a stand-in: never
    /// anything that is not on the GPU while something else is.
    pub(super) fn staged_handle(&self, level: u32) -> Option<&Handle> {
        let stand_in = self.image.stand_in.as_ref()?;
        if let Some(allocation) = self.levels.get(&level) {
            return Some(allocation.handle());
        }
        match &self.full_allocation {
            Some(full) if stand_in.camera || stand_in.reduced_by > level => Some(full.handle()),
            // Never back to the camera's colors once a copy of the developed
            // picture is there.
            _ if stand_in.camera && self.image.full.is_some() => Some(
                nearest_level(self.levels.keys().copied(), level)
                    .and_then(|nearest| self.levels.get(&nearest))
                    .map_or(&stand_in.handle, Allocation::handle),
            ),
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

    /// Puts something off until the full pixels of the current picture are
    /// there, and has them read; `None` if they are there already. If they
    /// cannot be read, it is not done and the user is told why.
    pub(super) fn wait_for_full(&mut self, awaited: Awaited) -> Option<Task<Message>> {
        let index = self.current;
        let (selection, size_input) = (self.selection, self.size_input.clone());
        let shown = self.shown_mut(index).filter(|shown| shown.awaits_full())?;
        if let Some(error) = shown.full_failed.clone() {
            self.notice = Some(error);
            return Some(Task::none());
        }
        let slider = |awaited: &Awaited| matches!(awaited, Awaited::Edit(Edit::Color(_)));
        // Of a slider's many places only the last one counts.
        if slider(&awaited)
            && shown
                .when_full
                .last()
                .is_some_and(|last| slider(&last.awaited))
        {
            shown.when_full.pop();
        }
        shown.when_full.push(Waiting {
            awaited,
            selection,
            size_input,
        });
        Some(self.refine(index, EVERYTHING, 0.0))
    }

    /// Which picture of a RAW file is on screen, for the inspector.
    pub(super) fn raw_origin(&self) -> Option<String> {
        if self.items[self.current].source != Source::Raster(ImageFormat::Raw) {
            return None;
        }
        Some(if self.shown()?.awaits_full() {
            crate::fl!("image-raw-camera")
        } else {
            crate::fl!("image-raw-developed")
        })
    }

    /// Does what waited for the pixels of a picture. It belongs to that
    /// picture even if the user looks at another one by now, so an edit is
    /// made and saved as if they had come at once.
    fn run_waiting(&mut self, index: usize, waiting: Vec<Waiting>) -> Task<Message> {
        if waiting.is_empty() {
            return Task::none();
        }
        let elsewhere = (index != self.current).then(|| {
            (
                std::mem::replace(&mut self.current, index),
                self.color,
                self.selection,
                self.selecting,
                self.size_input.clone(),
            )
        });
        let mut tasks = Vec::new();
        for waiting in waiting {
            tasks.push(match waiting.awaited {
                Awaited::Edit(edit) => {
                    match edit {
                        Edit::Crop => self.selection = waiting.selection,
                        Edit::ApplySize => self.size_input = waiting.size_input,
                        _ => {}
                    }
                    self.edit(edit)
                }
                Awaited::Export(pending) => self.run_export(pending),
                Awaited::Print => self.print(),
                Awaited::Markup => self.toggle_markup(),
            });
        }
        if let Some((current, color, selection, selecting, size_input)) = elsewhere {
            self.current = current;
            self.color = color;
            self.selection = selection;
            self.selecting = selecting;
            self.size_input = size_input;
        }
        Task::batch(tasks)
    }

    /// Gets what showing a picture with a stand-in at `level` needs, where
    /// it is `displayed` pixels wide. `None` if a downscaled copy is to be
    /// made of the full pixels.
    pub(super) fn schedule_stages(
        &mut self,
        index: usize,
        level: u32,
        displayed: f32,
    ) -> Option<Task<Message>> {
        let reading = self.reading > 0;
        let shown = self.shown_mut(index)?;
        let stand_in = shown.image.stand_in.as_ref()?;
        let (width, height) = (shown.image.width as f32, shown.image.height as f32);
        let needed = displayed.min(width / level as f32) * (width.max(height) / width.max(1.0));
        let serves = stand_in.serves(level, needed);
        if shown.awaits_full()
            && let Some(error) = &shown.full_failed
            && !serves
        {
            // The stand-in is all there is. Say so once, when it lacks
            // pixels that the view could show.
            if stand_in.width < shown.image.width / level && !shown.failure_told {
                let error = error.clone();
                shown.failure_told = true;
                self.notice = Some(error);
            }
            return Some(Task::none());
        }
        if shown.awaits_full() && stand_in.camera && !serves {
            // One at a time, when somebody leafs through a folder.
            return Some(if reading {
                Task::none()
            } else {
                self.refine(index, level, needed)
            });
        }
        let developed = stand_in.camera && !shown.awaits_full();
        if level == 1 && (!stand_in.camera || developed) {
            if shown.awaits_full() {
                return Some(self.refine(index, EVERYTHING, 0.0));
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
        let times = level / stand_in.reduced_by;
        let as_is = serves && !developed && times < 2;
        if as_is || shown.levels.contains_key(&level) {
            // Nothing needs the full picture on the GPU any more.
            shown.full_allocation = None;
            return Some(Task::none());
        }
        if serves && !developed {
            if !shown.levels_pending.insert(level) {
                return Some(Task::none());
            }
            let stand_in = stand_in.clone();
            let token = shown.token;
            return Some(Task::perform(
                spawn(move || downscale(&stand_in.pixels, stand_in.width, stand_in.height, times)),
                move |result| Message::LevelReady(index, token, level, result.ok().flatten()),
            ));
        }
        if shown.awaits_full() {
            return Some(self.refine(index, level, needed));
        }
        None
    }

    /// Reads a stand-in sharp enough for `level`, where the long side has
    /// `needed` pixels on screen, or the full pixels.
    fn refine(&mut self, index: usize, level: u32, needed: f32) -> Task<Message> {
        let Some(item) = self.items.get_mut(index) else {
            return Task::none();
        };
        let (Source::Raster(format), ItemState::Loaded(shown)) = (item.source, &mut item.state)
        else {
            return Task::none();
        };
        if shown.full_failed.is_some() || shown.refining.is_some_and(|reading| reading <= level) {
            return Task::none();
        }
        shown.refining = Some(level);
        let token = shown.token;
        let path = item.path.clone();
        let long = shown.image.width.max(shown.image.height);
        self.reading += 1;
        #[cfg(test)]
        {
            self.reads += 1;
        }
        Task::perform(
            spawn(move || read_more(&path, format, level, long, needed)),
            move |result| {
                let result = result.unwrap_or_else(|_| Err(crate::fl!("image-loading-stopped")));
                Message::Refined(index, token, level, result)
            },
        )
    }

    pub(super) fn staged(&mut self, index: usize, token: u64) -> Option<&mut Shown> {
        self.shown_mut(index).filter(|shown| shown.token == token)
    }

    pub(super) fn refined(
        &mut self,
        index: usize,
        token: u64,
        level: u32,
        result: Result<Refined, String>,
    ) -> Task<Message> {
        self.reading = self.reading.saturating_sub(1);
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
                // The stand-in stays, and nobody asks again.
                let waited = !std::mem::take(&mut shown.when_full).is_empty();
                shown.full_failed = Some(error.clone());
                self.items[index].on_open = None;
                if waited {
                    self.notice = Some(error);
                }
                return self.schedule();
            }
        };
        if !shown.awaits_full() {
            return Task::none();
        }
        let size = (image.width, image.height);
        let thumbnail = image.thumbnail.clone();
        let stand_in = shown.image.stand_in.take();
        shown.image = LoadedImage { stand_in, ..*image };
        if shown.image.stand_in.as_ref().is_some_and(|it| it.camera) {
            // From here on the developed picture shows, at every size.
            // Whatever is still being made of the camera's comes too late.
            shown.levels.clear();
            shown.levels_pending.clear();
            shown.token = next_token();
            shown.refining = None;
        }
        let waiting = std::mem::take(&mut shown.when_full);
        self.items[index].size = Some(size);
        self.items[index].thumbnail = Some(thumbnail);
        Task::batch([self.schedule(), self.run_waiting(index, waiting)])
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

/// Which of the sizes at hand to draw for `level`: the closest one, and of
/// two as close the sharper one.
fn nearest_level(at_hand: impl Iterator<Item = u32>, level: u32) -> Option<u32> {
    at_hand.min_by_key(|have| (have.ilog2().abs_diff(level.ilog2()), *have))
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
    use apochromatic_image::encode::encode_rgba;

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
        assert_eq!(window.shown().unwrap().refining, Some(EVERYTHING));
        let zoomed = window.placement().unwrap();
        read_full(&mut window, 0);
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
        read_full(&mut window, 0);
        let shown = window.shown().unwrap();
        let editor = shown.editor.as_ref().unwrap();
        assert_eq!(editor.output_size(), (2400, 3600));
        assert!((editor.stack.current_color().exposure - 0.2).abs() < 1e-6);
        assert!(shown.when_full.is_empty());
        assert_eq!(shown.current_frame().unwrap().pixels, full);
    }

    /// Reads the full pixels of an item as the window would.
    fn read_full(window: &mut ImageWindow, index: usize) {
        let item = &window.items[index];
        let ItemState::Loaded(shown) = &item.state else {
            panic!("the picture shows");
        };
        let token = shown.token;
        let result = load(&item.path, item.source).map(|image| Refined::Full(Box::new(image)));
        let _ = window.update(Message::Refined(index, token, EVERYTHING, result));
    }

    #[test]
    fn the_stand_in_stays_when_the_full_pixels_cannot_be_read() {
        let (folder, mut window, _) = window();
        // The file is cut short after its stand-in was read.
        let path = folder.path().join("photo.jpg");
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..200]).unwrap();
        let _ = window.update(Message::Edit(Edit::RotateRight));
        read_full(&mut window, 0);
        let shown = window.shown().expect("still shown");
        assert!(shown.awaits_full() && shown.when_full.is_empty());
        assert!(shown.editor.is_none() && window.display_handle().is_some());
        assert!(window.notice.take().is_some(), "the edit was refused");

        // Zooming in says so once, and never reads again.
        let _ = window.update(Message::ActualSize);
        assert!(window.notice.take().is_some());
        let _ = window.update(Message::ZoomIn);
        assert!(window.notice.is_none());
        for needs in [Message::Edit(Edit::FlipVertical), Message::Print] {
            let _ = window.update(needs);
            assert!(window.notice.take().is_some());
        }
        let shown = window.shown().unwrap();
        assert!(shown.refining.is_none() && shown.when_full.is_empty());
        assert_eq!(window.reading, 0);
        let _ = window.update(Message::FitToWindow);
        assert!(window.notice.is_none(), "enough for the window");
    }

    #[test]
    fn the_closest_size_stands_in_for_another() {
        assert_eq!(nearest_level([].into_iter(), 1), None);
        assert_eq!(nearest_level([8, 4].into_iter(), 1), Some(4));
        assert_eq!(nearest_level([8, 2].into_iter(), 4), Some(2));
    }

    /// An uncompressed DNG file of 3000 by 2000 pixels with camera JPEGs of
    /// the given widths.
    fn dng(jpegs: &[u32]) -> Vec<u8> {
        type Entry = (u16, u16, u32, u32);
        const SHORT: u16 = 3;
        const LONG: u16 = 4;
        fn directory(file: &mut Vec<u8>, entries: &[Entry]) -> u32 {
            file.resize(file.len().next_multiple_of(2), 0);
            let at = file.len() as u32;
            file.extend((entries.len() as u16).to_le_bytes());
            for (tag, kind, count, value) in entries {
                file.extend(tag.to_le_bytes());
                file.extend(kind.to_le_bytes());
                file.extend(count.to_le_bytes());
                file.extend(value.to_le_bytes());
            }
            file.extend([0; 4]);
            at
        }
        let (width, height) = (3000u32, 2000u32);
        let mut file = b"II*\0\0\0\0\0".to_vec();
        let mut previews = Vec::new();
        for &wide in jpegs {
            let high = wide * 2 / 3;
            let rgba: Vec<u8> = (0..wide * high)
                .flat_map(|at| [40 + (at % wide * 200 / wide) as u8, 90, 60, 255])
                .collect();
            let jpeg = encode_rgba(wide, high, &rgba, SaveFormat::Jpeg { quality: 90 }).unwrap();
            let start = file.len() as u32;
            file.extend(&jpeg);
            previews.push(directory(
                &mut file,
                &[
                    (0xfe, LONG, 1, 1),
                    (0x100, LONG, 1, wide),
                    (0x101, LONG, 1, high),
                    (0x103, SHORT, 1, 7),
                    (0x111, LONG, 1, start),
                    (0x117, LONG, 1, jpeg.len() as u32),
                ],
            ));
        }
        file.resize(file.len().next_multiple_of(2), 0);
        let sensor = file.len() as u32;
        file.extend(
            (0..width * height).flat_map(|at| (2000 + (at % width * 12) as u16).to_le_bytes()),
        );
        let matrix = file.len() as u32;
        for value in [1, 0, 0, 0, 1, 0, 0, 0, 1i32] {
            file.extend(value.to_le_bytes());
            file.extend(1i32.to_le_bytes());
        }
        let list = file.len() as u32;
        file.extend(previews.iter().flat_map(|at| at.to_le_bytes()));
        // One value fits into the entry itself, more are pointed to.
        let previews = match previews[..] {
            [only] => (0x14a, LONG, 1, only),
            _ => (0x14a, LONG, previews.len() as u32, list),
        };
        let first = directory(
            &mut file,
            &[
                (0xfe, LONG, 1, 0),
                (0x100, LONG, 1, width),
                (0x101, LONG, 1, height),
                (0x102, SHORT, 1, 16),
                (0x103, SHORT, 1, 1),
                (0x106, SHORT, 1, 32803),
                (0x111, LONG, 1, sensor),
                (0x115, SHORT, 1, 1),
                (0x116, LONG, 1, height),
                (0x117, LONG, 1, width * height * 2),
                previews,
                (0x828d, SHORT, 2, 2 | 2 << 16),
                (0x828e, 1, 4, u32::from_le_bytes([0, 1, 1, 2])),
                (0xc612, 1, 4, u32::from_le_bytes([1, 4, 0, 0])),
                (0xc621, 10, 9, matrix),
            ],
        );
        file[4..8].copy_from_slice(&first.to_le_bytes());
        file
    }

    /// A window that has just opened a RAW file with these camera JPEGs.
    fn raw_window(jpegs: &[u32]) -> (tempfile::TempDir, ImageWindow) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("photo.dng");
        std::fs::write(&path, dng(jpegs)).unwrap();
        let source = Source::Raster(ImageFormat::Raw);
        let (mut window, _) = ImageWindow::open(vec![(path.clone(), source)]);
        window.view = (0.0, 0.0, 900.0, 700.0);
        let first = load_first(&path, source, window.stand_in_side());
        let _ = window.update(Message::Loaded(0, first));
        // As the runtime does once the stand-in is on the GPU.
        let _ = window.schedule();
        (folder, window)
    }

    /// Does the reading the window asked for, for a view that needs `needed`
    /// pixels, and says whether that developed the RAW data.
    fn read_asked(window: &mut ImageWindow, needed: f32) -> bool {
        let shown = window.shown().unwrap();
        let (token, level) = (shown.token, shown.refining.expect("asked for more"));
        let path = window.items[0].path.clone();
        match read_more(&path, ImageFormat::Raw, level, 3000, needed).unwrap() {
            Refined::Sharper(sharper) => {
                let result = Ok(Refined::Sharper(sharper.clone()));
                let _ = window.update(Message::Refined(0, token, level, result));
                let _ = window.update(Message::StandInReady(0, token, sharper, None));
                false
            }
            full => {
                let _ = window.update(Message::Refined(0, token, level, Ok(full)));
                true
            }
        }
    }

    #[test]
    fn looking_at_a_raw_never_develops_it_if_the_camera_stored_enough() {
        let (_folder, mut window) = raw_window(&[600, 3000]);
        let shown = window.shown().unwrap();
        assert_eq!(shown.image.stand_in.as_ref().unwrap().size(), (1500, 1000));
        assert_eq!((window.reads, shown.refining), (0, None));
        let camera = window.raw_origin();

        // At actual size the larger JPEG is read, and nothing after it.
        let _ = window.update(Message::ActualSize);
        assert!(!read_asked(&mut window, 3000.0));
        let shown = window.shown().unwrap();
        assert_eq!(shown.image.stand_in.as_ref().unwrap().size(), (3000, 2000));
        for look in [Message::ZoomIn, Message::FitToWindow, Message::ActualSize] {
            let _ = window.update(look);
        }
        let shown = window.shown().unwrap();
        assert!(shown.awaits_full() && shown.refining.is_none());
        assert_eq!((window.reads, window.raw_origin()), (1, camera.clone()));

        // An edit develops first, and the development stays.
        let _ = window.update(Message::Edit(Edit::RotateRight));
        assert_eq!(window.reads, 2);
        assert!(read_asked(&mut window, 0.0));
        let shown = window.shown().unwrap();
        assert!(shown.editor.is_some() && !shown.awaits_full());
        assert_ne!(window.raw_origin(), camera);
    }

    #[test]
    fn a_raw_with_a_small_camera_jpeg_is_developed_for_the_view() {
        let (_folder, mut window) = raw_window(&[750]);
        assert_eq!(window.reads, 1);
        let token = window.shown().unwrap().token;
        assert!(read_asked(&mut window, 860.0));
        let shown = window.shown().unwrap();
        assert!(!shown.awaits_full() && shown.token != token);
        // The camera's colors do not come back, whatever the zoom.
        let _ = window.update(Message::ActualSize);
        let _ = window.update(Message::FitToWindow);
        assert_eq!(window.reads, 1);
        assert!(!window.shown().unwrap().awaits_full());
    }

    #[test]
    fn a_raw_that_cannot_be_developed_keeps_the_cameras_picture() {
        let (_folder, mut window) = raw_window(&[750]);
        let shown = window.shown().unwrap();
        let (token, level) = (shown.token, shown.refining.unwrap());
        let cut = Err("cut short".to_string());
        let _ = window.update(Message::Refined(0, token, level, cut));
        assert!(window.display_handle().is_some());
        assert_eq!(window.notice.take().as_deref(), Some("cut short"));
        let _ = window.schedule();
        assert_eq!((window.reads, window.notice.is_none()), (1, true));
        let _ = window.update(Message::Print);
        assert_eq!(window.notice.as_deref(), Some("cut short"));
    }

    #[test]
    fn an_edit_is_made_even_if_the_user_has_moved_on() {
        let (folder, _, _) = window();
        let path = folder.path().join("photo.jpg");
        let source = Source::Raster(ImageFormat::Jpeg);
        let files = vec![(path.clone(), source); 4];
        let (mut window, _) = ImageWindow::open(files);
        let first = load_first(&path, source, 1400);
        let _ = window.update(Message::Loaded(0, first));
        window.selection = Some((0.0, 0.0, 1800.0, 1200.0));
        let _ = window.update(Message::Edit(Edit::Crop));
        // Far enough away that a picture without edits is let go of.
        let _ = window.update(Message::Select(3));
        window.color.exposure = 0.3;
        read_full(&mut window, 0);
        let ItemState::Loaded(shown) = &window.items[0].state else {
            panic!("kept for its edit");
        };
        let editor = shown.editor.as_ref().expect("edited");
        assert_eq!(editor.output_size(), (1800, 1200));
        assert_eq!(window.current, 3);
        assert_eq!(window.color.exposure, 0.3);
    }

    #[test]
    fn late_pixels_of_an_earlier_reading_are_dropped() {
        let (_folder, mut window, _) = window();
        let _ = window.update(Message::ActualSize);
        let token = window.shown().unwrap().token;
        let _ = window.update(Message::Refined(
            0,
            token + 1000,
            EVERYTHING,
            Err("late".into()),
        ));
        assert!(window.shown().unwrap().awaits_full());
    }
}
