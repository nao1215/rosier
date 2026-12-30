//! How many decodes run at once, by the memory they take.

/// Caps the memory of the non-JPEG images decoding at once.
///
/// PNGs cannot be decoded at reduced size, and a burst of 32 full-size 8K PNGs
/// took 7 GB of RAM. Each decode enters with what its pixels take, so many
/// small pictures decode together and big ones wait for room. One bigger than
/// the whole budget still goes, alone.
///
/// They go in the order they came, so small ones do not keep passing a big one
/// that waits. What the viewer shows goes before the thumbnails that wait.
pub struct Gate {
    state: std::sync::Mutex<GateState>,
    free: std::sync::Condvar,
    budget: u64,
}

struct GateState {
    /// What the decodes inside hold.
    busy: u64,
    /// The line the viewer's decodes wait in, and the thumbnails'.
    lines: [Line; 2],
}

/// The ticket of the next to come, and of the next to go in.
pub struct Line {
    next: u64,
    serving: u64,
}

/// Which line a decode waits in at a `Gate`.
#[derive(Clone, Copy)]
pub enum Turn {
    /// The viewer's, which someone is waiting to see.
    First,
    Thumbnail,
}

pub(crate) static HEAVY: Gate = Gate::new(HEAVY_BUDGET);

#[cfg(any(test, feature = "testing"))]
thread_local! {
    static ENTERED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The gate for mpv's grabs for thumbnails (video frames, and the HEIC, AVIF
/// and PFM pictures it decodes). Each costs one, and as many go at once as the
/// decoder helpers set aside for thumbnails.
pub static MPV: std::sync::LazyLock<Gate> =
    std::sync::LazyLock::new(|| Gate::new(crate::mpv::thumbnail_helpers() as u64));

/// About the bytes four full-size 8K decodes hold.
pub const HEAVY_BUDGET: u64 = 1536 << 20;

/// How many decodes fit at once when their size is not known up front (a
/// Photoshop file, an animation, a header this does not read). Each takes this
/// share of `HEAVY_BUDGET`.
pub const HEAVY_SLOTS: u64 = 4;

pub struct Slot(&'static Gate, u64);

/// What decoding `data` at full size holds in memory, for the gate.
///
/// That is its pixels in the three buffers a decode keeps (the decoder's, RGBA
/// and BGRA), from the size its header gives.
pub fn decode_cost(data: &[u8]) -> u64 {
    // JPEG 2000 is read here from the bytes rosier already holds. Through
    // the image crate, hayro's hook would copy the whole file first.
    if data.starts_with(b"\x00\x00\x00\x0CjP  ") || data.starts_with(&[0xFF, 0x4F, 0xFF, 0x51]) {
        let settings = hayro_jpeg2000::DecodeSettings::default();
        return hayro_jpeg2000::Image::new(data, &settings)
            .map_or(HEAVY_BUDGET / HEAVY_SLOTS, |i| u64::from(i.width()) * u64::from(i.height()) * 4 * 3);
    }
    let Ok(reader) = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format() else {
        return HEAVY_BUDGET / HEAVY_SLOTS;
    };
    // OpenEXR and Radiance HDR decode to 32-bit floats, four times the
    // bytes, and are converted to RGBA floats before 8 bits.
    let per_pixel = match reader.format() {
        Some(image::ImageFormat::OpenExr | image::ImageFormat::Hdr) => 16 * 2 + 4 * 2,
        _ => 4 * 3,
    };
    reader.into_dimensions().map_or(HEAVY_BUDGET / HEAVY_SLOTS, |(w, h)| u64::from(w) * u64::from(h) * per_pixel)
}

impl Gate {
    pub const fn new(budget: u64) -> Self {
        const EMPTY: Line = Line { next: 0, serving: 0 };
        let state = GateState { busy: 0, lines: [EMPTY; 2] };
        Gate { state: std::sync::Mutex::new(state), free: std::sync::Condvar::new(), budget }
    }

    /// How many decodes this thread took through a gate, for the tests.
    #[cfg(any(test, feature = "testing"))]
    pub fn entered_here() -> u64 {
        ENTERED.get()
    }

    /// How many have come to the gate, for the tests.
    #[cfg(any(test, feature = "testing"))]
    pub fn tickets(&self) -> u64 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).lines.iter().map(|l| l.next).sum()
    }

    /// Waits for the decodes that came before, then until `cost` bytes fit
    /// beside the decodes running, or until none run.
    pub fn enter(&'static self, cost: u64) -> Slot {
        self.enter_as(Turn::Thumbnail, cost)
    }

    /// `enter`, in the line of `turn`.
    ///
    /// Not for a thread of rayon. While it waits for its own work it takes up another picture,
    /// which would then wait here for the room that the first one holds.
    pub fn enter_as(&'static self, turn: Turn, cost: u64) -> Slot {
        let cost = cost.clamp(1, self.budget);
        #[cfg(any(test, feature = "testing"))]
        assert!(rayon::current_thread_index().is_none(), "a thread of rayon comes to the gate");
        #[cfg(any(test, feature = "testing"))]
        ENTERED.set(ENTERED.get() + 1);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let line = turn as usize;
        let ticket = st.lines[line].next;
        st.lines[line].next += 1;
        // Those in the lines before this one go first.
        while st.lines[..line].iter().any(|l| l.serving != l.next)
            || st.lines[line].serving != ticket
            || (st.busy > 0 && st.busy + cost > self.budget)
        {
            st = self.free.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        st.busy += cost;
        st.lines[line].serving += 1;
        // The next in line may fit beside this one.
        self.free.notify_all();
        Slot(self, cost)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut st = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        st.busy -= self.1;
        self.0.free.notify_all();
    }
}
