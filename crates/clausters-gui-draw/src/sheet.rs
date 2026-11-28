//! **A sheet packed by shelves**: the texels a texture is uploaded from, and
//! where the next box of them goes. What the glyph cache (`font::atlas`) and
//! the picture cache (`image`) both are underneath, each with its own width,
//! first height and bytes per texel.
//!
//! A box goes on the current shelf, left to right; one that does not fit
//! opens the next shelf below. The sheet starts with a few rows and doubles
//! them as it fills, so a sheet holding little keeps little; once it is full
//! at its largest it is **emptied and packed again**, which its epoch says,
//! and whoever names boxes in it lets go of every one it named.
//!
//! Each cache reads as its sheet (`Deref`), so the counters and the texels
//! a window copies from are read the same way from either.

/// A texel of empty margin around each box, so a filtered sample at a
/// quad's edge never reaches a neighbour.
pub(crate) const PAD: u32 = 1;

/// The texels and the packing state over them.
#[derive(Clone, Debug)]
pub struct Sheet {
    /// The width in texels, and the most rows it grows to.
    side: u32,
    /// The rows it starts with.
    first_rows: u32,
    /// Bytes per texel.
    texel: u32,
    pixels: Vec<u8>,
    rows: u32,
    /// The pen on the current shelf, its top and its height.
    pen_x: u32,
    shelf_y: u32,
    shelf_h: u32,
    version: u64,
    epoch: u64,
}

impl Sheet {
    /// An empty sheet `side` texels wide (and at most as high), starting at
    /// `first_rows` rows, of `texel` bytes each.
    pub(crate) fn new(side: u32, first_rows: u32, texel: u32) -> Self {
        Self {
            side,
            first_rows,
            texel,
            pixels: Vec::new(),
            rows: 0,
            pen_x: PAD,
            shelf_y: PAD,
            shelf_h: 0,
            version: 0,
            epoch: 0,
        }
    }

    /// **Reserves a `w` x `h` box** on the current shelf, opening the next
    /// one when it does not fit -- and, where that runs past the sheet,
    /// growing the sheet by doubling its rows, or once it is at its largest,
    /// emptying it ([`Self::reset`]). `None` for a box larger than the whole
    /// sheet.
    pub(crate) fn fit(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w + 2 * PAD > self.side || h + 2 * PAD > self.side {
            return None;
        }
        if self.pen_x + w + PAD > self.side {
            self.pen_x = PAD;
            self.shelf_y += self.shelf_h + PAD;
            self.shelf_h = 0;
        }
        if self.shelf_y + h + PAD > self.side {
            self.reset();
        }
        // Rows for this box: what the sheet has, doubled until it fits. The
        // texels already written stay where they are, so nothing drawn from
        // them moves.
        let needed = self.shelf_y + h + PAD;
        if needed > self.rows {
            let mut rows = self.rows.max(self.first_rows);
            while rows < needed {
                rows *= 2;
            }
            self.rows = rows.min(self.side);
            self.pixels
                .resize((self.side * self.texel * self.rows) as usize, 0);
        }
        let at = (self.pen_x, self.shelf_y);
        self.pen_x += w + PAD;
        self.shelf_h = self.shelf_h.max(h);
        Some(at)
    }

    /// **Writes a box's texels** at `at`, `w` wide and `h` high, rows top to
    /// bottom from `texels`, and bumps the version.
    pub(crate) fn write(&mut self, (x, y): (u32, u32), w: u32, h: u32, texels: &[u8]) {
        let row = (self.side * self.texel) as usize;
        let len = (w * self.texel) as usize;
        for r in 0..h {
            let src = r as usize * len;
            let dst = (y + r) as usize * row + (x * self.texel) as usize;
            self.pixels[dst..dst + len].copy_from_slice(&texels[src..src + len]);
        }
        self.version += 1;
    }

    /// Empties the sheet, bumping the version and the epoch: every box
    /// named before it names texels that will hold something else.
    pub(crate) fn reset(&mut self) {
        self.pixels.clear();
        self.rows = 0;
        self.pen_x = PAD;
        self.shelf_y = PAD;
        self.shelf_h = 0;
        self.version += 1;
        self.epoch += 1;
    }

    /// Bumped whenever the texels change: a painter compares it with the
    /// version its own texture holds and uploads again only then.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Bumped whenever the sheet was emptied and packed again. Every box
    /// named before it names texels that now hold something else, so a
    /// picture kept from an earlier epoch is drawn again rather than shown.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The texels, `side` times `texel` bytes a row.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// How many rows the sheet has: none before the first box, then a power
    /// of two that doubles as it fills.
    pub fn rows(&self) -> u32 {
        self.rows
    }

    /// The top of the shelf being filled: every row above it is finished, so
    /// a copy of the sheet that has those rows needs only the ones from here.
    pub fn shelf_top(&self) -> u32 {
        self.shelf_y
    }

    /// One past the last row that holds a box.
    pub fn used_rows(&self) -> u32 {
        (self.shelf_y + self.shelf_h + PAD).min(self.rows)
    }
}
