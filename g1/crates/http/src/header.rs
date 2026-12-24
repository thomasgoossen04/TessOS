//! Ordered, ASCII case-insensitive HTTP header collection.

/// HTTP header pairs stored in insertion order with lowercase names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Headers {
    entries: Vec<(String, String)>,
}

impl Headers {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces all existing entries matching `name` with a single `(name, value)` entry.
    pub fn set(&mut self, name: impl AsRef<str>, value: impl Into<String>) {
        self.set_inner(name.as_ref(), value.into());
    }

    fn set_inner(&mut self, name: &str, value: String) {
        let key = name.to_ascii_lowercase();
        self.entries.retain(|(k, _)| k != &key);
        self.entries.push((key, value));
    }

    /// Appends a `(name, value)` entry without removing existing entries of the same name.
    pub fn append(&mut self, name: impl AsRef<str>, value: impl Into<String>) {
        self.append_inner(name.as_ref(), value.into());
    }

    fn append_inner(&mut self, name: &str, value: String) {
        self.entries.push((name.to_ascii_lowercase(), value));
    }

    /// Returns the first value matching `name` (case-insensitive).
    pub fn get(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Returns every value matching `name` (case-insensitive) in insertion order.
    pub fn get_all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.entries
            .iter()
            .filter(move |(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    pub fn remove(&mut self, name: &str) {
        self.entries.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::Headers;

    #[test]
    fn lookup_is_case_insensitive_and_set_replaces() {
        let mut headers = Headers::new();
        headers.append("Set-Cookie", "a=1");
        headers.append("set-cookie", "b=2");
        assert_eq!(headers.get("SET-COOKIE"), Some("a=1"));
        let all: Vec<_> = headers.get_all("Set-Cookie").collect();
        assert_eq!(all, vec!["a=1", "b=2"]);

        headers.set("SET-COOKIE", "c=3");
        let all: Vec<_> = headers.get_all("set-cookie").collect();
        assert_eq!(all, vec!["c=3"]);
    }
}
