use crate::Bytes;
use serde::de::Visitor;
use serde::{Deserialize, Serialize, de};
use std::borrow::Borrow;
use std::fmt;
use std::fmt::{Debug, Display, Formatter};
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::Arc;

/// An immutable, ref-counted UTF-8 string representation, that's always 8 bytes in size:
/// - Strings that occupy <= 7 bytes are stored inline.
/// - Static strings are stored as a pointer without a need to reference count.
/// - Other strings are stored on a heap and use reference counting.
#[repr(transparent)]
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Str(Bytes);

impl Hash for Str {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        // must match `str` hash (not `[u8]`'s length-prefixed one) because of `Borrow<str>`
        self.as_str().hash(state);
    }
}

impl Str {
    /// Creates a [Str] from a static string slice.
    /// The string is stored as a pointer without a need to reference count.
    #[inline]
    pub fn from_static(str: &'static &'static str) -> Self {
        let bytes: &'static &'static [u8] = unsafe { std::mem::transmute(str) };
        Str(Bytes::from_static(bytes))
    }

    /// Does current [Str] instance hold its content inline?
    #[inline]
    pub fn is_inline(&self) -> bool {
        self.0.is_inline()
    }

    /// Does current [Str] contents refer to static memory? (e.g. created with [Str::from_static])
    #[inline]
    pub fn is_static(&self) -> bool {
        self.0.is_static()
    }

    /// Does current [Str] allocated its contents on the heap?
    #[inline]
    pub fn is_heap(&self) -> bool {
        self.0.is_heap()
    }

    /// Is current [Str] empty?
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns a length of [Str] in bytes.
    #[inline]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Check if two [Str] instances are exactly the same, including their representation.
    #[inline]
    pub fn exact(&self, other: &Self) -> bool {
        self.0.exact(&other.0)
    }

    /// Returns an `&str` representation of this [Str].
    #[inline]
    pub fn as_str(&self) -> &str {
        let bytes = self.0.as_slice();
        unsafe { std::str::from_utf8_unchecked(bytes) }
    }

    /// Returns string representation of this [Str] as raw bytes.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_slice()
    }
}

/// Construct a [Str] from a string literal (or `const`) without allocating:
/// short strings are inlined, longer ones point at static memory.
///
/// # Examples
///
/// ```rust
/// use yrs::str;
///
/// let s = str!("a-very-long-field-name");
/// assert!(s.is_static());
/// ```
#[macro_export]
macro_rules! str {
    ($str:expr) => {
        $crate::Str::from_static(&$str)
    };
}

impl Debug for Str {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.as_str())
    }
}

impl Display for Str {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

impl Default for Str {
    fn default() -> Self {
        Str(Bytes::default())
    }
}

impl Deref for Str {
    type Target = str;

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.as_str()
    }
}

impl AsRef<str> for Str {
    #[inline]
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<[u8]> for Str {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_bytes()
    }
}

impl Borrow<str> for Str {
    #[inline]
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl From<String> for Str {
    fn from(value: String) -> Self {
        Str(Bytes::from(value.as_bytes()))
    }
}

impl From<Arc<str>> for Str {
    fn from(value: Arc<str>) -> Self {
        Str(Bytes::from(value.as_bytes()))
    }
}

impl From<&str> for Str {
    fn from(value: &str) -> Self {
        Str(Bytes::from(value.as_bytes()))
    }
}

impl From<Str> for String {
    fn from(value: Str) -> Self {
        value.as_str().into()
    }
}

impl From<Str> for Arc<str> {
    fn from(value: Str) -> Self {
        Arc::from(value.as_str())
    }
}

impl Serialize for Str {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Str {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct StrVisitor;
        impl<'de> Visitor<'de> for StrVisitor {
            type Value = Str;
            fn expecting(&self, f: &mut Formatter) -> fmt::Result {
                f.write_str("a string")
            }

            #[inline]
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Str, E> {
                Ok(Str::from(v))
            }

            #[inline]
            fn visit_string<E: de::Error>(self, v: String) -> Result<Str, E> {
                Ok(Str::from(v))
            }
        }
        deserializer.deserialize_str(StrVisitor)
    }
}
