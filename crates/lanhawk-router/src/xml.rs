//! Flat view of small UPnP XML documents. Reads LAN input: bounded depth and
//! element count, no panics.

use quick_xml::Reader;
use quick_xml::events::Event;

const MAX_DEPTH: usize = 32;
const MAX_ELEMENTS: usize = 5000;

/// Every element as `(local name, own text)`, in closing order: children come
/// before their parent. `None` for malformed or oversized documents.
pub fn closed_elements(xml: &str) -> Option<Vec<(String, String)>> {
    let mut reader = Reader::from_str(xml);
    let mut stack: Vec<(String, String)> = Vec::new();
    let mut out = Vec::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) => {
                if stack.len() == MAX_DEPTH {
                    return None;
                }
                stack.push((name(e.local_name().as_ref()), String::new()));
            }
            Event::Empty(e) => out.push((name(e.local_name().as_ref()), String::new())),
            Event::End(_) => {
                let (n, text) = stack.pop()?;
                out.push((n, text.trim().to_owned()));
            }
            Event::Text(t) => {
                if let Some(top) = stack.last_mut() {
                    top.1.push_str(&t.xml10_content());
                }
            }
            Event::CData(t) => {
                if let Some(top) = stack.last_mut() {
                    top.1.push_str(&t.xml10_content());
                }
            }
            Event::GeneralRef(r) => {
                if let Some(top) = stack.last_mut() {
                    let raw = r.xml10_content();
                    let c = match r.resolve_char_ref().ok()? {
                        Some(c) => c,
                        None => match raw.as_ref() {
                            "amp" => '&',
                            "lt" => '<',
                            "gt" => '>',
                            "quot" => '"',
                            "apos" => '\'',
                            // Custom entities are not expanded.
                            _ => return None,
                        },
                    };
                    top.1.push(c);
                }
            }
            Event::Eof => return stack.is_empty().then_some(out),
            _ => {}
        }
        if out.len() > MAX_ELEMENTS {
            return None;
        }
    }
}

fn name(raw: impl AsRef<[u8]>) -> String {
    String::from_utf8_lossy(raw.as_ref()).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn el(n: &str, t: &str) -> (String, String) {
        (n.into(), t.into())
    }

    #[test]
    fn children_close_before_parents() {
        let got = closed_elements("<a:r><s><t> x &amp; y&#33; </t><u/></s></a:r>").unwrap();
        assert_eq!(
            got,
            [el("t", "x & y!"), el("u", ""), el("s", ""), el("r", "")]
        );
    }

    #[test]
    fn malformed_deep_and_custom_entities_rejected() {
        assert!(closed_elements("<a><b></a>").is_none());
        assert!(closed_elements("<a>").is_none());
        assert!(closed_elements("<a>&boom;</a>").is_none());
        assert!(closed_elements(&"<a>".repeat(100)).is_none());
    }

    proptest! {
        #[test]
        fn never_panics(s in "[<>/a-c&;#x0-9 \"=!\\[\\]-]{0,400}") {
            let _ = closed_elements(&s);
        }
    }
}
