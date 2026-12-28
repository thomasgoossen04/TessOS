//! Pluggable provider trait, query routing and registry.
//!
//! Adding a new provider requires implementing [`Provider`] and registering it with [`Registry`],
//! without modifying any existing provider.

use crate::config::SearchConfig;
use crate::match_score;
use g1::uic::{UiIcon, tr};

/// One candidate returned by a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultItem {
    /// Owning provider id (matches `Provider::id`).
    pub provider_id: String,
    /// Short badge text shown on the right of the row.
    pub badge: String,
    /// Primary label shown in the row.
    pub title: String,
    /// Secondary detail (path, description, command, workspace).
    pub subtitle: String,
    /// Provider-defined payload used by `Provider::execute`.
    pub payload: String,
    /// Icon rendered on the left of the row.
    pub icon: UiIcon,
    /// Optional XDG icon name, absolute icon path or window class for rasterized app icons.
    pub icon_name: Option<String>,
    /// Match quality score (higher ranks first).
    pub score: i32,
}

/// What the spotlight UI should do after executing a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Close the spotlight overlay.
    Close,
    /// Copy text to the clipboard and close the spotlight overlay.
    CopyAndClose(String),
    /// Replace the input text and keep spotlight open (e.g. completing a `/prefix`).
    SetQuery(String),
    /// Keep spotlight open and show a brief status message.
    Message(String),
}

/// Parsed user input, splitting optional `/prefix`, `=` (calc) or `>` (command) routing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedQuery {
    /// Active provider prefix if the user targeted one explicitly.
    pub prefix: Option<String>,
    /// True when the user typed `/` (alone or partially) to browse provider prefixes.
    pub listing_prefixes: bool,
    /// Remaining search text after the prefix.
    pub text: String,
}

impl ParsedQuery {
    /// Parses raw input text into routing information.
    pub fn parse(raw: &str) -> ParsedQuery {
        let trimmed = raw.trim_start();
        if let Some(rest) = trimmed.strip_prefix('/') {
            if let Some((head, tail)) = rest.split_once(char::is_whitespace) {
                let prefix = head.trim().to_ascii_lowercase();
                if prefix.is_empty() {
                    return ParsedQuery {
                        prefix: None,
                        listing_prefixes: true,
                        text: tail.trim_start().into(),
                    };
                }
                return ParsedQuery {
                    prefix: Some(prefix),
                    listing_prefixes: false,
                    text: tail.trim_start().into(),
                };
            }
            let head = rest.trim().to_ascii_lowercase();
            return ParsedQuery {
                prefix: (!head.is_empty()).then_some(head.clone()),
                listing_prefixes: true,
                text: head,
            };
        }
        if let Some(rest) = trimmed.strip_prefix('=') {
            return ParsedQuery {
                prefix: Some("calc".into()),
                listing_prefixes: false,
                text: rest.trim_start().into(),
            };
        }
        if let Some(rest) = trimmed.strip_prefix('>') {
            return ParsedQuery {
                prefix: Some("cmd".into()),
                listing_prefixes: false,
                text: rest.trim_start().into(),
            };
        }
        ParsedQuery {
            prefix: None,
            listing_prefixes: false,
            text: trimmed.into(),
        }
    }
}

/// Summary of a registered provider shown in `/` prefix discovery and header pills.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderMeta {
    pub id: String,
    pub label: String,
    pub prefix: Option<String>,
    pub aliases: Vec<String>,
    pub icon: UiIcon,
    pub global: bool,
}

