use serde::de::{Error, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use std::borrow::Borrow;
use std::cmp::Ordering;
use std::fmt::{Debug, Display, Formatter, Write};
use std::hash::{Hash, Hasher};
use std::hint::select_unpredictable;
use std::num::NonZeroU64;
use std::ops::Deref;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicU32, fence};

/// Immutable, ref-counted, thin byte slice.
///
/// The two lowest bits of the value tell the representation apart:
/// - `x1`: inline - the low byte holds `len << 1 | 1`, the remaining 7 bytes hold the data.
/// - `10`: static - pointer to a `&'static [u8]` (pointer-aligned, so its low bits are free).
/// - `00`: heap - pointer to a [Header] followed by the data (aligned to 4).
///
/// On human-readable serializers (eg. `serde_json`), it serializes/deserializes to base64. On binary
/// ones, it uses direct bytes serialization.
#[repr(transparent)]
pub struct Bytes(NonZeroU64);

unsafe impl Send for Bytes {}
unsafe impl Sync for Bytes {}

const TAG_MASK: u64 = 0b11;
const TAG_HEAP: u64 = 0b00;
const TAG_STATIC: u64 = 0b10;
const INLINE_FLAG: u64 = 0b01;

/// Index of the first inline data byte in the value's native byte representation.
const DATA_IDX: usize = if cfg!(target_endian = "little") { 1 } else { 0 };

/// Same limit as `Arc`: abort before the counter can overflow.
const MAX_REFCOUNT: u32 = i32::MAX as u32;

/// Prefix of a heap allocation, followed by `len` bytes of data.
#[repr(C)]
struct Header {
    rc: AtomicU32,
    len: u32,
}

/// Read in place of a heap header for inline values, so [Bytes::as_slice] doesn't need to branch.
static INLINE_HEADER: Header = Header {
    rc: AtomicU32::new(0),
    len: 0,
};

impl Bytes {
    pub const MAX_INLINE: usize = 7;

    /// Empty byte array. Inline, no alloc.
    pub const EMPTY: Self = Bytes::new();

    pub const fn new() -> Self {
        Self::inline(&[])
    }

    /// Creates a new immutable [Bytes] from a static slice. It doesn't require reference counting.
    /// The slice must be `'static` and aligned to a pointer boundary.
    #[inline]
    pub fn from_static(slice: &'static &'static [u8]) -> Self {
        if slice.len() <= Self::MAX_INLINE {
            Self::inline(slice)
        } else {
            let addr = (slice as *const &'static [u8]).expose_provenance() as u64;
            debug_assert_eq!(addr & TAG_MASK, 0);
            Bytes(NonZeroU64::new(addr | TAG_STATIC).unwrap())
        }
    }

    /// Returns a byte representation of `base64` encoded string, if possible.
    pub fn from_base64(base64: &str) -> Option<Self> {
        let data = base64.as_bytes();
        // up to two '=' padding chars, only at the end of the input
        let pad = data
            .iter()
            .rev()
            .take(2)
            .take_while(|&&b| b == b'=')
            .count();
        if pad > 0 && data.len() % 4 != 0 {
            return None;
        }
        let data = &data[..data.len() - pad];
        let mut buf = Vec::with_capacity(data.len() * 3 / 4);
        for chunk in data.chunks(4) {
            // a single sextet can't encode a full byte
            if chunk.len() == 1 {
                return None;
            }
            let mut n: u32 = 0;
            for &b in chunk {
                let v = match b {
                    b'A'..=b'Z' => b - b'A',
                    b'a'..=b'z' => b - b'a' + 26,
                    b'0'..=b'9' => b - b'0' + 52,
                    b'+' => 62,
                    b'/' => 63,
                    _ => return None,
                };
                n = n << 6 | v as u32;
            }
            n <<= 6 * (4 - chunk.len()) as u32;
            // 2/3/4 sextets decode to 1/2/3 bytes
            buf.extend_from_slice(&n.to_be_bytes()[1..chunk.len()]);
        }
        Some(Bytes::from(buf))
    }

    /// Does current [Bytes] instance hold its content inline?
    #[inline]
    pub fn is_inline(&self) -> bool {
        self.0.get() & INLINE_FLAG != 0
    }

    /// Does current [Bytes] allocated its contents on the heap?
    #[inline]
    pub fn is_heap(&self) -> bool {
        self.0.get() & TAG_MASK == TAG_HEAP
    }

    /// Does current [Bytes] contents refer to static memory? (e.g. created with [Bytes::from_static])
    #[inline]
    pub fn is_static(&self) -> bool {
        self.0.get() & TAG_MASK == TAG_STATIC
    }

    /// Check if [Bytes] are empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        // Empty slices are always inlined, so only the tag byte needs checking.
        self.0.get() as u8 == INLINE_FLAG as u8
    }

