//! The HTML parser: turns any text into a tree of nodes, the way browsers repair broken markup
//! where that matters for reading. Node 0 is `<html>`, 1 its `<head>` and 2 its `<body>`, which
//! exist whether the source has them or not.

pub(crate) mod entities;
mod tree;

pub(crate) use tree::parse;

pub(crate) type NodeId = u32;

pub(crate) const NONE: NodeId = u32::MAX;
pub(crate) const HTML: NodeId = 0;
pub(crate) const HEAD: NodeId = 1;
pub(crate) const BODY: NodeId = 2;

#[derive(Debug)]
pub(crate) struct Node {
    pub(crate) parent: NodeId,
    pub(crate) first: NodeId,
    pub(crate) last: NodeId,
    pub(crate) previous: NodeId,
    pub(crate) next: NodeId,
    pub(crate) kind: Kind,
}

#[derive(Debug)]
pub(crate) enum Kind {
    Element(Element),
    Text(String),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Element {
    /// Lower case.
    pub(crate) tag: String,
    /// Names are lower case; of repeated names only the first is kept.
    pub(crate) attributes: Vec<(String, String)>,
}

impl Element {
    pub(crate) fn attribute(&self, name: &str) -> Option<&str> {
        let found = self.attributes.iter().find(|(n, _)| n == name)?;
        Some(&found.1)
    }

    pub(crate) fn has_class(&self, class: &str) -> bool {
        self.attribute("class")
            .is_some_and(|all| all.split_ascii_whitespace().any(|c| c == class))
    }
}

#[derive(Debug, Default)]
pub(crate) struct Dom {
    pub(crate) nodes: Vec<Node>,
    /// Whether the page has no document type, which browsers show by the rules of the nineties.
    pub(crate) quirks: bool,
}

impl Dom {
    pub(crate) fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id as usize]
    }

    pub(crate) fn element(&self, id: NodeId) -> Option<&Element> {
        match &self.nodes.get(id as usize)?.kind {
            Kind::Element(element) => Some(element),
            Kind::Text(_) => None,
        }
    }

    pub(crate) fn tag(&self, id: NodeId) -> &str {
        self.element(id).map_or("", |e| &e.tag)
    }

    pub(crate) fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let from = |id: NodeId| (id != NONE).then_some(id);
        std::iter::successors(from(self.node(id).first), move |&c| from(self.node(c).next))
    }

    /// The text of everything in `id`.
    pub(crate) fn text(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.collect_text(id, &mut out);
        out
    }

    fn collect_text(&self, id: NodeId, out: &mut String) {
        match &self.node(id).kind {
            Kind::Text(text) => out.push_str(text),
            Kind::Element(_) => {
                for child in self.children(id) {
                    self.collect_text(child, out);
                }
            }
        }
    }

    fn add(&mut self, kind: Kind) -> NodeId {
        self.nodes.push(Node {
            parent: NONE,
            first: NONE,
            last: NONE,
            previous: NONE,
            next: NONE,
            kind,
        });
        self.nodes.len() as NodeId - 1
    }

    /// Puts the detached node `id` into `parent`, before its child `before` or at the end.
    fn insert(&mut self, parent: NodeId, before: NodeId, id: NodeId) {
        let previous = match before {
            NONE => self.node(parent).last,
            _ => self.node(before).previous,
        };
        let node = &mut self.nodes[id as usize];
        (node.parent, node.previous, node.next) = (parent, previous, before);
        match previous {
            NONE => self.nodes[parent as usize].first = id,
            _ => self.nodes[previous as usize].next = id,
        }
        match before {
            NONE => self.nodes[parent as usize].last = id,
            _ => self.nodes[before as usize].previous = id,
        }
    }
}