/// A search source plugged into [`Registry`].
pub trait Provider: Send + Sync {
    /// Stable identifier used in `search.conf` (e.g. `"apps"`, `"files"`).
    fn id(&self) -> &str;
    /// Human-readable name (e.g. `"Applications"`, `"Calculator"`).
    fn label(&self) -> &str;
    /// Translated human-readable name shown in the interface.
    fn translated_label(&self) -> String {
        self.label().to_owned()
    }
    /// Primary `/prefix` that focuses this provider.
    fn prefix(&self) -> Option<&str> {
        Some(self.id())
    }
    /// Additional `/prefix` aliases routed to this provider (e.g. `claude`, `agy`).
    fn aliases(&self) -> Vec<String> {
        Vec::new()
    }
    /// Whether this provider participates in unprefixed global searches.
    fn global(&self) -> bool {
        true
    }
    /// Default icon for this provider.
    fn icon(&self) -> UiIcon;
    /// Priority bias added to scores in global search.
    fn priority(&self) -> i32 {
        0
    }
    /// Searches for `query`, optionally targeted via `active_prefix`, returning up to `limit` items.
    fn search(&self, query: &str, active_prefix: Option<&str>, limit: usize) -> Vec<ResultItem>;
    /// Runs the selected item. `secondary` is true on Shift+Enter.
    fn execute(&self, item: &ResultItem, secondary: bool) -> Result<Outcome, String>;
}

const PREFIX_PROVIDER_ID: &str = "__prefix__";

/// Holds the active providers and routes searches and executions across them.
#[derive(Default)]
pub struct Registry {
    providers: Vec<Box<dyn Provider>>,
}

impl Registry {
    pub fn new() -> Registry {
        Registry::default()
    }

    /// Registers a provider without touching any other provider.
    pub fn register(&mut self, provider: Box<dyn Provider>) {
        self.providers.push(provider);
    }

