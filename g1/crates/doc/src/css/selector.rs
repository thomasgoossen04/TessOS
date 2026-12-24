//! Selectors: parsing, specificity and matching against the tree. States a page can't be in here
//! (`:hover`, `:focus`, ...) never match.

use crate::html::{Dom, Element, HTML, Kind, NONE, NodeId};

use super::{split_top, value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Whole,
    Before,
    After,
}

#[derive(Debug)]
pub(crate) struct Selector {
    /// From the element itself outward, each with how it relates to the one before it.
    compounds: Vec<(Combinator, Compound)>,
    pub(crate) specificity: u32,
    pub(crate) part: Part,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Combinator {
    Descendant,
    Child,
    Next,
    Later,
}

#[derive(Debug, Default)]
pub(crate) struct Compound {
    pub(crate) tag: Option<String>,
    pub(crate) id: Option<String>,
    pub(crate) classes: Vec<String>,
    tests: Vec<Test>,
}

#[derive(Debug)]
enum Test {
    Attribute {
        name: String,
        operator: u8,
        value: String,
        any_case: bool,
    },
    /// `:nth-child(an+b)` and its relatives.
    Nth {
        a: i32,
        b: i32,
        from_end: bool,
        of_type: bool,
    },
    Is(Vec<Selector>),
    Not(Vec<Selector>),
    Has(Vec<Selector>),
    Root,
    Empty,
    Link,
    Never,
}

const ID: u32 = 1 << 20;
const CLASS: u32 = 1 << 10;

impl Selector {
    /// The selectors of a comma-separated list; ones that make no sense are left out.
    pub(crate) fn parse_list(text: &str) -> Vec<Selector> {
        Selector::parse_nested(text, 0)
    }

    fn parse_nested(text: &str, depth: u32) -> Vec<Selector> {
        if depth > 4 {
            return Vec::new();
        }
        split_top(text, ',')
            .into_iter()
            .filter_map(|s| Parser { rest: s, depth }.selector())
            .collect()
    }

    /// The compound that the element itself has to match.
    pub(crate) fn subject(&self) -> &Compound {
        &self.compounds[0].1
    }

    pub(crate) fn matches(&self, dom: &Dom, id: NodeId) -> bool {
        self.matches_from(dom, id, 0)
    }

    fn matches_from(&self, dom: &Dom, id: NodeId, at: usize) -> bool {
        let Some(element) = dom.element(id) else {
            return false;
        };
        if !self.compounds[at].1.matches(dom, id, element) {
            return false;
        }
        let Some(&(combinator, _)) = self.compounds.get(at + 1) else {
            return true;
        };
        let step = |id: NodeId| match combinator {
            Combinator::Descendant | Combinator::Child => dom.node(id).parent,
            Combinator::Next | Combinator::Later => previous_element(dom, id),
        };
        let mut other = step(id);
        while other != NONE {
            if self.matches_from(dom, other, at + 1) {
                return true;
            }
            if matches!(combinator, Combinator::Child | Combinator::Next) {
                return false;
            }
            other = step(other);
        }
        false
    }
}

fn previous_element(dom: &Dom, id: NodeId) -> NodeId {
    let mut id = dom.node(id).previous;
    while id != NONE && dom.element(id).is_none() {
        id = dom.node(id).previous;
    }
    id
}

impl Compound {
    fn matches(&self, dom: &Dom, id: NodeId, element: &Element) -> bool {
        self.tag.as_ref().is_none_or(|tag| *tag == element.tag)
            && self
                .id
                .as_ref()
                .is_none_or(|own| element.attribute("id") == Some(own))
            && self.classes.iter().all(|class| element.has_class(class))
            && self.tests.iter().all(|test| test.holds(dom, id, element))
    }
}

impl Test {
    fn holds(&self, dom: &Dom, id: NodeId, element: &Element) -> bool {
        match self {
            Test::Attribute {
                name,
                operator,
                value,
                any_case,
            } => element.attribute(name).is_some_and(|actual| {
                if *any_case {
                    let (actual, value) = (actual.to_lowercase(), value.to_lowercase());
                    compare(&actual, *operator, &value)
                } else {
                    compare(actual, *operator, value)
                }
            }),
            Test::Nth {
                a,
                b,
                from_end,
                of_type,
            } => {
                let mut index = 1;
                let step = |id: NodeId| match from_end {
                    true => dom.node(id).next,
                    false => dom.node(id).previous,
                };
                let mut other = step(id);
                while other != NONE {
                    if dom
                        .element(other)
                        .is_some_and(|e| !of_type || e.tag == element.tag)
                    {
                        index += 1;
                    }
                    other = step(other);
                }
                let distance = index - b;
                if *a == 0 {
                    distance == 0
                } else {
                    distance % a == 0 && distance / a >= 0
                }
            }
            Test::Is(any) => any.iter().any(|s| s.matches(dom, id)),
            Test::Not(none) => !none.iter().any(|s| s.matches(dom, id)),
            Test::Has(any) => any.iter().any(|s| has(dom, id, s)),
            Test::Root => id == HTML,
            Test::Empty => dom
                .children(id)
                .all(|c| matches!(&dom.node(c).kind, Kind::Text(t) if t.is_empty())),
            Test::Link => element.tag == "a" && element.attribute("href").is_some(),
            Test::Never => false,
        }
    }
}

fn has(dom: &Dom, id: NodeId, selector: &Selector) -> bool {
    dom.children(id)
        .any(|c| selector.matches(dom, c) || has(dom, c, selector))
}

fn compare(actual: &str, operator: u8, value: &str) -> bool {
    match operator {
        b'=' => actual == value,
        b'~' => actual.split_ascii_whitespace().any(|word| word == value),
        b'|' => actual
            .strip_prefix(value)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('-')),
        b'^' => !value.is_empty() && actual.starts_with(value),
        b'$' => !value.is_empty() && actual.ends_with(value),
        b'*' => !value.is_empty() && actual.contains(value),
        _ => true,
    }
}

