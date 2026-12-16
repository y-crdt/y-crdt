use crate::{Any, Delta, Doc, ID};
use serde::{Serialize, Serializer};

/// A wrapper around [Out] type that enables it to be used as a type to be inserted into
/// shared collections. If [In] contains a shared type, it will be inserted as a deep
/// copy of the original type: therefore none of the changes applied to the original type will
/// affect the deep copy.
#[derive(Debug, PartialEq)]
pub enum In<'a> {
    Any(Any),
    /// A nested node. Once it's integrated, its [ID] is written into the slot, if any.
    /// The slot stays untouched when the node is not inserted.
    Node(Box<Delta<In<'a>>>, Option<&'a mut ID>),
    Doc(Box<Doc>),
}

impl Serialize for In<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            In::Any(any) => s.serialize_newtype_variant("In", 0, "Any", any),
            In::Node(delta, _) => s.serialize_newtype_variant("In", 1, "Node", delta),
            In::Doc(doc) => s.serialize_newtype_variant("In", 2, "Doc", doc),
        }
    }
}

impl From<Doc> for In<'_> {
    #[inline]
    fn from(value: Doc) -> Self {
        In::Doc(Box::new(value))
    }
}

impl From<Any> for In<'_> {
    #[inline]
    fn from(value: Any) -> Self {
        In::Any(value)
    }
}

macro_rules! impl_from_any {
    ($t:ty) => {
        impl From<$t> for In<'_> {
            #[inline]
            fn from(value: $t) -> Self {
                In::Any(Any::from(value))
            }
        }
    };
}

impl_from_any!(bool);
impl_from_any!(i16);
impl_from_any!(i32);
impl_from_any!(i64);
impl_from_any!(u16);
impl_from_any!(u32);
impl_from_any!(f32);
impl_from_any!(f64);
impl_from_any!(String);
impl_from_any!(std::sync::Arc<str>);
impl_from_any!(Vec<u8>);
impl_from_any!(&[u8]);
impl_from_any!(&str);

impl<T> From<Option<T>> for In<'_>
where
    T: Into<Any>,
{
    #[inline]
    fn from(value: Option<T>) -> Self {
        In::Any(Any::from(value))
    }
}

impl<T> From<std::collections::HashMap<String, T>> for In<'_>
where
    T: Into<Any>,
{
    #[inline]
    fn from(value: std::collections::HashMap<String, T>) -> Self {
        In::Any(Any::from(value))
    }
}
