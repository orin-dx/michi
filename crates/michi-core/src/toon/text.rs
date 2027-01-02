use std::borrow::{Borrow, Cow};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;

use compact_str::CompactString;

/// An immutable UTF-8 string, the content of [`Value::Str`](super::Value::Str).
///
/// A string of up to 24 bytes is stored inline, with no heap allocation, which covers most list cells. The storage is
/// private, so it can change without a breaking release.
///
/// `Text` reads like a `&str`: it derefs to `str`, compares, hashes and orders like one, and `Display` and `Debug`
/// write what the `str` would. With the `serde` feature it serializes as a plain JSON string, and with `schemars` its
/// schema is `{"type": "string"}`.
///
/// ```
/// use michi_core::toon::{Text, Value};
///
/// let text = Text::from("open");
/// assert_eq!(text, "open");
/// assert_eq!(text.len(), 4); // `str` methods through `Deref`
/// assert_eq!(Value::Str(text), Value::from("open"));
/// ```
#[derive(Clone, Default)]
pub struct Text(CompactString);

impl Text {
    /// The string as a `&str`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// The string as an owned `String`, reusing the heap buffer when the text has one.
    #[must_use]
    pub fn into_string(self) -> String {
        self.0.into_string()
    }

    /// Whether the string lives on the heap rather than inline: what it costs beyond its own size.
    #[cfg(any(feature = "napi", test))]
    pub(crate) fn is_heap_allocated(&self) -> bool {
        self.0.is_heap_allocated()
    }

    /// Wrap storage built inside michi, e.g. by `format_compact!`.
    pub(crate) fn from_compact(s: CompactString) -> Self {
        Self(s)
    }
}

impl Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for Text {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl Borrow<str> for Text {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.as_str(), f)
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

// Eq, Hash and Ord go through `str` so they agree with `Borrow<str>`, which maps and sets keyed by `Text` rely on.
impl PartialEq for Text {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for Text {}

impl Hash for Text {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl PartialOrd for Text {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Text {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<String> for Text {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other.as_str()
    }
}

impl PartialEq<Text> for str {
    fn eq(&self, other: &Text) -> bool {
        self == other.as_str()
    }
}

impl PartialEq<Text> for &str {
    fn eq(&self, other: &Text) -> bool {
        *self == other.as_str()
    }
}

impl From<&str> for Text {
    fn from(s: &str) -> Self {
        Self(CompactString::new(s))
    }
}

impl From<&String> for Text {
    fn from(s: &String) -> Self {
        Self(CompactString::new(s))
    }
}

impl From<String> for Text {
    /// Keeps the `String`'s heap buffer when the string is too long to store inline.
    fn from(s: String) -> Self {
        Self(CompactString::from(s))
    }
}

impl From<Box<str>> for Text {
    fn from(s: Box<str>) -> Self {
        Self(CompactString::from(s))
    }
}

impl From<Cow<'_, str>> for Text {
    fn from(s: Cow<'_, str>) -> Self {
        Self(CompactString::from(s))
    }
}

impl From<Text> for String {
    fn from(t: Text) -> Self {
        t.into_string()
    }
}

#[cfg(feature = "serde")]
#[cfg_attr(docsrs, doc(cfg(feature = "serde")))]
impl serde::Serialize for Text {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[cfg(feature = "serde")]
#[cfg_attr(docsrs, doc(cfg(feature = "serde")))]
impl<'de> serde::Deserialize<'de> for Text {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        CompactString::deserialize(deserializer).map(Self)
    }
}

// The same schema as `String`, inlined, so a `Value` schema is unchanged by the wrapper.
#[cfg(feature = "schemars")]
#[cfg_attr(docsrs, doc(cfg(feature = "schemars")))]
impl schemars::JsonSchema for Text {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        <String as schemars::JsonSchema>::schema_name()
    }

    fn schema_id() -> Cow<'static, str> {
        <String as schemars::JsonSchema>::schema_id()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        <String as schemars::JsonSchema>::json_schema(generator)
    }
}

#[cfg(test)]
mod tests {
    use super::Text;
    use std::collections::BTreeMap;

    #[test]
    fn conversions_keep_the_string() {
        let long = "a string well past the twenty-four inline bytes";
        for s in ["", "open", long] {
            assert_eq!(Text::from(s).as_str(), s);
            assert_eq!(Text::from(s.to_string()).as_str(), s);
            assert_eq!(Text::from(&s.to_string()).as_str(), s);
            assert_eq!(Text::from(Box::<str>::from(s)).as_str(), s);
            assert_eq!(Text::from(std::borrow::Cow::Borrowed(s)).as_str(), s);
            assert_eq!(Text::from(std::borrow::Cow::<str>::Owned(s.to_string())).as_str(), s);
            assert_eq!(Text::from(s).into_string(), s);
            assert_eq!(String::from(Text::from(s)), s);
            assert_eq!(&*Text::from(s), s);
            assert_eq!(Text::from(s).as_ref() as &str, s);
        }
        assert!(!Text::from("open").is_heap_allocated());
        assert!(Text::from(long).is_heap_allocated());
    }

    #[test]
    fn reads_like_a_str() {
        let t = Text::from("say \"hi\"");
        assert_eq!(t.to_string(), "say \"hi\"");
        assert_eq!(format!("{t:?}"), format!("{:?}", "say \"hi\""));
        assert_eq!(format!("{t:>10}"), format!("{:>10}", "say \"hi\""));
        let owned = String::from("say \"hi\"");
        assert!(t == "say \"hi\"" && "say \"hi\"" == t && t == *"say \"hi\"" && *"say \"hi\"" == t && t == owned);
        let (a, b) = (Text::from("a"), Text::from("b"));
        assert!(a < b);
        assert_eq!(Text::default(), "");

        // `Borrow<str>` lets a map keyed by `Text` be read with a `&str`.
        let map = BTreeMap::from([(Text::from("k"), 1)]);
        assert_eq!(map.get("k"), Some(&1));
        let set = std::collections::HashSet::from([Text::from("k")]);
        assert!(set.contains("k"));
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serializes_as_a_plain_string() {
        let t = Text::from("x\ny");
        let json = serde_json::to_string(&t).expect("serialize");
        assert_eq!(json, r#""x\ny""#);
        let back: Text = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, t);
        assert!(serde_json::from_str::<Text>("1").is_err());
    }

    #[cfg(feature = "schemars")]
    #[test]
    fn schema_is_a_plain_string() {
        let schema = serde_json::to_value(schemars::schema_for!(Text)).expect("schema");
        assert_eq!(schema.get("type"), Some(&serde_json::json!("string")));
        assert_eq!(schema.as_object().map(|o| o.len()), Some(3), "only $schema, title and type: {schema}");
    }
}
