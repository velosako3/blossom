// SPDX-License-Identifier: AGPL-3.0-or-later
//! Just enough of XML and HTML to read lyrics out of: names, attributes and text. Nothing is ever fetched.

/// Deeper nesting than any lyric page has; the rest of such a document is read flat.
const MAX_DEPTH: usize = 200;

#[derive(Debug)]
pub enum Node {
    Text(String),
    Element(Element),
}

#[derive(Debug, Default)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Element {
    /// An attribute by its full name, or by the part after its prefix.
    pub fn attribute(&self, name: &str) -> &str {
        let local = |n: &str| n.rsplit(':').next().unwrap_or_default().to_owned();
        let find = |test: &dyn Fn(&str) -> bool| self.attributes.iter().find(|(n, _)| test(n)).map(|(_, v)| v.as_str());
        find(&|n| n == name).or_else(|| find(&|n| local(n) == local(name))).unwrap_or_default()
    }

    /// An attribute by exactly this name.
    pub fn exactly(&self, name: &str) -> &str {
        self.attributes.iter().find(|(n, _)| n == name).map_or("", |(_, v)| v)
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|c| if let Node::Element(e) = c { Some(e) } else { None })
    }

    /// Every element below this one that `wanted` takes, in document order; not looking inside the ones taken.
    pub fn find_all<'a>(&'a self, wanted: &dyn Fn(&Element) -> bool) -> Vec<&'a Element> {
        let mut found = Vec::new();
        for element in self.elements() {
            if wanted(element) {
                found.push(element);
            } else {
                found.extend(element.find_all(wanted));
            }
        }
        found
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        self.write_text(&mut out);
        out
    }

    fn write_text(&self, out: &mut String) {
        for child in &self.children {
            match child {
                Node::Text(text) => out.push_str(text),
                Node::Element(element) => element.write_text(out),
            }
        }
    }
}

/// Reads a document into an element without a name. In `html`, names are lower-cased, `<br>` and its like have no
/// content and a script's text isn't markup. A tag closed out of order closes what it can.
pub fn parse(source: &str, html: bool) -> Element {
    let mut open = vec![Element::default()];
    let mut rest = source;
    while let Some(at) = rest.find('<') {
        push_text(&mut open, &rest[..at]);
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.split_once("-->").map_or("", |(_, r)| r);
        } else if let Some(after) = rest.strip_prefix("<![CDATA[") {
            let (text, after) = after.split_once("]]>").unwrap_or((after, ""));
            open.last_mut().expect("the document").children.push(Node::Text(text.to_owned()));
            rest = after;
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            rest = rest.split_once('>').map_or("", |(_, r)| r);
        } else if let Some(after) = rest.strip_prefix("</") {
            let (name, after) = after.split_once('>').unwrap_or((after, ""));
            rest = after;
            let name = if html { name.trim().to_ascii_lowercase() } else { name.trim().to_owned() };
            if let Some(depth) = open.iter().rposition(|e| e.name == name).filter(|d| *d > 0) {
                while open.len() > depth {
                    close(&mut open);
                }
            }
        } else if rest[1..].starts_with(|c: char| c.is_alphabetic() || c == '_') {
            let (element, ended, after) = tag(rest, html);
            rest = after;
            let raw = html && matches!(element.name.as_str(), "script" | "style");
            let name = element.name.clone();
            open.push(element);
            if raw {
                let end = rest.to_ascii_lowercase().find(&format!("</{name}")).unwrap_or(rest.len());
                open.last_mut().expect("just opened").children.push(Node::Text(rest[..end].to_owned()));
                rest = &rest[end..];
            }
            if ended || open.len() > MAX_DEPTH || (html && matches!(name.as_str(), "br" | "img" | "hr" | "input" | "link" | "meta" | "source" | "wbr" | "area" | "base" | "col" | "embed" | "track")) {
                close(&mut open);
            }
        } else {
            push_text(&mut open, "<");
            rest = &rest[1..];
        }
    }
    push_text(&mut open, rest);
    while open.len() > 1 {
        close(&mut open);
    }
    open.pop().expect("the document")
}

fn push_text(open: &mut [Element], text: &str) {
    if !text.is_empty() {
        open.last_mut().expect("the document").children.push(Node::Text(decode(text)));
    }
}

fn close(open: &mut Vec<Element>) {
    let element = open.pop().expect("an open element");
    open.last_mut().expect("the document").children.push(Node::Element(element));
}

/// The element a start tag opens, whether it closed itself, and what follows it.
fn tag(source: &str, html: bool) -> (Element, bool, &str) {
    let mut rest = &source[1..];
    let name_end = rest.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(rest.len());
    let named = |name: &str| if html { name.to_ascii_lowercase() } else { name.to_owned() };
    let mut element = Element { name: named(&rest[..name_end]), ..Element::default() };
    rest = &rest[name_end..];
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("/>") {
            return (element, !html, after);
        }
        if let Some(after) = rest.strip_prefix('>') {
            return (element, false, after);
        }
        if rest.is_empty() {
            return (element, false, "");
        }
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/')).unwrap_or(rest.len());
        if end == 0 {
            // A stray slash or equals sign.
            rest = &rest[1..];
            continue;
        }
        let name = named(&rest[..end]);
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            rest = after.trim_start();
            if let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) {
                (value, rest) = rest[1..].split_once(quote).unwrap_or((&rest[1..], ""));
            } else {
                let end = rest.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(rest.len());
                (value, rest) = rest.split_at(end);
            }
        }
        element.attributes.push((name, decode(value)));
    }
}

/// Numeric entities and the handful of named ones lyrics are written with; any other is left as it stands.
pub fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest[1..].find(';').filter(|n| *n <= 10).and_then(|n| Some((character(&rest[1..=n])?, n + 2)));
        let (c, length) = entity.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[length..];
    }
    out + rest
}

fn character(entity: &str) -> Option<char> {
    if let Some(number) = entity.strip_prefix('#') {
        let value = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => number.parse(),
        };
        return char::from_u32(value.ok()?);
    }
    Some(match entity {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{A0}',
        "rsquo" => '’',
        "lsquo" => '‘',
        "rdquo" => '”',
        "ldquo" => '“',
        "hellip" => '…',
        "ndash" => '–',
        "mdash" => '—',
        "eacute" => 'é',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nesting_attributes_and_entities() {
        let doc = parse(r#"<?xml version="1.0"?><!-- hi --><p a='1' ttm:agent="v&amp;1"><s/>x &#x27;<b>y</b> &lt; z</p>"#, false);
        let p = doc.elements().next().unwrap();
        assert_eq!((p.attribute("a"), p.attribute("ttm:agent"), p.attribute("agent")), ("1", "v&1", "v&1"));
        assert_eq!(p.text(), "x 'y < z");
        assert_eq!(p.elements().count(), 2);
    }

    #[test]
    fn untidy_html() {
        let doc = parse("<DIV class=a>one<br>two<script>if (a < b) {}</script><i>three</div>four", true);
        let div = doc.find_all(&|e| e.name == "div");
        assert_eq!(div.len(), 1);
        assert_eq!(div[0].exactly("class"), "a");
        assert_eq!(div[0].text(), "onetwoif (a < b) {}three");
        assert_eq!(doc.text(), "onetwoif (a < b) {}threefour");
        assert_eq!(parse("a < b & c", true).text(), "a < b & c");
    }
}
