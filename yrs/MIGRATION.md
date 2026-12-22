# Migration

This document describes the public API migration process.

## `yrs` v0.28.2 to v0.30.0

- `Doc` is no longer `Clone`, heap-allocated or using internal mutation by default. Mutating operations require `&mut 
Doc`, including `Doc::transact_mut`.
- `Transaction` and `TransactionMut` have been merged into a single `Transaction`, that can be obtained via
  `Doc::transact` (for read-only transactions) or `Doc::transact_mut` (for read-write transactions). Traits like
  `WriteTxn`, `ReadTxn`, `Transact` and `AsyncTransact` have been removed.
- Internal `Branch`-like types have been renamed to `Node`.
- `MapRef`, `ArrayRef`, `TextRef`, `XmlFragmentRef`, `XmlTextRef`, `XmlElementRef`, `XmlHookRef` and `WeakRef` have been
  removed. Use `NodeID` to describe logical node identity, and `NodeRef` to get an operable node instance in context of
  specific transaction. `NodeRef` can be obtained via `Transaction::node` or `Transaction::node_mut`: it's also scoped
  to transaction lifetime and its methods don't require transaction param.
- `TextRef` API:
    - `TextRef::get_string` -> `NodeRef::to_string`
    - `TextRef::len` -> `NodeRef::len`
    - `TextRef::insert` -> `NodeRef::insert_text`
    - `TextRef::insert_with_attributes` -> `NodeRef::insert_text_fmts`
    - `TextRef::insert_embed` -> `NodeRef::insert`
    - `TextRef::insert_embed_with_attributes` -> `NodeRef::apply_delta` with `Delta::retain`+`Delta::insert_fmt_with`
    - `TextRef::push` -> `NodeRef::push_text`
    - `TextRef::remove_range` -> `NodeRef::remove`
    - `TextRef::format` -> `NodeRef::format`
    - `TextRef::apply_delta` -> `NodeRef::apply_delta`
    - `TextRef::sticky_index` -> `NodeRef::sticky_index`
    - `TextRef::diff` -> `Transaction::delta(node, deep: true)`
    - `TextRef::diff_range` -> `NodeRef::formatted` with `SnapshotFormatter` as a parameter, followed by
      `Formatted::delta`
- `XmlTextRef` API:
    - `XmlTextRef::get_string` -> `format!("{:#}", node)` (`:#` alternate formatting specifier is used to get the text
      content with XML formatting)
- `ArrayRef` API (and `XmlElementRef`/`XmlFragmentRef` children API):
    - `ArrayRef::get` -> `NodeRef::get`
    - `ArrayRef::insert` -> `NodeRef::insert`
    - `ArrayRef::insert_range` -> `NodeRef::insert_range`
    - `ArrayRef::push_front` -> `NodeRef::push_front`
    - `ArrayRef::push_back` -> `NodeRef::push_back`
    - `ArrayRef::remove` -> `NodeRef::remove`
    - `ArrayRef::len` -> `NodeRef::len`
    - `ArrayRef::iter` -> `NodeRef::iter`
    - `ArrayRef::sticky_index` -> `NodeRef::sticky_index`
    - `ArrayRef::to_json` -> `NodeRef::to_json`, then `"children"` field
    - `ArrayRef::remove_range` -> `NodeRef::remove`
    - `ArrayRef::get_as` -> `NodeRef::get`, then deserialize conversion
    - materialize slice of children within given range -> `NodeRef::range`
    - remove children matching predicate -> `NodeRef::remove_filter`
- `MapRef` API (and `XmlElementRef`/`XmlTextRef` attributes API) is referred to as `attrs` in `NodeRef`:
    - `MapRef::get` -> `NodeRef::attr`
    - `MapRef::insert` -> `NodeRef::insert_attr`
    - `MapRef::remove` -> `NodeRef::remove_attr`
    - `MapRef::clear` -> `NodeRef::clear_attrs`
    - `MapRef::iter` -> `NodeRef::attrs`
    - `MapRef::keys` -> `NodeRef::attr_keys`
    - `MapRef::to_json` -> `NodeRef::to_json`, then `"attrs"` field
    - `MapRef::values` -> `NodeRef::attr_values`
    - `MapRef::len` -> `NodeRef::attr_len`
    - `MapRef::get_as` -> `NodeRef::attr`, then deserialize conversion
    - `MapRef::try_update` -> not present yet
    - `MapRef::get_or_init` -> not present yet
- `TextRef::observe`,`ArrayRef::observe`, `MapRef::observe`, `XmlElementRef::observe`, `XmlFragmentRef::observe`,
  `XmlTextRef::observe` and their `observe_deep` variants no longer use callbacks - all event types have been removed
  as well. Their changes can now be obtained in delta format via `Transaction::delta` (for both shallow and deep
  variants) or via custom `Reporter` trait API implementation.
- `Awareness` have been remade into trait, which can be implemented by user code. The default implementation is
  `AwarenessMap`.
- Removed types: `WriteTxn`, `ReadTxn`, `Observer`, `Observable`, `AtomicRef` (together with the `atomic` module).
- Removed `SharedRef`, `RootRef`, `GetString`, `ToJson` and `IndexedSequence` traits and `Text`, `Array`, `Map`, `Xml`,
  `XmlFragment` types. All their methods are now part of standard `NodeRef` API.
- All `Prelim`-related types are now removed. Use `In` and `Delta<In>` instead.
- `Diff` and `Delta` types have been unified into `Delta<In>`/`Delta<Out>`.