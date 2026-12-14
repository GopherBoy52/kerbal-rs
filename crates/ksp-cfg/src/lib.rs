//! Parser for KSP's ConfigNode text format.
//!
//! Written from the publicly documented format (KSP wiki, ModuleManager docs)
//! and from reading `.cfg` files. It does not use or translate any KSP code.
//!
//! The format:
//!
//! ```text
//! PART
//! {
//!     name = myTank        // comments start with //
//!     mass = 0.5
//!     MODULE { name = ModuleFuelTank }
//! }
//! ```
//!
//! * A bare word followed by `{` opens a child node with that name.
//! * `key = value` splits at the first `=`; both sides are trimmed.
//! * Keys and node names may repeat; order is preserved.
//! * `//` starts a comment anywhere on a line.
//!
//! The parser never fails. Malformed input (unbalanced braces, stray text)
//! produces [`ParseWarning`]s and a best-effort tree, because real mod folders
//! contain plenty of slightly broken files.

use std::fmt;

/// One node in a config tree. The root returned by [`parse`] has an empty name
/// and holds the file's top-level values and nodes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigNode {
    pub name: String,
    pub values: Vec<(String, String)>,
    pub nodes: Vec<ConfigNode>,
}

impl ConfigNode {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// First value with this key.
    pub fn value(&self, key: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Every value with this key, in file order.
    pub fn values_of<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.values
            .iter()
            .filter(move |(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// First child node with this name.
    pub fn node(&self, name: &str) -> Option<&ConfigNode> {
        self.nodes.iter().find(|n| n.name == name)
    }

    /// Every child node with this name, in file order.
    pub fn nodes_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a ConfigNode> + 'a {
        self.nodes.iter().filter(move |n| n.name == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WarningKind {
    /// A `}` with no open node.
    UnmatchedClose,
    /// End of file reached with this node still open; it was closed automatically.
    UnclosedNode { name: String },
    /// A bare word that was never followed by `{`, so it isn't a node name or a value.
    OrphanText { text: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseWarning {
    /// 1-based line number.
    pub line: usize,
    pub kind: WarningKind,
}

impl fmt::Display for ParseWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            WarningKind::UnmatchedClose => write!(f, "line {}: '}}' with no open node", self.line),
            WarningKind::UnclosedNode { name } => {
                write!(f, "line {}: node '{name}' never closed", self.line)
            }
            WarningKind::OrphanText { text } => {
                write!(f, "line {}: stray text '{text}' ignored", self.line)
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Parsed {
    pub root: ConfigNode,
    pub warnings: Vec<ParseWarning>,
}

/// Parse ConfigNode text. Accepts a UTF-8 BOM and CRLF line endings.
pub fn parse(text: &str) -> Parsed {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);

    let mut stack: Vec<ConfigNode> = vec![ConfigNode::default()];
    // Bare word waiting for a `{`, with the line it appeared on.
    let mut pending: Option<(String, usize)> = None;
    let mut warnings = Vec::new();
    let mut line_no = 0;

    for (idx, raw_line) in text.lines().enumerate() {
        line_no = idx + 1;
        let mut rest = match raw_line.find("//") {
            Some(i) => &raw_line[..i],
            None => raw_line,
        };

        loop {
            let (segment, brace, after) = match rest.find(['{', '}']) {
                Some(i) => (&rest[..i], Some(rest.as_bytes()[i]), &rest[i + 1..]),
                None => (rest, None, ""),
            };

            let segment = segment.trim();
            if !segment.is_empty() {
                // Any new content means an earlier bare word wasn't a node name.
                if let Some((text, line)) = pending.take() {
                    warnings.push(ParseWarning {
                        line,
                        kind: WarningKind::OrphanText { text },
                    });
                }
                match segment.split_once('=') {
                    Some((key, value)) => {
                        let top = stack.last_mut().expect("stack always holds the root");
                        top.values
                            .push((key.trim().to_string(), value.trim().to_string()));
                    }
                    None => pending = Some((segment.to_string(), line_no)),
                }
            }

            match brace {
                Some(b'{') => {
                    let name = pending.take().map(|(n, _)| n).unwrap_or_default();
                    stack.push(ConfigNode::new(name));
                }
                Some(_) => {
                    if let Some((text, line)) = pending.take() {
                        warnings.push(ParseWarning {
                            line,
                            kind: WarningKind::OrphanText { text },
                        });
                    }
                    if stack.len() > 1 {
                        let node = stack.pop().expect("len > 1");
                        stack.last_mut().expect("root remains").nodes.push(node);
                    } else {
                        warnings.push(ParseWarning {
                            line: line_no,
                            kind: WarningKind::UnmatchedClose,
                        });
                    }
                }
                None => break,
            }
            rest = after;
        }
    }

    if let Some((text, line)) = pending.take() {
        warnings.push(ParseWarning {
            line,
            kind: WarningKind::OrphanText { text },
        });
    }
    while stack.len() > 1 {
        let node = stack.pop().expect("len > 1");
        warnings.push(ParseWarning {
            line: line_no,
            kind: WarningKind::UnclosedNode {
                name: node.name.clone(),
            },
        });
        stack.last_mut().expect("root remains").nodes.push(node);
    }

    Parsed {
        root: stack.pop().expect("root remains"),
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_part() {
        let p = parse(
            "PART\n{\n\tname = testTank\n\tmass = 0.5\n\tMODULE\n\t{\n\t\tname = ModuleA\n\t}\n}\n",
        );
        assert!(p.warnings.is_empty());
        let part = p.root.node("PART").unwrap();
        assert_eq!(part.value("name"), Some("testTank"));
        assert_eq!(part.value("mass"), Some("0.5"));
        assert_eq!(part.node("MODULE").unwrap().value("name"), Some("ModuleA"));
    }

    #[test]
    fn brace_on_same_line_and_single_line_nodes() {
        let p = parse("PART {\n MODULE { name = A }\n MODULE { name = B } \n}");
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        let part = p.root.node("PART").unwrap();
        let names: Vec<_> = part
            .nodes_named("MODULE")
            .map(|m| m.value("name").unwrap())
            .collect();
        assert_eq!(names, ["A", "B"]);
    }

    #[test]
    fn comments_are_stripped() {
        let p = parse("// header\nA // trailing\n{\n x = 1 // note\n // y = 2\n}");
        assert!(p.warnings.is_empty());
        let a = p.root.node("A").unwrap();
        assert_eq!(a.values, vec![("x".into(), "1".into())]);
    }

    #[test]
    fn value_splits_at_first_equals_only() {
        let p = parse("k = a = b");
        assert_eq!(p.root.value("k"), Some("a = b"));
    }

    #[test]
    fn empty_value_is_kept() {
        let p = parse("k =");
        assert_eq!(p.root.value("k"), Some(""));
    }

    #[test]
    fn bom_and_crlf() {
        let p = parse("\u{feff}NODE\r\n{\r\n\tk = v\r\n}\r\n");
        assert!(p.warnings.is_empty());
        assert_eq!(p.root.node("NODE").unwrap().value("k"), Some("v"));
    }

    #[test]
    fn duplicate_keys_keep_order() {
        let p = parse("N {\n k = 1\n k = 2\n k = 3\n}");
        let n = p.root.node("N").unwrap();
        assert_eq!(n.value("k"), Some("1"));
        assert_eq!(n.values_of("k").collect::<Vec<_>>(), ["1", "2", "3"]);
    }

    #[test]
    fn module_manager_names_are_kept_verbatim() {
        let p = parse("@PART[foo_*]:NEEDS[Bar]:FOR[Baz]\n{\n @mass *= 2\n}");
        let n = &p.root.nodes[0];
        assert_eq!(n.name, "@PART[foo_*]:NEEDS[Bar]:FOR[Baz]");
        assert_eq!(n.value("@mass *"), Some("2"));
    }

    #[test]
    fn unmatched_close_is_a_warning_not_a_failure() {
        let p = parse("A {\n}\n}\nB {\n}");
        assert_eq!(p.root.nodes.len(), 2);
        assert_eq!(
            p.warnings,
            vec![ParseWarning {
                line: 3,
                kind: WarningKind::UnmatchedClose
            }]
        );
    }

    #[test]
    fn unclosed_node_is_closed_at_eof() {
        let p = parse("A {\n B {\n  k = v\n");
        assert_eq!(p.warnings.len(), 2);
        let a = p.root.node("A").unwrap();
        assert_eq!(a.node("B").unwrap().value("k"), Some("v"));
    }

    #[test]
    fn orphan_text_is_reported() {
        let p = parse("stray\nk = v");
        assert_eq!(p.root.value("k"), Some("v"));
        assert_eq!(
            p.warnings,
            vec![ParseWarning {
                line: 1,
                kind: WarningKind::OrphanText {
                    text: "stray".into()
                }
            }]
        );
    }

    #[test]
    fn anonymous_node() {
        let p = parse("{\n k = v\n}");
        assert_eq!(p.root.nodes[0].name, "");
        assert_eq!(p.root.nodes[0].value("k"), Some("v"));
    }

    #[test]
    fn empty_input() {
        let p = parse("");
        assert_eq!(p.root, ConfigNode::default());
        assert!(p.warnings.is_empty());
    }
}