    /// Check if two [Bytes] instances are exactly the same, including their representation.
    #[inline]
    pub fn exact(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    /// Get byte slice, current [Bytes] represent.
    pub fn as_slice(&self) -> &[u8] {
        let raw = self.0.get();
        if self.is_static() {
            return self.static_slice();
        }
        // inline and heap values are often mixed: select (ptr, len) without a mispredictable branch
        let inline = self.is_inline();
        let header = select_unpredictable(
            inline,
            &INLINE_HEADER as *const Header,
            ptr::with_exposed_provenance(raw as usize),
        );
        let (heap_data, heap_len) = unsafe { (header.add(1) as *const u8, (*header).len as usize) };
        let inline_data = (&self.0 as *const NonZeroU64 as *const u8).wrapping_add(DATA_IDX);
        let inline_len = ((raw as u8) >> 1) as usize;
        let data = select_unpredictable(inline, inline_data, heap_data);
        let len = select_unpredictable(inline, inline_len, heap_len);
        unsafe { std::slice::from_raw_parts(data, len) }
    }

    /// Slice of a static or heap value: no select needed when inline is ruled out.
    #[inline]
    fn ptr_slice(&self) -> &[u8] {
        debug_assert!(!self.is_inline());
        if self.is_static() {
            self.static_slice()
        } else {
            let header = self.heap_ptr();
            unsafe {
                std::slice::from_raw_parts(header.add(1) as *const u8, (*header).len as usize)
            }
        }
    }

    #[inline]
    fn static_slice(&self) -> &'static [u8] {
        let addr = (self.0.get() & !TAG_MASK) as usize;
        unsafe { *ptr::with_exposed_provenance::<&'static [u8]>(addr) }
    }

    /// Append another byte slice to this one, creating new [Bytes] instance in the process.
    /// If `other` was not empty, it will copy all of its contents and potentially allocate new
    /// heap object.
    #[inline]
    pub fn copy_append(&self, other: &[u8]) -> Self {
        let this = self.as_slice();
        if other.is_empty() {
            return self.clone();
        }
        let len = this.len() + other.len();
        if len <= Self::MAX_INLINE {
            let mut buf = [0u8; Self::MAX_INLINE];
            buf[..this.len()].copy_from_slice(this);
            buf[this.len()..len].copy_from_slice(other);
            Self::inline(&buf[..len])
        } else {
            Self::heap(&[this, other])
        }
    }

    #[inline]
    const fn inline(src: &[u8]) -> Self {
        let len = src.len();
        debug_assert!(len <= Self::MAX_INLINE);
        // src as a little-endian integer, read with two overlapping loads instead of a byte loop
        let le: u64 = if len >= 4 {
            let lo = u32::from_le_bytes([src[0], src[1], src[2], src[3]]) as u64;
            let hi = u32::from_le_bytes([src[len - 4], src[len - 3], src[len - 2], src[len - 1]]);
            lo | (hi as u64) << ((len - 4) * 8)
        } else if len > 0 {
            // first, middle and last byte - they overlap for len < 3
            let mid = len / 2;
            src[0] as u64
                | (src[mid] as u64) << (mid * 8)
                | (src[len - 1] as u64) << ((len - 1) * 8)
        } else {
            0
        };
        // place data at native byte offsets DATA_IDX.., leaving the low (tag) byte free
        let data = if cfg!(target_endian = "little") {
            le << 8
        } else {
            le.swap_bytes()
        };
        let tag = (len as u64) << 1 | INLINE_FLAG;
        // tag always has INLINE_FLAG set
        Bytes(unsafe { NonZeroU64::new_unchecked(data | tag) })
    }

    fn heap(parts: &[&[u8]]) -> Self {
        let len: usize = parts.iter().map(|p| p.len()).sum();
        let header = Header {
            rc: AtomicU32::new(1),
            len: u32::try_from(len).expect("Bytes cannot exceed u32::MAX bytes"),
        };
        let layout = Self::heap_layout(len);
        unsafe {
            let ptr = alloc(layout) as *mut Header;
            if ptr.is_null() {
                handle_alloc_error(layout);
            }
            ptr.write(header);
            let mut dst = ptr.add(1) as *mut u8;
            for part in parts {
                ptr::copy_nonoverlapping(part.as_ptr(), dst, part.len());
                dst = dst.add(part.len());
            }
            Bytes(NonZeroU64::new_unchecked(ptr.expose_provenance() as u64))
        }
    }

    #[inline]
    fn heap_layout(len: usize) -> Layout {
        Layout::from_size_align(size_of::<Header>() + len, align_of::<Header>())
            .expect("Bytes layout overflow")
    }

    #[cold]
    #[inline(never)]
    unsafe fn drop_slow(header: *mut Header) {
        fence(Acquire);
        unsafe {
            let layout = Self::heap_layout((*header).len as usize);
            dealloc(header as *mut u8, layout);
        }
    }

    #[inline]
    fn heap_ptr(&self) -> *mut Header {
        debug_assert!(self.is_heap());
        ptr::with_exposed_provenance_mut(self.0.get() as usize)
    }
}

impl Clone for Bytes {
    #[inline]
    fn clone(&self) -> Self {
        if self.is_heap() {
            let rc = unsafe { &(*self.heap_ptr()).rc };
            if rc.fetch_add(1, Relaxed) > MAX_REFCOUNT {
                std::process::abort();
            }
        }
        Self(self.0)
    }
}

impl Drop for Bytes {
    #[inline]
    fn drop(&mut self) {
        if self.is_heap() {
            let header = self.heap_ptr();
            if unsafe { (*header).rc.fetch_sub(1, Release) } == 1 {
                unsafe { Self::drop_slow(header) }
            }
        }
    }
}

impl PartialEq for Bytes {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (self.0.get(), other.0.get());
        // inline encoding is unique, and pointer-based values are always longer than inline ones
        a == b || ((a | b) & INLINE_FLAG == 0 && self.ptr_slice() == other.ptr_slice())
    }
}

