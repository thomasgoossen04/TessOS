//! Fixed-size paged storage with dual superblocks, CRC32C checks, and mirror or XOR parity healing.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::ops::{Deref, DerefMut};
use std::path::Path;

use crate::crc::crc32c;
use crate::error::Error;
use crate::page_cache::PageCache;
use crate::store::{Durability, Redundancy, StoreMode, StoreOptions};

pub(crate) const PAGE_SIZE: usize = 4096;
pub(crate) const FIRST_DATA_PAGE: u64 = 2;
pub(crate) const DEFAULT_PARITY_STRIPE: u16 = 4;

const MAGIC: &[u8; 8] = b"G1STORE\0";
const FORMAT_VERSION: u32 = 1;
const SUPERBLOCK_PAYLOAD: usize = 88;
const DATA_FILE: &str = "data.g1s";
const MIRROR_FILE: &str = "mirror.g1s";
const PARITY_FILE: &str = "parity.g1s";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct PagePtr {
    pub(crate) page_id: u64,
    pub(crate) crc: u32,
    pub(crate) generation: u64,
}

impl PagePtr {
    pub(crate) const ENCODED_LEN: usize = 20;

    pub(crate) fn is_none(self) -> bool {
        self.page_id == 0
    }

    pub(crate) fn encode(self, out: &mut [u8]) {
        out[0..8].copy_from_slice(&self.page_id.to_le_bytes());
        out[8..12].copy_from_slice(&self.crc.to_le_bytes());
        out[12..20].copy_from_slice(&self.generation.to_le_bytes());
    }

