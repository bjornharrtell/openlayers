//! Minimal XML tree on top of quick-xml, shared by the KML and GPX formats.
//! Namespaces are ignored: element and attribute names are local names.
use crate::{Error, Result};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use quick_xml::XmlVersion;

#[derive(Debug, Clone, Default)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone)]
pub enum Node {
    Element(Element),
    Text(String),
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
    /// Child elements in document order.
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        })
    }
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.name == name)
    }
    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.elements().filter(move |e| e.name == name)
    }
    /// All descendant text, concatenated.
    pub fn text(&self) -> String {
        let mut s = String::new();
        self.collect_text(&mut s);
        s
    }
    fn collect_text(&self, out: &mut String) {
        for n in &self.children {
            match n {
                Node::Text(t) => out.push_str(t),
                Node::Element(e) => e.collect_text(out),
            }
        }
    }
    /// Text of the first child named `name`, trimmed.
    pub fn child_text(&self, name: &str) -> Option<String> {
        self.child(name).map(|c| c.text().trim().to_string())
    }
}

fn start(e: &BytesStart<'_>) -> Result<Element> {
    let mut el = Element {
        name: String::from_utf8_lossy(e.local_name().as_ref().as_bytes()).into_owned(),
        ..Default::default()
    };
    for a in e.attributes() {
        let a = a.map_err(|e| Error(e.to_string()))?;
        let v = a
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|e| Error(e.to_string()))?;
        let key = a.key.local_name();
        el.attrs.push((key.as_ref().to_string(), v.into_owned()));
    }
    Ok(el)
}

/// Parse a document into its root element.
pub fn parse(s: &str) -> Result<Element> {
    let mut reader = Reader::from_str(s);
    let mut stack: Vec<Element> = Vec::new();
    let mut root: Option<Element> = None;
    let push = |stack: &mut Vec<Element>, root: &mut Option<Element>, el: Element| match stack
        .last_mut()
    {
        Some(p) => p.children.push(Node::Element(el)),
        None => {
            if root.is_none() {
                *root = Some(el);
            }
        }
    };
    let add_text = |stack: &mut Vec<Element>, t: &str| {
        if let Some(p) = stack.last_mut() {
            match p.children.last_mut() {
                Some(Node::Text(prev)) => prev.push_str(t),
                _ => p.children.push(Node::Text(t.to_string())),
            }
        }
    };
    loop {
        match reader.read_event().map_err(|e| Error(e.to_string()))? {
            Event::Start(e) => stack.push(start(&e)?),
            Event::Empty(e) => {
                let el = start(&e)?;
                push(&mut stack, &mut root, el);
            }
            Event::End(_) => {
                let el = stack.pop().ok_or_else(|| Error("unbalanced XML".into()))?;
                push(&mut stack, &mut root, el);
            }
            Event::Text(t) => add_text(&mut stack, &t.xml_content(XmlVersion::Implicit1_0)),
            Event::CData(t) => add_text(&mut stack, &t.xml_content(XmlVersion::Implicit1_0)),
            Event::GeneralRef(r) => {
                if let Some(c) = r.resolve_char_ref().map_err(|e| Error(e.to_string()))? {
                    add_text(&mut stack, &c.to_string());
                } else if let Some(t) = quick_xml::escape::resolve_predefined_entity(&r) {
                    add_text(&mut stack, t);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(Error("unclosed XML element".into()));
    }
    root.ok_or_else(|| Error("no root element".into()))
}

/// Escape text or attribute content.
pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tree_text_entities_cdata() {
        let e = parse(
            r#"<?xml version="1.0"?><a:r xmlns:a="u" k="x&amp;y"><n>A &lt; B &#65;</n><c><![CDATA[<z>]]></c><e/></a:r>"#,
        )
        .unwrap();
        assert_eq!(e.name, "r");
        assert_eq!(e.attr("k"), Some("x&y"));
        assert_eq!(e.child_text("n").unwrap(), "A < B A");
        assert_eq!(e.child_text("c").unwrap(), "<z>");
        assert!(e.child("e").is_some());
    }
    #[test]
    fn errors() {
        assert!(parse("<a><b></a>").is_err());
        assert!(parse("<a>").is_err());
        assert!(parse("").is_err());
    }
}
