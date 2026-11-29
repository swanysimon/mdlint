use crate::lint::rule::Rule;
use crate::lint::rules::list_item_indent;
use crate::markdown::MarkdownParser;
use crate::types::Violation;
use pulldown_cmark::{Event, Tag, TagEnd};
use serde_json::Value;

pub struct MD005;

impl Rule for MD005 {
    fn name(&self) -> &'static str {
        "MD005"
    }

    fn description(&self) -> &'static str {
        "Inconsistent indentation for list items at the same level"
    }

    fn tags(&self) -> &[&str] {
        &["bullet", "ul", "indentation"]
    }

    fn check(&self, parser: &MarkdownParser, _config: Option<&Value>) -> Vec<Violation> {
        let mut violations = Vec::new();
        // Indent expected of the items of each open list, set by its first
        // item.  Siblings of one list are compared only with each other: what
        // indent is right depends on the parent's content column, so an
        // unrelated list elsewhere in the document says nothing about this one.
        let mut expected: Vec<Option<usize>> = Vec::new();

        for (event, range) in parser.parse_with_offsets() {
            match event {
                Event::Start(Tag::List(_)) => expected.push(None),
                Event::End(TagEnd::List(_)) => {
                    expected.pop();
                }
                Event::Start(Tag::Item) => {
                    let Some((line_number, indent)) = list_item_indent(parser, &range) else {
                        continue;
                    };
                    match expected.last_mut() {
                        Some(Some(expected_indent)) if indent != *expected_indent => {
                            let expected_indent = *expected_indent;
                            violations.push(Violation {
                                line: line_number,
                                column: Some(1),
                                rule: self.name().to_owned(),
                                message: format!(
                                    "List item indentation mismatch: expected {expected_indent} spaces, found {indent}"
                                ),
                                fix: None,
                            });
                        }
                        Some(slot @ None) => *slot = Some(indent),
                        _ => {}
                    }
                }
                _ => {}
            }
        }

        violations
    }

    fn fixable(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint::rules::rendered;
    use indoc::indoc;

    #[test]
    fn test_consistent_indentation() {
        let content = indoc! {"
            * Item 1
            * Item 2
              * Nested 1
              * Nested 2
            * Item 3"};
        let parser = MarkdownParser::new(content);
        let rule = MD005;
        let violations = rule.check(&parser, None);

        assert_eq!(violations.len(), 0);
    }

    #[test]
    fn test_inconsistent_indentation() {
        let content = indoc! {"
            * Item 1
             * Item 2 - wrong indent
            * Item 3"};
        let parser = MarkdownParser::new(content);
        let rule = MD005;
        let violations = rule.check(&parser, None);

        assert_eq!(
            rendered(&violations),
            ["test.md:2:1: MD005 List item indentation mismatch: expected 0 spaces, found 1"]
        );
    }

    /// The indent an item should have comes from its own parent, so a nested
    /// list elsewhere in the document must not set the expectation.
    #[test]
    fn test_nested_lists_are_independent() {
        let content = indoc! {"
            1. Item
               - nested

            - Parent:
              1. one
              2. two"};
        let parser = MarkdownParser::new(content);
        let rule = MD005;
        let violations = rule.check(&parser, None);

        assert_eq!(rendered(&violations), Vec::<String>::new());
    }

    #[test]
    fn test_inconsistent_nested_siblings() {
        let content = indoc! {"
            - Item
              - one
               - two"};
        let parser = MarkdownParser::new(content);
        let rule = MD005;
        let violations = rule.check(&parser, None);

        assert_eq!(
            rendered(&violations),
            ["test.md:3:1: MD005 List item indentation mismatch: expected 2 spaces, found 3"]
        );
    }

    #[test]
    fn test_ordered_list() {
        let content = indoc! {"
            1. Item 1
            2. Item 2
            3. Item 3"};
        let parser = MarkdownParser::new(content);
        let rule = MD005;
        let violations = rule.check(&parser, None);

        assert_eq!(violations.len(), 0);
    }
}