    pub(crate) fn decode(bytes: &[u8]) -> Self {
        Self {
            page_id: read_u64(bytes, 0),
            crc: read_u32(bytes, 8),
            generation: read_u64(bytes, 12),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Superblock {
    pub(crate) mode: StoreMode,
    pub(crate) redundancy: Redundancy,
    pub(crate) generation: u64,
    pub(crate) root: PagePtr,
    pub(crate) total_pages: u64,
    pub(crate) free_list: PagePtr,
}

impl Superblock {
    fn encode(self) -> [u8; PAGE_SIZE] {
        let mut buf = [0u8; PAGE_SIZE];
        buf[0..8].copy_from_slice(MAGIC);
        buf[8..12].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
        buf[12..16].copy_from_slice(&(PAGE_SIZE as u32).to_le_bytes());
        buf[16] = mode_to_u8(self.mode);
        let (red_tag, stripe) = redundancy_to_parts(self.redundancy);
        buf[17] = red_tag;
        buf[18..20].copy_from_slice(&stripe.to_le_bytes());
        buf[24..32].copy_from_slice(&self.generation.to_le_bytes());
        buf[32..40].copy_from_slice(&self.root.page_id.to_le_bytes());
        buf[40..44].copy_from_slice(&self.root.crc.to_le_bytes());
        buf[48..56].copy_from_slice(&self.root.generation.to_le_bytes());
        buf[56..64].copy_from_slice(&self.total_pages.to_le_bytes());
        buf[64..72].copy_from_slice(&self.free_list.page_id.to_le_bytes());
        buf[72..76].copy_from_slice(&self.free_list.crc.to_le_bytes());
        buf[80..88].copy_from_slice(&self.free_list.generation.to_le_bytes());
        let crc = crc32c(&buf[0..SUPERBLOCK_PAYLOAD]);
        buf[88..92].copy_from_slice(&crc.to_le_bytes());
        buf
    }

    fn decode(buf: &[u8; PAGE_SIZE]) -> Option<Self> {
        if &buf[0..8] != MAGIC {
            return None;
        }
        let stored_crc = read_u32(buf, 88);
        if crc32c(&buf[0..SUPERBLOCK_PAYLOAD]) != stored_crc {
            return None;
        }
        if read_u32(buf, 8) != FORMAT_VERSION || read_u32(buf, 12) as usize != PAGE_SIZE {
            return None;
        }
        let mode = mode_from_u8(buf[16])?;
        let redundancy = redundancy_from_parts(buf[17], read_u16(buf, 18))?;
        let generation = read_u64(buf, 24);
        let total_pages = read_u64(buf, 56);
        if generation == 0 || total_pages < FIRST_DATA_PAGE {
            return None;
        }
        Some(Self {
            mode,
            redundancy,
            generation,
            root: PagePtr {
                page_id: read_u64(buf, 32),
                crc: read_u32(buf, 40),
                generation: read_u64(buf, 48),
            },
            total_pages,
            free_list: PagePtr {
                page_id: read_u64(buf, 64),
                crc: read_u32(buf, 72),
                generation: read_u64(buf, 80),
            },
        })
    }
}

pub(crate) enum ReadOutcome {
    Clean([u8; PAGE_SIZE]),
    Healed([u8; PAGE_SIZE]),
}

impl ReadOutcome {
    pub(crate) fn into_bytes(self) -> [u8; PAGE_SIZE] {
        match self {
            Self::Clean(bytes) | Self::Healed(bytes) => bytes,
        }
    }
}

enum Backend {
    Memory {
        data: Vec<[u8; PAGE_SIZE]>,
        extra: Vec<[u8; PAGE_SIZE]>,
    },
    SingleFile(LockedFile),
    Folder {
        data: LockedFile,
        extra: File,
    },
}

/// A file under an exclusive lock that drop releases. Closing alone would leave it held for as long
/// as a duplicate of the handle is open, as in a child process that has not yet called `exec`.
struct LockedFile(File);

impl Deref for LockedFile {
    type Target = File;

    fn deref(&self) -> &File {
        &self.0
    }
}

impl DerefMut for LockedFile {
    fn deref_mut(&mut self) -> &mut File {
        &mut self.0
    }
}

impl Drop for LockedFile {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(crate) struct Pager {
    backend: Backend,
    redundancy: Redundancy,
    durability: Durability,
    cache: PageCache,
    pub(crate) superblock: Superblock,
}

impl Pager {
    pub(crate) fn in_memory(options: StoreOptions) -> Result<Self, Error> {
        let redundancy = normalize_redundancy(options.redundancy)?;
        let sb = initial_superblock(options.mode, redundancy);
        let has_extra = !matches!(redundancy, Redundancy::DetectOnly);
        let mut pager = Self {
            backend: Backend::Memory {
                data: vec![[0u8; PAGE_SIZE]; 2],
                extra: if has_extra {
                    vec![[0u8; PAGE_SIZE]; 2]
                } else {
                    Vec::new()
                },
            },
            redundancy,
            durability: options.durability,
            cache: PageCache::new(0),
            superblock: sb,
        };
        pager.write_superblock_slot(0, sb)?;
        pager.write_superblock_slot(1, sb)?;
        Ok(pager)
    }

    pub(crate) fn open(path: &Path, options: StoreOptions) -> Result<Self, Error> {
        let mut pager = Self::open_uncached(path, options)?;
        pager.cache = PageCache::new(options.cache_bytes);
        Ok(pager)
    }

    fn open_uncached(path: &Path, options: StoreOptions) -> Result<Self, Error> {
        let requested_redundancy = normalize_redundancy(options.redundancy)?;
        match fs::metadata(path) {
            Ok(meta) if meta.is_dir() => Self::open_folder(path, options, requested_redundancy),
            Ok(meta) if meta.is_file() => {
                if meta.len() == 0 {
                    Self::create_single_file(path, options, Redundancy::DetectOnly)
                } else {
                    Self::open_single_file(path, options.durability)
                }
            }
            Ok(_) => Err(Error::InvalidFormat {
                detail: "store path is neither a file nor a directory".into(),
            }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => match requested_redundancy {
                Redundancy::DetectOnly => {
                    Self::create_single_file(path, options, requested_redundancy)
                }
                Redundancy::Mirror | Redundancy::Parity { .. } => {
                    fs::create_dir_all(path)?;
                    Self::open_folder(path, options, requested_redundancy)
                }
            },
            Err(err) => Err(Error::Io { source: err }),
        }
    }

    fn create_single_file(
        path: &Path,
        options: StoreOptions,
        redundancy: Redundancy,
    ) -> Result<Self, Error> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let file = lock_file(open_rw_create(path)?)?;
        let sb = initial_superblock(options.mode, redundancy);
        let mut pager = Self {
            backend: Backend::SingleFile(file),
            redundancy,
            durability: options.durability,
            cache: PageCache::new(0),
            superblock: sb,
        };
        pager.write_superblock_slot(0, sb)?;
        pager.write_superblock_slot(1, sb)?;
        pager.sync()?;
        Ok(pager)
    }

    fn open_single_file(path: &Path, durability: Durability) -> Result<Self, Error> {
        let file = lock_file(open_rw(path)?)?;
        let mut pager = Self {
            backend: Backend::SingleFile(file),
            redundancy: Redundancy::DetectOnly,
            durability,
            cache: PageCache::new(0),
            superblock: initial_superblock(StoreMode::Both, Redundancy::DetectOnly),
        };
        let sb = pager.load_and_heal_superblock()?;
        if !matches!(sb.redundancy, Redundancy::DetectOnly) {
            return Err(Error::InvalidFormat {
                detail: "single-file store cannot use mirror or parity redundancy".into(),
            });
        }
        pager.superblock = sb;
        Ok(pager)
    }

    fn open_folder(
        path: &Path,
        options: StoreOptions,
        requested_redundancy: Redundancy,
    ) -> Result<Self, Error> {
        let data_path = path.join(DATA_FILE);
        let mirror_path = path.join(MIRROR_FILE);
        let parity_path = path.join(PARITY_FILE);
        let existing = data_path.exists() && fs::metadata(&data_path)?.len() > 0;

        if !existing {
            let (extra_path, redundancy) = match requested_redundancy {
                Redundancy::Mirror => (mirror_path, Redundancy::Mirror),
                Redundancy::Parity { stripe } => (parity_path, Redundancy::Parity { stripe }),
                Redundancy::DetectOnly => {
                    return Err(Error::InvalidOption {
                        detail: "cannot create a DetectOnly store in a directory".into(),
                    });
                }
            };
            let data = lock_file(open_rw_create(&data_path)?)?;
            let extra = open_rw_create(&extra_path)?;
            let sb = initial_superblock(options.mode, redundancy);
            let mut pager = Self {
                backend: Backend::Folder { data, extra },
                redundancy,
                durability: options.durability,
                cache: PageCache::new(0),
                superblock: sb,
            };
            pager.write_superblock_slot(0, sb)?;
            pager.write_superblock_slot(1, sb)?;
            pager.sync()?;
            return Ok(pager);
        }

        let (extra_path, fallback_redundancy) = if mirror_path.exists() {
            (mirror_path, Redundancy::Mirror)
        } else if parity_path.exists() {
            (parity_path, requested_redundancy)
        } else {
            return Err(Error::InvalidFormat {
                detail: "store directory is missing mirror.g1s or parity.g1s".into(),
            });
        };

        let data = lock_file(open_rw(&data_path)?)?;
        let extra = open_rw(&extra_path)?;
        let mut pager = Self {
            backend: Backend::Folder { data, extra },
            redundancy: fallback_redundancy,
            durability: options.durability,
            cache: PageCache::new(0),
            superblock: initial_superblock(StoreMode::Both, fallback_redundancy),
        };
        let sb = pager.load_and_heal_superblock()?;
        pager.redundancy = sb.redundancy;
        pager.superblock = sb;
        Ok(pager)
    }

    pub(crate) fn load_and_heal_superblock(&mut self) -> Result<Superblock, Error> {
        let mut best: Option<Superblock> = None;
        let mut primary = [None, None];
        let mut backup = [None, None];

        for slot in 0..2u64 {
            if let Ok(Some(buf)) = self.raw_read_data(slot) {
                primary[slot as usize] = Superblock::decode(&buf);
                best = pick_newer(best, primary[slot as usize]);
            }
            if self.has_extra()
                && let Ok(Some(buf)) = self.raw_read_extra(slot)
            {
                backup[slot as usize] = Superblock::decode(&buf);
                best = pick_newer(best, backup[slot as usize]);
            }
        }

        let Some(winner) = best else {
            return Err(Error::Corrupt {
                detail: "no valid superblock found".into(),
            });
        };

        for slot in 0..2usize {
            let slot_id = slot as u64;
            if primary[slot].is_none()
                && let Some(good) = backup[slot]
            {
                self.raw_write_data(slot_id, &good.encode())?;
            } else if self.has_extra()
                && backup[slot].is_none()
                && let Some(good) = primary[slot]
            {
                self.raw_write_extra(slot_id, &good.encode())?;
            }
        }

        Ok(winner)
    }

    /// Reads and verifies the page `ptr` names, from the page cache when it holds it.
    pub(crate) fn read_verified(&mut self, ptr: PagePtr) -> Result<ReadOutcome, Error> {
        self.check_range(ptr)?;
        if let Some(buf) = self.cache.get(ptr.page_id, ptr.crc) {
            return Ok(ReadOutcome::Clean(buf));
        }
        let outcome = self.read_verified_from_disk(ptr)?;
        let (ReadOutcome::Clean(buf) | ReadOutcome::Healed(buf)) = &outcome;
        self.cache.insert(ptr.page_id, ptr.crc, buf);
        Ok(outcome)
    }

    fn check_range(&self, ptr: PagePtr) -> Result<(), Error> {
        if ptr.page_id < FIRST_DATA_PAGE || ptr.page_id >= self.superblock.total_pages {
            return Err(Error::Corrupt {
                detail: format!("page {} out of range", ptr.page_id),
            });
        }
        Ok(())
    }

    /// Reads and verifies the page `ptr` names from storage, bypassing the page cache.
    pub(crate) fn read_verified_from_disk(&mut self, ptr: PagePtr) -> Result<ReadOutcome, Error> {
        self.check_range(ptr)?;
        if let Some(buf) = self.raw_read_data(ptr.page_id)?
            && crc32c(&buf) == ptr.crc
        {
            return Ok(ReadOutcome::Clean(buf));
        }

        match self.redundancy {
            Redundancy::DetectOnly => Err(Error::Corrupt {
                detail: format!("checksum mismatch on page {}", ptr.page_id),
            }),
            Redundancy::Mirror => {
                if let Some(buf) = self.raw_read_extra(ptr.page_id)?
                    && crc32c(&buf) == ptr.crc
                {
                    self.raw_write_data(ptr.page_id, &buf)?;
                    return Ok(ReadOutcome::Healed(buf));
                }
                Err(Error::Corrupt {
                    detail: format!(
                        "both primary and mirror copies corrupt on page {}",
                        ptr.page_id
                    ),
                })
            }
            Redundancy::Parity { stripe } => {
                if let Some(buf) = self.reconstruct_parity(ptr.page_id, stripe)?
                    && crc32c(&buf) == ptr.crc
                {
                    self.raw_write_data(ptr.page_id, &buf)?;
                    return Ok(ReadOutcome::Healed(buf));
                }
                Err(Error::Corrupt {
                    detail: format!("page {} corrupt and parity repair failed", ptr.page_id),
                })
            }
        }
    }

    fn reconstruct_parity(
        &mut self,
        target_page: u64,
        stripe: u16,
    ) -> Result<Option<[u8; PAGE_SIZE]>, Error> {
        let width = u64::from(stripe);
        let stripe_idx = (target_page - FIRST_DATA_PAGE) / width;
        let parity_page = FIRST_DATA_PAGE + stripe_idx;
        let Some(mut acc) = self.raw_read_extra(parity_page)? else {
            return Ok(None);
        };
        let start = FIRST_DATA_PAGE + stripe_idx * width;
        for offset in 0..width {
            let page_id = start + offset;
            if page_id == target_page {
                continue;
            }
            if let Some(other) = self.raw_read_data(page_id)? {
                xor_in_place(&mut acc, &other);
            }
        }
        Ok(Some(acc))
    }

    pub(crate) fn commit(
        &mut self,
        dirty: &BTreeMap<u64, [u8; PAGE_SIZE]>,
        next_sb: Superblock,
    ) -> Result<(), Error> {
        for (&page_id, buf) in dirty {
            self.raw_write_data(page_id, buf)?;
            self.cache.insert(page_id, crc32c(buf), buf);
            if matches!(self.redundancy, Redundancy::Mirror) {
                self.raw_write_extra(page_id, buf)?;
            }
        }

        if let Redundancy::Parity { stripe } = self.redundancy {
            self.update_parity_stripes(dirty, stripe, next_sb.total_pages)?;
        }

        if matches!(self.durability, Durability::Full) {
            self.sync()?;
        }

        let slot = next_sb.generation % 2;
        self.write_superblock_slot(slot, next_sb)?;

        if matches!(self.durability, Durability::Full) {
            self.sync()?;
        }

        self.superblock = next_sb;
        Ok(())
    }

    fn update_parity_stripes(
        &mut self,
        dirty: &BTreeMap<u64, [u8; PAGE_SIZE]>,
        stripe: u16,
        total_pages: u64,
    ) -> Result<(), Error> {
        let width = u64::from(stripe);
        let mut last_stripe: Option<u64> = None;
        for &page_id in dirty.keys() {
            let stripe_idx = (page_id - FIRST_DATA_PAGE) / width;
            if last_stripe == Some(stripe_idx) {
                continue;
            }
            last_stripe = Some(stripe_idx);
            let parity = self.compute_stripe_parity(stripe_idx, width, total_pages)?;
            self.raw_write_extra(FIRST_DATA_PAGE + stripe_idx, &parity)?;
        }
        Ok(())
    }

    fn compute_stripe_parity(
        &mut self,
        stripe_idx: u64,
        width: u64,
        total_pages: u64,
    ) -> Result<[u8; PAGE_SIZE], Error> {
        let mut acc = [0u8; PAGE_SIZE];
        let start = FIRST_DATA_PAGE + stripe_idx * width;
        for offset in 0..width {
            let page_id = start + offset;
            if page_id >= total_pages {
                break;
            }
            if let Some(buf) = self.raw_read_data(page_id)? {
                xor_in_place(&mut acc, &buf);
            }
        }
        Ok(acc)
    }

    pub(crate) fn verify_mirror_page(
        &mut self,
        page_id: u64,
        good: &[u8; PAGE_SIZE],
    ) -> Result<bool, Error> {
        if !matches!(self.redundancy, Redundancy::Mirror) {
            return Ok(false);
        }
        let matches = self
            .raw_read_extra(page_id)?
            .is_some_and(|mirror| mirror == *good);
        if !matches {
            self.raw_write_extra(page_id, good)?;
            return Ok(true);
        }
        Ok(false)
    }

    pub(crate) fn scrub_redundancy(&mut self) -> Result<u64, Error> {
        let mut repaired = 0u64;
        if let Redundancy::Parity { stripe } = self.redundancy {
            let width = u64::from(stripe);
            let data_pages = self.superblock.total_pages.saturating_sub(FIRST_DATA_PAGE);
            let stripe_count = data_pages.div_ceil(width);
            for stripe_idx in 0..stripe_count {
                let expected =
                    self.compute_stripe_parity(stripe_idx, width, self.superblock.total_pages)?;
                let parity_page = FIRST_DATA_PAGE + stripe_idx;
                let matches = self
                    .raw_read_extra(parity_page)?
                    .is_some_and(|existing| existing == expected);
                if !matches {
                    self.raw_write_extra(parity_page, &expected)?;
                    repaired += 1;
                }
            }
        }
        Ok(repaired)
    }

    pub(crate) fn scrub_superblocks(&mut self) -> Result<u64, Error> {
        let mut repaired = 0u64;
        for slot in 0..2u64 {
            let p_raw = self.raw_read_data(slot)?;
            let b_raw = if self.has_extra() {
                self.raw_read_extra(slot)?
            } else {
                None
            };
            let p_sb = p_raw.as_ref().and_then(Superblock::decode);
            let b_sb = b_raw.as_ref().and_then(Superblock::decode);
            match (p_sb, b_sb) {
                (None, Some(good)) => {
                    self.raw_write_data(slot, &good.encode())?;
                    repaired += 1;
                }
                (Some(good), None) if self.has_extra() => {
                    self.raw_write_extra(slot, &good.encode())?;
                    repaired += 1;
                }
                (Some(a), Some(b)) if a != b && self.has_extra() => {
                    let good = if a.generation >= b.generation { a } else { b };
                    self.raw_write_data(slot, &good.encode())?;
                    self.raw_write_extra(slot, &good.encode())?;
                    repaired += 1;
                }
                _ => {}
            }
        }
        Ok(repaired)
    }

    pub(crate) fn sync(&mut self) -> Result<(), Error> {
        match &self.backend {
            Backend::Memory { .. } => Ok(()),
            Backend::SingleFile(file) => {
                file.sync_data()?;
                Ok(())
            }
            Backend::Folder { data, extra } => {
                data.sync_data()?;
                extra.sync_data()?;
                Ok(())
            }
        }
    }

    pub(crate) fn has_extra(&self) -> bool {
        !matches!(self.redundancy, Redundancy::DetectOnly)
    }

    fn write_superblock_slot(&mut self, slot: u64, sb: Superblock) -> Result<(), Error> {
        let encoded = sb.encode();
        self.raw_write_data(slot, &encoded)?;
        if self.has_extra() {
            self.raw_write_extra(slot, &encoded)?;
        }
        Ok(())
    }

    fn raw_read_data(&mut self, page_id: u64) -> Result<Option<[u8; PAGE_SIZE]>, Error> {
        match &mut self.backend {
            Backend::Memory { data, .. } => Ok(data.get(page_id as usize).copied()),
            Backend::SingleFile(file) | Backend::Folder { data: file, .. } => {
                read_file_page(file, page_id)
            }
        }
    }

    fn raw_write_data(&mut self, page_id: u64, buf: &[u8; PAGE_SIZE]) -> Result<(), Error> {
        self.cache.forget(page_id);
        match &mut self.backend {
            Backend::Memory { data, .. } => {
                write_vec_page(data, page_id as usize, buf);
                Ok(())
            }
            Backend::SingleFile(file) | Backend::Folder { data: file, .. } => {
                write_file_page(file, page_id, buf)
            }
        }
    }

    fn raw_read_extra(&mut self, page_id: u64) -> Result<Option<[u8; PAGE_SIZE]>, Error> {
        match &mut self.backend {
            Backend::Memory { extra, .. } => Ok(extra.get(page_id as usize).copied()),
            Backend::SingleFile(_) => Ok(None),
            Backend::Folder { extra, .. } => read_file_page(extra, page_id),
        }
    }

    fn raw_write_extra(&mut self, page_id: u64, buf: &[u8; PAGE_SIZE]) -> Result<(), Error> {
        match &mut self.backend {
            Backend::Memory { extra, .. } => {
                write_vec_page(extra, page_id as usize, buf);
                Ok(())
            }
            Backend::SingleFile(_) => Ok(()),
            Backend::Folder { extra, .. } => write_file_page(extra, page_id, buf),
        }
    }
}

fn read_file_page(file: &mut File, page_id: u64) -> Result<Option<[u8; PAGE_SIZE]>, Error> {
    let offset = page_id.saturating_mul(PAGE_SIZE as u64);
    file.seek(SeekFrom::Start(offset))?;
    let mut buf = [0u8; PAGE_SIZE];
    match file.read_exact(&mut buf) {
        Ok(()) => Ok(Some(buf)),
        Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => Ok(None),
        Err(err) => Err(Error::Io { source: err }),
    }
}

fn write_file_page(file: &mut File, page_id: u64, buf: &[u8; PAGE_SIZE]) -> Result<(), Error> {
    let offset = page_id.saturating_mul(PAGE_SIZE as u64);
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(buf)?;
    Ok(())
}

fn write_vec_page(pages: &mut Vec<[u8; PAGE_SIZE]>, idx: usize, buf: &[u8; PAGE_SIZE]) {
    if idx >= pages.len() {
        pages.resize(idx + 1, [0u8; PAGE_SIZE]);
    }
    pages[idx] = *buf;
}

fn open_rw(path: &Path) -> Result<File, Error> {
    Ok(OpenOptions::new().read(true).write(true).open(path)?)
}

fn open_rw_create(path: &Path) -> Result<File, Error> {
    Ok(OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?)
}

fn lock_file(file: File) -> Result<LockedFile, Error> {
    match file.try_lock() {
        Ok(()) => Ok(LockedFile(file)),
        Err(std::fs::TryLockError::WouldBlock) => Err(Error::Locked),
        Err(std::fs::TryLockError::Error(source)) => Err(Error::Io { source }),
    }
}

fn xor_in_place(dst: &mut [u8; PAGE_SIZE], src: &[u8; PAGE_SIZE]) {
    for (d, s) in dst.iter_mut().zip(src.iter()) {
        *d ^= *s;
    }
}

fn normalize_redundancy(redundancy: Redundancy) -> Result<Redundancy, Error> {
    match redundancy {
        Redundancy::DetectOnly | Redundancy::Mirror => Ok(redundancy),
        Redundancy::Parity { stripe } => {
            if !(2..=64).contains(&stripe) {
                return Err(Error::InvalidOption {
                    detail: format!("parity stripe must be between 2 and 64, got {stripe}"),
                });
            }
            Ok(Redundancy::Parity { stripe })
        }
    }
}

fn initial_superblock(mode: StoreMode, redundancy: Redundancy) -> Superblock {
    Superblock {
        mode,
        redundancy,
        generation: 1,
        root: PagePtr::default(),
        total_pages: FIRST_DATA_PAGE,
        free_list: PagePtr::default(),
    }
}

fn pick_newer(a: Option<Superblock>, b: Option<Superblock>) -> Option<Superblock> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if y.generation > x.generation { y } else { x }),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

fn mode_to_u8(mode: StoreMode) -> u8 {
    match mode {
        StoreMode::Both => 0,
        StoreMode::Kv => 1,
        StoreMode::Orm => 2,
    }
}

fn mode_from_u8(byte: u8) -> Option<StoreMode> {
    match byte {
        0 => Some(StoreMode::Both),
        1 => Some(StoreMode::Kv),
        2 => Some(StoreMode::Orm),
        _ => None,
    }
}

fn redundancy_to_parts(redundancy: Redundancy) -> (u8, u16) {
    match redundancy {
        Redundancy::DetectOnly => (0, 0),
        Redundancy::Mirror => (1, 0),
        Redundancy::Parity { stripe } => (2, stripe),
    }
}

fn redundancy_from_parts(tag: u8, stripe: u16) -> Option<Redundancy> {
    match tag {
        0 => Some(Redundancy::DetectOnly),
        1 => Some(Redundancy::Mirror),
        2 if (2..=64).contains(&stripe) => Some(Redundancy::Parity { stripe }),
        _ => None,
    }
}

pub(crate) fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

pub(crate) fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

pub(crate) fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A duplicate of the locked handle is what a child process holds until it calls `exec`.
    #[test]
    fn dropping_the_pager_unlocks_a_file_another_handle_still_has_open() {
        for redundancy in [Redundancy::DetectOnly, Redundancy::Mirror] {
            let name = format!("g1-store-unlock-{}-{redundancy:?}", std::process::id());
            let path = std::env::temp_dir().join(name);
            let options = StoreOptions {
                redundancy,
                ..StoreOptions::default()
            };
            let mut duplicates = Vec::new();
            // The first round creates the store, the later ones open it.
            for _ in 0..3 {
                let pager = Pager::open(&path, options).expect("the lock is free");
                let (Backend::SingleFile(file) | Backend::Folder { data: file, .. }) =
                    &pager.backend
                else {
                    panic!("a file-backed pager");
                };
                duplicates.push(file.try_clone().expect("duplicates"));
            }
            if path.is_dir() {
                fs::remove_dir_all(&path).expect("removes");
            } else {
                fs::remove_file(&path).expect("removes");
            }
        }
    }
}