impl Eq for Bytes {}

impl PartialOrd for Bytes {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Bytes {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_slice().cmp(other.as_slice())
    }
}

impl Hash for Bytes {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        // must match `[u8]` hash (incl. length prefix) because of `Borrow<[u8]>`
        self.as_slice().hash(state);
    }
}

impl Deref for Bytes {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

impl AsRef<[u8]> for Bytes {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl Borrow<[u8]> for Bytes {
    #[inline]
    fn borrow(&self) -> &[u8] {
        self.as_slice()
    }
}

impl Debug for Bytes {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        Debug::fmt(self.as_slice(), f)
    }
}

impl Display for Bytes {
    /// Standard base64 with padding.
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        for chunk in self.as_slice().chunks(3) {
            let b1 = chunk.get(1).copied().unwrap_or(0);
            let b2 = chunk.get(2).copied().unwrap_or(0);
            let n = (chunk[0] as u32) << 16 | (b1 as u32) << 8 | b2 as u32;
            let sextet = |shift: u32| ALPHABET[(n >> shift & 0x3f) as usize] as char;
            f.write_char(sextet(18))?;
            f.write_char(sextet(12))?;
            f.write_char(if chunk.len() > 1 { sextet(6) } else { '=' })?;
            f.write_char(if chunk.len() > 2 { sextet(0) } else { '=' })?;
        }
        Ok(())
    }
}

impl Serialize for Bytes {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        if serializer.is_human_readable() {
            serializer.serialize_str(&self.to_string())
        } else {
            serializer.serialize_bytes(self.as_slice())
        }
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct BytesVisitor;

        impl<'de> Visitor<'de> for BytesVisitor {
            type Value = Bytes;

            fn expecting(&self, formatter: &mut Formatter) -> std::fmt::Result {
                write!(formatter, "a byte array or a base64 string")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: Error,
            {
                Bytes::from_base64(v).ok_or_else(|| E::custom("invalid base64"))
            }

            fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
            where
                E: Error,
            {
                Ok(Bytes::from(v))
            }
        }

        deserializer.deserialize_any(BytesVisitor)
    }
}

