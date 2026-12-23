//! Captions for a small allowlist of phone gallery posters. We only touch the
//! host upload, not the title's texture, CPU reads, storage cache or game files.
//! Replaying the original upload makes changing the language reversible.
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicU8, Ordering},
};

use super::Part;
use crate::mips::Op;
use crate::resource::HostTexture;
use crate::texevents::{Hosted, ObjectUpload};
use kn_formats::texture::{Layout, Swizzle};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT as Placed, D3D12_SUBRESOURCE_FOOTPRINT as Footprint,
};

mod cards;
#[cfg(test)]
mod tests;

const SIDE: usize = 512;
const BLOCKS: usize = SIDE / 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Locale {
    Original,
    Simplified,
    Traditional,
}

fn locale(tag: &str) -> Locale {
    match tag {
        "zh-CN" => Locale::Simplified,
        "zh-TW" => Locale::Traditional,
        _ => Locale::Original,
    }
}

fn current() -> Locale {
    locale(kn_core::i18n::language())
}

/// Offset in the embedded caption archive, compressed size, decoded size.
#[derive(Clone, Copy)]
struct Slice(usize, usize, usize);

struct Poster {
    name: &'static str,
    key: u64,
    bc: usize,
    digest: &'static str,
    layers: [Slice; 2],
}

// A cheap rejection filter for other square textures, not an identity check.
fn key(bytes: &[u8]) -> Option<u64> {
    let word = |at| Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?));
    Some(word(32)? ^ word(15104)? ^ word(47848)? ^ word(110384)?)
}

fn identify(tiled: &[u8], bc: usize) -> Option<&'static Poster> {
    if !matches!(bc, 8 | 16) || tiled.len() != BLOCKS * BLOCKS * bc {
        return None;
    }
    let sample = key(tiled)?;
    let poster = cards::POSTERS
        .iter()
        .find(|p| p.key == sample && p.bc == bc)?;
    (blake3::hash(tiled) == blake3::Hash::from_hex(poster.digest).ok()?).then_some(poster)
}

impl Poster {
    fn artwork(&self, language: Locale) -> Option<Vec<u8>> {
        let Slice(offset, len, size) = match language {
            Locale::Original => return None,
            Locale::Simplified => self.layers[0],
            Locale::Traditional => self.layers[1],
        };
        let input = cards::BYTES.get(offset..offset.checked_add(len)?)?;
        if size > 128 * 1024 {
            return None;
        }
        let mut buf = vec![0; size];
        let (bytes, rc) =
            zlib_rs::decompress_slice(&mut buf, input, zlib_rs::InflateConfig::default());
        if rc != zlib_rs::ReturnCode::Ok || bytes.len() != size {
            return None;
        }
        Some(buf)
    }
}

// Each independent panel starts on a BC block boundary. Check *all*
// rectangles and the final length before writing even the first row.
fn panels(mut bytes: &[u8], bc: usize, mut row: impl FnMut(usize, &[u8])) -> Option<()> {
    if !matches!(bc, 8 | 16) {
        return None;
    }
    let n = *bytes.first()?;
    if !(1..=16).contains(&n) {
        return None;
    }
    bytes = &bytes[1..];
    for _ in 0..n {
        let [x, y, w, h] = bytes.first_chunk::<4>()?.map(usize::from);
        if w == 0 || h == 0 || x + w > BLOCKS || y + h > BLOCKS {
            return None;
        }
        let (pixels, tail) = bytes[4..].split_at_checked(w * h * bc)?;
        for (i, data) in pixels.chunks_exact(w * bc).enumerate() {
            row(((y + i) * BLOCKS + x) * bc, data);
        }
        bytes = tail;
    }
    bytes.is_empty().then_some(())
}

fn paint(poster: &Poster, lang: Locale, dest: &mut [u8]) -> bool {
    if lang == Locale::Original {
        return true;
    }
    let Some(artwork) = poster.artwork(lang) else {
        return false;
    };
    if dest.len() != BLOCKS * BLOCKS * poster.bc || panels(&artwork, poster.bc, |_, _| {}).is_none()
    {
        return false;
    }
    panels(&artwork, poster.bc, |pos, data| {
        dest[pos..pos + data.len()].copy_from_slice(data);
    })
    .is_some()
}

/// An actual upload, carried in event order until its drain. Never register
/// discarded reads: the background workers may finish out of order.
pub(crate) struct Print {
    poster: &'static Poster,
    footprint: Footprint,
    original: Arc<Vec<u8>>,
    shown: Locale,
}

pub(crate) type Caption = Option<Box<Print>>;

fn eligible(layout: &Layout, part: &Part) -> Option<usize> {
    let d = &layout.desc;
    if d.width != 512
        || d.height != 512
        || d.block != 4
        || d.mips != 1
        || d.samples != 1
        || d.depth != 1
        || d.swizzle != Swizzle::SW_64KB_D
        || d.dimension != kn_formats::texture::Dimension::Tex2d
        || part.mip != 0
        || part.slice != 0
        || part.rows != 128
    {
        return None;
    }
    let f = part.footprint.Footprint;
    let bc = match f.Format.0 {
        70..=72 => 8,
        97..=99 => 16,
        _ => return None,
    };
    (f.Width == 512
        && f.Height == 512
        && f.Depth == 1
        && f.RowPitch as usize == bc * BLOCKS
        && d.element_bytes as usize == bc
        && layout.size as usize == BLOCKS * BLOCKS * bc)
        .then_some(bc)
}