struct Parser<'a> {
    rest: &'a str,
    depth: u32,
}

impl Parser<'_> {
    fn selector(mut self) -> Option<Selector> {
        let mut found: Vec<(Combinator, Compound)> = Vec::new();
        let mut specificity = 0;
        let mut part = Part::Whole;
        let mut combinator = Combinator::Descendant;
        loop {
            let compound = self.compound(&mut specificity, &mut part)?;
            found.push((combinator, compound));
            let spaced = self.rest.starts_with(|c: char| c.is_whitespace());
            self.rest = self.rest.trim_start();
            let Some(next) = self.rest.chars().next() else {
                break;
            };
            combinator = match next {
                '>' => Combinator::Child,
                '+' => Combinator::Next,
                '~' => Combinator::Later,
                _ if spaced => Combinator::Descendant,
                _ => return None,
            };
            if combinator != Combinator::Descendant {
                self.rest = self.rest[1..].trim_start();
            }
        }
        // Each combinator is stored with the compound on its left, which is matched after it.
        let mut combinators: Vec<Combinator> = found.iter().map(|c| c.0).collect();
        combinators.rotate_left(1);
        let compounds = found
            .into_iter()
            .zip(combinators)
            .map(|((_, compound), combinator)| (combinator, compound))
            .rev()
            .collect();
        Some(Selector {
            compounds,
            specificity,
            part,
        })
    }

    fn name(&mut self) -> Option<String> {
        let mut out = String::new();
        let mut chars = self.rest.char_indices();
        let mut end = self.rest.len();
        while let Some((i, c)) = chars.next() {
            match c {
                '\\' => {
                    let digits: String = self.rest[i + 1..]
                        .chars()
                        .take_while(char::is_ascii_hexdigit)
                        .take(6)
                        .collect();
                    if digits.is_empty() {
                        out.extend(chars.next().map(|(_, c)| c));
                        continue;
                    }
                    let code = u32::from_str_radix(&digits, 16).unwrap_or(0);
                    out.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
                    let spaced = self.rest[i + 1 + digits.len()..].starts_with(' ');
                    for _ in 0..digits.len() + usize::from(spaced) {
                        chars.next();
                    }
                }
                _ if c.is_alphanumeric() || matches!(c, '-' | '_') || !c.is_ascii() => out.push(c),
                _ => {
                    end = i;
                    break;
                }
            }
        }
        self.rest = &self.rest[end..];
        (!out.is_empty()).then_some(out)
    }

    fn compound(&mut self, specificity: &mut u32, part: &mut Part) -> Option<Compound> {
        let mut compound = Compound::default();
        let start = self.rest.len();
        if let Some(rest) = self.rest.strip_prefix('*') {
            self.rest = rest;
        } else if self
            .rest
            .starts_with(|c: char| c.is_alphabetic() || matches!(c, '_' | '\\' | '-'))
        {
            compound.tag = Some(self.name()?.to_lowercase());
            *specificity += 1;
        }
        while let Some(c) = self.rest.chars().next() {
            match c {
                '#' => {
                    self.rest = &self.rest[1..];
                    compound.id = Some(self.name()?);
                    *specificity += ID;
                }
                '.' => {
                    self.rest = &self.rest[1..];
                    compound.classes.push(self.name()?);
                    *specificity += CLASS;
                }
                '[' => {
                    let end = self.rest.find(']')?;
                    let test = attribute_test(&self.rest[1..end])?;
                    self.rest = &self.rest[end + 1..];
                    compound.tests.push(test);
                    *specificity += CLASS;
                }
                ':' => self.pseudo(&mut compound, specificity, part)?,
                _ => break,
            }
        }
        (self.rest.len() < start).then_some(compound)
    }

    fn pseudo(
        &mut self,
        compound: &mut Compound,
        specificity: &mut u32,
        part: &mut Part,
    ) -> Option<()> {
        let element = self.rest.starts_with("::");
        self.rest = self.rest.trim_start_matches(':');
        let name = self.name()?.to_ascii_lowercase();
        let mut argument = "";
        if let Some(inner) = self.rest.strip_prefix('(') {
            let end = closing(inner)?;
            argument = inner[..end].trim();
            self.rest = &inner[end + 1..];
        }
        match name.as_str() {
            "before" | "after" => {
                *part = if name == "before" {
                    Part::Before
                } else {
                    Part::After
                };
                *specificity += 1;
                return Some(());
            }
            _ if element => return None,
            _ => {}
        }
        let nth = |argument: &str, from_end, of_type| {
            let (a, b) = nth(argument)?;
            Some(Test::Nth {
                a,
                b,
                from_end,
                of_type,
            })
        };
        let list = |s: &Self| Selector::parse_nested(argument, s.depth + 1);
        let most = |list: &[Selector]| list.iter().map(|s| s.specificity).max().unwrap_or(0);
        let tests = match name.as_str() {
            "first-child" => vec![nth("1", false, false)?],
            "last-child" => vec![nth("1", true, false)?],
            "only-child" => vec![nth("1", false, false)?, nth("1", true, false)?],
            "first-of-type" => vec![nth("1", false, true)?],
            "last-of-type" => vec![nth("1", true, true)?],
            "only-of-type" => vec![nth("1", false, true)?, nth("1", true, true)?],
            "nth-child" => vec![nth(argument, false, false)?],
            "nth-last-child" => vec![nth(argument, true, false)?],
            "nth-of-type" => vec![nth(argument, false, true)?],
            "nth-last-of-type" => vec![nth(argument, true, true)?],
            "root" => vec![Test::Root],
            "empty" => vec![Test::Empty],
            "link" | "any-link" => vec![Test::Link],
            "checked" => vec![attribute_test("checked")?],
            "disabled" => vec![attribute_test("disabled")?],
            "enabled" => vec![Test::Not(Selector::parse_list("[disabled]"))],
            "is" | "matches" | "where" | "-webkit-any" => {
                let list = list(self);
                if name != "where" {
                    *specificity += most(&list);
                }
                compound.tests.push(Test::Is(list));
                return Some(());
            }
            "not" => {
                let list = list(self);
                *specificity += most(&list);
                compound.tests.push(Test::Not(list));
                return Some(());
            }
            "has" => {
                let list = list(self);
                *specificity += most(&list);
                compound.tests.push(Test::Has(list));
                return Some(());
            }
            _ => vec![Test::Never],
        };
        compound.tests.extend(tests);
        *specificity += CLASS;
        Some(())
    }
}