impl Default for Bytes {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl From<Vec<u8>> for Bytes {
    #[inline]
    fn from(value: Vec<u8>) -> Self {
        Self::from(value.as_slice())
    }
}

impl From<Arc<[u8]>> for Bytes {
    #[inline]
    fn from(value: Arc<[u8]>) -> Self {
        Self::from(value.as_ref())
    }
}

impl From<Box<[u8]>> for Bytes {
    #[inline]
    fn from(value: Box<[u8]>) -> Self {
        Self::from(value.as_ref())
    }
}

impl<'a> From<&'a [u8]> for Bytes {
    #[inline]
    fn from(value: &'a [u8]) -> Self {
        if value.len() <= Self::MAX_INLINE {
            Self::inline(value)
        } else {
            Self::heap(&[value])
        }
    }
}

impl From<Bytes> for Vec<u8> {
    fn from(value: Bytes) -> Self {
        Vec::from(value.as_slice())
    }
}

impl From<Bytes> for Arc<[u8]> {
    fn from(value: Bytes) -> Self {
        Arc::from(value.as_slice())
    }
}

#[cfg(test)]
mod test {
    use super::Bytes;
    use std::collections::HashSet;

    const LONG: &[u8] = b"hello, world!";

    #[test]
    fn size() {
        assert_eq!(size_of::<Bytes>(), 8);
        assert_eq!(size_of::<Option<Bytes>>(), 8);
    }

    #[test]
    fn empty() {
        let b = Bytes::new();
        assert!(b.is_inline());
        assert!(b.is_empty());
        assert_eq!(b.as_slice(), b"");
        assert!(Bytes::from_static(&(b"" as &[u8])).is_empty());
        assert!(!Bytes::from(&b"a"[..]).is_empty());
        assert!(!Bytes::from(LONG).is_empty());
        assert_eq!(Bytes::default(), Bytes::from(&[][..]));
    }

    #[test]
    fn inline() {
        for len in 0..=Bytes::MAX_INLINE {
            let b = Bytes::from(&LONG[..len]);
            assert!(b.is_inline());
            assert_eq!(b.as_slice(), &LONG[..len]);
        }
    }

    #[test]
    fn heap() {
        let b = Bytes::from(LONG);
        assert!(b.is_heap());
        assert_eq!(b.as_slice(), LONG);
    }

    #[test]
    fn from_static() {
        let b = Bytes::from_static(&LONG);
        assert!(!b.is_heap() && !b.is_inline());
        assert_eq!(b.as_slice(), LONG);
        assert!(Bytes::from_static(&(b"short" as &[u8])).is_inline());
    }

    #[test]
    fn clone_outlives_original() {
        let a = Bytes::from(LONG);
        let b = a.clone();
        drop(a);
        assert_eq!(b.as_slice(), LONG);
    }

    #[test]
    fn eq_across_representations() {
        let heap = Bytes::from(LONG);
        let stat = Bytes::from_static(&LONG);
        assert_eq!(heap, stat);
        assert_ne!(heap, Bytes::from(&LONG[1..]));
        assert!(Bytes::from(&b"abc"[..]) < Bytes::from(&b"abd"[..]));
    }

    #[test]
    fn append() {
        let a = Bytes::from(&b"abc"[..]);
        assert!(a.copy_append(b"defg").is_inline());
        assert_eq!(a.copy_append(b"defg").as_slice(), b"abcdefg");
        assert!(a.copy_append(b"defgh").is_heap());
        assert_eq!(a.copy_append(b"defgh").as_slice(), b"abcdefgh");
        let b = Bytes::from(LONG).copy_append(&b"!!"[..]);
        assert_eq!(b.as_slice(), b"hello, world!!!");
    }

    #[test]
    fn hash_matches_slice() {
        let set: HashSet<Bytes> = [Bytes::from(LONG), Bytes::from(&b"ab"[..])].into();
        assert!(set.contains(LONG));
        assert!(set.contains(&b"ab"[..]));
    }

    #[test]
    fn base64() {
        fn roundtrip(bytes: &[u8], expected: &str) {
            let base64 = Bytes::from(bytes).to_string();
            assert_eq!(base64, expected);
            let decoded = Bytes::from_base64(&base64).expect("valid base64");
            assert_eq!(decoded.as_slice(), bytes);
        }

        roundtrip(&[], "");
        roundtrip(&b"f"[..], "Zg==");
        roundtrip(&b"fo"[..], "Zm8=");
        roundtrip(&b"foobar"[..], "Zm9vYmFy");
        roundtrip(LONG, "aGVsbG8sIHdvcmxkIQ==");
    }

    #[test]
    fn shared_across_threads() {
        let b = Bytes::from(LONG);
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let b = b.clone();
                std::thread::spawn(move || (0..1000).map(|_| b.clone()).count())
            })
            .collect();
        for h in handles {
            assert_eq!(h.join().unwrap(), 1000);
        }
        assert_eq!(b.as_slice(), LONG);
    }
}
