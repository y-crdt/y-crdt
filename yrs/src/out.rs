use crate::block::ItemPtr;
use crate::{Any, Delta, Doc, In, NodeID, Options, Uuid};
use serde::{Serialize, Serializer};
use std::convert::TryFrom;
use std::sync::Arc;

/// Node output can take shape of one of the two variants. Usually that depends, on if flat or deep
/// delta was used to generate node shape.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename = "delta")]
pub struct OutNode {
    /// Unique node identifier.
    pub id: NodeID,
    /// Delta representation of state changes applied on a given node.
    /// This is optional field, which presence is driven through [Event::delta] `deep` parameter.
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub delta: Option<Box<Delta<Out>>>,
}

/// Value that can be returned by Yrs data types. This includes [Any] which is an extension
/// representation of JSON, but also nested complex collaborative structures specific to Yrs.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Out {
    /// Any value that it treated as a single element in its entirety.
    Any(Any),
    Node(OutNode),
    /// Subdocument identifier.
    #[serde(serialize_with = "serialize_doc")]
    Doc(Uuid),
}

/// Serialized shape of [Out::Doc]: `{"type":"doc","guid":"..."}`.
#[derive(Serialize)]
#[serde(tag = "type", rename = "doc")]
struct DocRef<'a> {
    guid: &'a Uuid,
}

fn serialize_doc<S: Serializer>(guid: &Uuid, s: S) -> Result<S::Ok, S::Error> {
    DocRef { guid }.serialize(s)
}

impl Default for Out {
    fn default() -> Self {
        Out::Any(Any::Undefined)
    }
}

impl Out {
    /// Attempts to convert current [Out] value directly onto a different type, as along as it
    /// implements [TryFrom] trait. If conversion is not possible, the original value is returned.
    #[inline]
    pub fn cast<T>(self) -> Result<T, Self>
    where
        T: TryFrom<Self, Error = Self>,
    {
        T::try_from(self)
    }

    pub fn node_id(self) -> Option<NodeID> {
        match self {
            Out::Node(node) => Some(node.id),
            _ => None,
        }
    }

    pub fn node(node_id: impl Into<NodeID>) -> Self {
        Out::Node(OutNode {
            id: node_id.into(),
            delta: None,
        })
    }

    pub fn node_with_delta(node_id: impl Into<NodeID>, delta: impl Into<Delta<Out>>) -> Self {
        Out::Node(OutNode {
            id: node_id.into(),
            delta: Some(Box::new(delta.into())),
        })
    }
}

impl From<Out> for In<'_> {
    fn from(value: Out) -> Self {
        match value {
            Out::Any(any) => In::Any(any),
            Out::Node(node) => In::from(node.delta.map_or_else(Delta::new, |d| (*d).into())),
            Out::Doc(guid) => In::from(Doc::with_options(Options {
                guid,
                ..Options::default()
            })),
        }
    }
}

impl TryFrom<Out> for NodeID {
    type Error = Out;

    fn try_from(value: Out) -> Result<Self, Self::Error> {
        match value {
            Out::Node(node) => Ok(node.id),
            out => Err(out),
        }
    }
}

impl TryFrom<ItemPtr> for Out {
    type Error = ItemPtr;

    fn try_from(value: ItemPtr) -> Result<Self, Self::Error> {
        match value.content.get_last() {
            None => Err(value),
            Some(v) => Ok(v),
        }
    }
}

impl<T> From<T> for Out
where
    T: Into<Any>,
{
    fn from(v: T) -> Self {
        let any: Any = v.into();
        Out::Any(any)
    }
}

//FIXME: what we would like to have is an automatic trait implementation of TryFrom<Value> for
// any type that implements TryFrom<Any,Error=Any>, but this causes compiler error.
macro_rules! impl_try_from {
    ($t:ty) => {
        impl TryFrom<Out> for $t {
            type Error = Out;

            fn try_from(value: Out) -> Result<Self, Self::Error> {
                use std::convert::TryInto;
                match value {
                    Out::Any(any) => any.try_into().map_err(Out::Any),
                    other => Err(other),
                }
            }
        }
    };
}

impl_try_from!(bool);
impl_try_from!(f32);
impl_try_from!(f64);
impl_try_from!(i16);
impl_try_from!(i32);
impl_try_from!(u16);
impl_try_from!(u32);
impl_try_from!(i64);
impl_try_from!(isize);
impl_try_from!(String);
impl_try_from!(crate::Str);
impl_try_from!(Vec<u8>);
impl_try_from!(Arc<[u8]>);