fn closing(text: &str) -> Option<usize> {
    let mut depth = 0;
    text.bytes().position(|b| {
        match b {
            b'(' => depth += 1,
            b')' if depth == 0 => return true,
            b')' => depth -= 1,
            _ => {}
        }
        false
    })
}

fn attribute_test(inner: &str) -> Option<Test> {
    let Some(at) = inner.find('=') else {
        return Some(Test::Attribute {
            name: inner.trim().to_ascii_lowercase(),
            operator: 0,
            value: String::new(),
            any_case: false,
        });
    };
    let before = inner[..at].trim_end();
    let last = *before.as_bytes().last()?;
    let (name, operator) = if matches!(last, b'~' | b'|' | b'^' | b'$' | b'*') {
        (&before[..before.len() - 1], last)
    } else {
        (before, b'=')
    };
    let value = inner[at + 1..].trim();
    let (value, any_case) = match value.strip_suffix(" i") {
        Some(value) => (value.trim_end(), true),
        None => (value, false),
    };
    Some(Test::Attribute {
        name: name.trim().to_ascii_lowercase(),
        operator,
        value: value::unquote(value),
        any_case,
    })
}

/// `2n+1`, `odd`, `-n + 3` or `4` as `(a, b)`.
fn nth(text: &str) -> Option<(i32, i32)> {
    let text: String = text
        .to_ascii_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    match text.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    let Some((a, b)) = text.split_once('n') else {
        return Some((0, text.parse().ok()?));
    };
    let a = match a {
        "" | "+" => 1,
        "-" => -1,
        _ => a.parse().ok()?,
    };
    let b = if b.is_empty() { 0 } else { b.parse().ok()? };
    Some((a, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::parse;

    /// The ids of the elements `selector` matches, in document order.
    fn select(source: &str, selector: &str) -> String {
        let dom = parse(source);
        let list = Selector::parse_list(selector);
        let ids = 0..dom.nodes.len() as NodeId;
        ids.filter(|&id| list.iter().any(|s| s.matches(&dom, id)))
            .filter_map(|id| dom.element(id)?.attribute("id").map(str::to_owned))
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn matches_combinators_and_attributes() {
        let page = "<div id=a class='x y'><p id=b lang=en-GB><i id=c></i></p><p id=d></p>\
                    <a id=e href='http://z/f.PDF'></a></div>";
        for (selector, ids) in [
            ("p", "b d"),
            ("div p", "b d"),
            ("div > i", ""),
            ("div i, #d", "c d"),
            (".x.y > p", "b d"),
            ("p + p", "d"),
            ("p ~ a", "e"),
            ("b ~ a, #a>p>i", "c"),
            ("[href]", "e"),
            ("[href^=http][href$='.pdf' i]", "e"),
            ("[lang|=en]", "b"),
            ("div *:not(p)", "c e"),
            (":is(i, a)", "c e"),
            ("p:has(i)", "b"),
            ("a:link", "e"),
            ("a:hover, p::selection", ""),
            ("BODY > div", "a"),
        ] {
            assert_eq!(select(page, selector), ids, "{selector}");
        }
    }

    #[test]
    fn counts_children() {
        let list = "<ul><li id=1><li id=2><li id=3><li id=4><li id=5></ul>";
        for (selector, ids) in [
            ("li:first-child", "1"),
            ("li:last-child", "5"),
            ("li:nth-child(odd)", "1 3 5"),
            ("li:nth-child(2n)", "2 4"),
            ("li:nth-child(-n + 2)", "1 2"),
            ("li:nth-last-child(2)", "4"),
            ("li:nth-of-type(3)", "3"),
            ("li:not(:first-child):not(:last-child)", "2 3 4"),
        ] {
            assert_eq!(select(list, selector), ids, "{selector}");
        }
    }

    #[test]
    fn weighs_selectors() {
        let weight = |s: &str| Selector::parse_list(s)[0].specificity;
        assert!(weight("#a") > weight(".a.b.c"));
        assert!(weight(".a") > weight("ul li a"));
        assert_eq!(weight(":where(#a) p"), weight("p"));
        assert_eq!(weight("p:not(.a)"), weight("p.a"));
    }

    #[test]
    fn unescapes_names() {
        assert_eq!(select("<p id=a class='md:w-1/2'>", r".md\:w-1\/2"), "a");
        assert_eq!(select("<p id=a class='1x'>", r".\31 x"), "a");
    }
}