pub(super) fn caption(layout: &Layout, tiled: &[u8], part: &Part, linear: &mut [u8]) -> Caption {
    let bc = eligible(layout, part)?;
    let poster = identify(tiled.get(..layout.size as usize)?, bc)?;
    if linear.len() != layout.size as usize {
        return None;
    }
    // The upload heap may be write-combined. Do not read it back. Only
    // matched photos need a reversible CPU copy, from the original bytes.
    let mut original = vec![0; linear.len()];
    layout
        .detile(tiled, 0, 0, &mut original, BLOCKS * bc, linear.len())
        .ok()?;
    let shown = current();
    if !paint(poster, shown, linear) {
        return None;
    }
    tracing::info!(model = poster.name, language = ?shown, "album: matched vehicle photo");
    Some(Box::new(Print {
        poster,
        footprint: part.footprint.Footprint,
        original: Arc::new(original),
        shown,
    }))
}

const EMPTY: u8 = 255;
const CHANGED: u8 = 254;

struct Watches<T> {
    // EMPTY: no photos; CHANGED: check the next submission. The stable
    // path neither locks nor allocates while the language stays the same.
    status: AtomicU8,
    items: Mutex<Vec<(Weak<T>, Box<Print>)>>,
}

impl<T> Watches<T> {
    const fn new() -> Self {
        Self {
            status: AtomicU8::new(EMPTY),
            items: Mutex::new(Vec::new()),
        }
    }

    fn observe(&self, owner: &Arc<T>, caption: Caption) {
        if caption.is_none() && self.status.load(Ordering::Acquire) == EMPTY {
            return;
        }
        let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        items.retain(|(weak, _)| weak.strong_count() != 0 && weak.as_ptr() != Arc::as_ptr(owner));
        if let Some(mut photo) = caption {
            if let Some((_, other)) = items
                .iter()
                .find(|(_, p)| std::ptr::eq(p.poster, photo.poster))
            {
                photo.original = other.original.clone();
            }
            items.push((Arc::downgrade(owner), photo));
        }
        self.status.store(
            if items.is_empty() { EMPTY } else { CHANGED },
            Ordering::Release,
        );
    }

    fn refresh(&self, language: Locale, mut send: impl FnMut(Arc<T>, &Print, Locale) -> bool) {
        let state = self.status.load(Ordering::Acquire);
        if state == EMPTY || state == language as u8 {
            return;
        }
        let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        let mut retry = false;
        items.retain_mut(|(weak, photo)| {
            let Some(owner) = weak.upgrade() else {
                return false;
            };
            if photo.shown != language {
                if send(owner, photo, language) {
                    photo.shown = language;
                } else {
                    retry = true;
                }
            }
            true
        });
        let status = if items.is_empty() {
            EMPTY
        } else if retry {
            CHANGED
        } else {
            language as u8
        };
        self.status.store(status, Ordering::Release);
    }
}

static VIEWS: Watches<Hosted> = Watches::new();
static OBJECTS: Watches<HostTexture> = Watches::new();

/// Called during the normal ordered drain, outside the texture queue lock.
pub(crate) fn placed(owner: &Arc<Hosted>, caption: Caption) {
    if owner.desc().Width == 512 && owner.desc().Height == 512 {
        VIEWS.observe(owner, caption);
    }
}

fn reupload(
    photo: &Print,
    language: Locale,
) -> Option<(windows::Win32::Graphics::Direct3D12::ID3D12Resource, Placed)> {
    let len = photo.original.len();
    let (buffer, offset, data) = crate::texevents::upload_memory(len as u64)?;
    // SAFETY: a fresh, exclusively reserved upload cut of exactly len bytes.
    let out = unsafe { std::slice::from_raw_parts_mut(data, len) };
    out.copy_from_slice(&photo.original);
    if !paint(photo.poster, language, out) {
        return None;
    }
    tracing::info!(model = photo.poster.name, language = ?language, "album: refreshed vehicle photo");
    Some((
        buffer,
        Placed {
            Offset: offset,
            Footprint: photo.footprint,
        },
    ))
}

// Feed copies through the normal ordered upload lists so barriers,
// resource lifetimes and completion fences remain the renderer's own.
pub(crate) fn views(ops: &mut Vec<Op>) {
    for op in ops.iter_mut() {
        match op {
            Op::Upload { into, caption, .. } => placed(into, caption.take()),
            Op::Copy { into, .. } => placed(into, None),
            Op::Shows { .. } => {}
        }
    }
    if VIEWS.status.load(Ordering::Acquire) != EMPTY {
        VIEWS.refresh(current(), |into, photo, language| {
            if !into.ready() {
                return false;
            }
            let Some((buffer, footprint)) = reupload(photo, language) else {
                return false;
            };
            ops.push(Op::Upload {
                into,
                buffer,
                copies: vec![(0, footprint)],
                caption: None,
            });
            true
        });
    }
}

pub(crate) fn objects(uploads: &mut Vec<ObjectUpload>) {
    for upload in uploads.iter_mut() {
        if upload
            .copies
            .first()
            .is_some_and(|(_, f)| f.Footprint.Width == 512 && f.Footprint.Height == 512)
        {
            OBJECTS.observe(&upload.host, upload.caption.take());
        }
    }
    if OBJECTS.status.load(Ordering::Acquire) != EMPTY {
        OBJECTS.refresh(current(), |host, photo, language| {
            // Never replay over a target, depth image or UAV.
            if host.flags() & 7 != 0 {
                return true;
            }
            let Some((buffer, footprint)) = reupload(photo, language) else {
                return false;
            };
            uploads.push(ObjectUpload {
                host,
                buffer,
                copies: vec![(0, footprint)],
                caption: None,
            });
            true
        });
    }
}