    /// Removes a provider by id, returning whether it was present.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.providers.len();
        self.providers.retain(|p| p.id() != id);
        self.providers.len() != before
    }

    /// Applies ordering and enable/disable rules from `config`.
    pub fn apply_config(&mut self, config: &SearchConfig) {
        self.providers.retain(|p| config.is_enabled(p.id()));
        self.providers.sort_by_key(|p| {
            config
                .providers
                .iter()
                .position(|id| id == p.id())
                .unwrap_or(usize::MAX)
        });
    }

    /// Metadata of all currently active providers.
    pub fn metadata(&self) -> Vec<ProviderMeta> {
        self.providers
            .iter()
            .map(|p| ProviderMeta {
                id: p.id().into(),
                label: p.translated_label(),
                prefix: p.prefix().map(ToOwned::to_owned),
                aliases: p.aliases(),
                icon: p.icon(),
                global: p.global(),
            })
            .collect()
    }

    /// Finds the first provider matching `prefix` (either primary prefix or alias).
    pub fn provider_for_prefix(&self, prefix: &str) -> Option<&dyn Provider> {
        self.providers
            .iter()
            .find(|p| {
                p.prefix().is_some_and(|pr| pr.eq_ignore_ascii_case(prefix))
                    || p.aliases().iter().any(|a| a.eq_ignore_ascii_case(prefix))
            })
            .map(AsRef::as_ref)
    }

    /// Searches across active providers and returns ranked results up to `limit`.
    pub fn search(&self, raw_query: &str, limit: usize) -> Vec<ResultItem> {
        let parsed = ParsedQuery::parse(raw_query);

        // Exact `/prefix` without trailing space still runs that provider directly when matched.
        if let Some(prefix) = &parsed.prefix
            && let Some(provider) = self.provider_for_prefix(prefix)
        {
            let query = if parsed.listing_prefixes {
                ""
            } else {
                &parsed.text
            };
            let mut items = provider.search(query, Some(prefix), limit);
            items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
            items.truncate(limit);
            return items;
        }

        if parsed.listing_prefixes {
            return self.search_prefixes(&parsed.text, limit);
        }

        let mut all = Vec::new();
        for provider in &self.providers {
            if !provider.global() {
                continue;
            }
            let bias = provider.priority();
            for mut item in provider.search(&parsed.text, None, limit) {
                item.score = item.score.saturating_add(bias);
                all.push(item);
            }
        }
        all.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
        all.truncate(limit);
        all
    }

    fn search_prefixes(&self, filter: &str, limit: usize) -> Vec<ResultItem> {
        let mut items = Vec::new();
        for provider in &self.providers {
            let mut prefixes = Vec::new();
            if let Some(p) = provider.prefix() {
                prefixes.push(p.to_owned());
            }
            prefixes.extend(provider.aliases());
            let label = provider.translated_label();
            for prefix in prefixes {
                let display = format!("/{prefix}");
                if let Some(s) =
                    match_score::score_fields(filter, &prefix, &[&label, provider.label()])
                {
                    items.push(ResultItem {
                        provider_id: PREFIX_PROVIDER_ID.into(),
                        badge: tr!("Provider"),
                        title: display,
                        subtitle: label.clone(),
                        payload: format!("/{prefix} "),
                        icon: provider.icon(),
                        icon_name: None,
                        score: s,
                    });
                }
            }
        }
        items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
        items.truncate(limit);
        items
    }

    /// Executes `item` via its owning provider.
    pub fn execute(&self, item: &ResultItem, secondary: bool) -> Result<Outcome, String> {
        if item.provider_id == PREFIX_PROVIDER_ID {
            return Ok(Outcome::SetQuery(item.payload.clone()));
        }
        let provider = self
            .providers
            .iter()
            .find(|p| p.id() == item.provider_id)
            .ok_or_else(|| tr!("provider `{id}` is not registered", id = item.provider_id))?;
        provider.execute(item, secondary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DummyProvider {
        id: &'static str,
        prefix: &'static str,
        global: bool,
    }

    impl Provider for DummyProvider {
        fn id(&self) -> &str {
            self.id
        }
        fn label(&self) -> &str {
            self.id
        }
        fn prefix(&self) -> Option<&str> {
            Some(self.prefix)
        }
        fn global(&self) -> bool {
            self.global
        }
        fn icon(&self) -> UiIcon {
            UiIcon::Search
        }
        fn search(
            &self,
            query: &str,
            _active_prefix: Option<&str>,
            _limit: usize,
        ) -> Vec<ResultItem> {
            vec![ResultItem {
                provider_id: self.id.into(),
                badge: self.id.into(),
                title: format!("{}:{query}", self.id),
                subtitle: String::new(),
                payload: query.into(),
                icon: self.icon(),
                icon_name: None,
                score: 500,
            }]
        }
        fn execute(&self, item: &ResultItem, _secondary: bool) -> Result<Outcome, String> {
            Ok(Outcome::Message(format!("ran:{}", item.payload)))
        }
    }

    #[test]
    fn adding_and_removing_providers_is_isolated() {
        let mut reg = Registry::new();
        reg.register(Box::new(DummyProvider {
            id: "alpha",
            prefix: "a",
            global: true,
        }));
        reg.register(Box::new(DummyProvider {
            id: "beta",
            prefix: "b",
            global: false,
        }));

        let global = reg.search("hello", 10);
        assert_eq!(global.len(), 1);
        assert_eq!(global[0].provider_id, "alpha");

        let prefixed = reg.search("/b world", 10);
        assert_eq!(prefixed.len(), 1);
        assert_eq!(prefixed[0].provider_id, "beta");
        assert_eq!(prefixed[0].title, "beta:world");
        assert_eq!(
            reg.execute(&prefixed[0], false),
            Ok(Outcome::Message("ran:world".into()))
        );

        assert!(reg.remove("alpha"));
        assert!(reg.search("hello", 10).is_empty());
    }

    #[test]
    fn slash_lists_and_completes_provider_prefixes() {
        let mut reg = Registry::new();
        reg.register(Box::new(DummyProvider {
            id: "alpha",
            prefix: "apps",
            global: true,
        }));
        let list = reg.search("/", 10);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "/apps");
        assert_eq!(
            reg.execute(&list[0], false),
            Ok(Outcome::SetQuery("/apps ".into()))
        );
    }

    #[test]
    fn parses_prefix_and_shorthand_queries() {
        assert_eq!(
            ParsedQuery::parse("= 2 + 2"),
            ParsedQuery {
                prefix: Some("calc".into()),
                listing_prefixes: false,
                text: "2 + 2".into(),
            }
        );
        assert_eq!(
            ParsedQuery::parse(">ls -la"),
            ParsedQuery {
                prefix: Some("cmd".into()),
                listing_prefixes: false,
                text: "ls -la".into(),
            }
        );
        assert_eq!(
            ParsedQuery::parse("/claude tess"),
            ParsedQuery {
                prefix: Some("claude".into()),
                listing_prefixes: false,
                text: "tess".into(),
            }
        );
    }
}
