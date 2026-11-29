use crate::lint::rule::Rule;
use crate::markdown::MarkdownParser;
use crate::types::Violation;
use serde_json::Value;

pub struct MD032;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListMarker {
    Asterisk,
    Plus,
    Dash,
    Ordered,
}

impl Rule for MD032 {
    fn name(&self) -> &'static str {
        "MD032"
    }

    fn description(&self) -> &'static str {
        "Lists should be surrounded by blank lines"
    }

    fn tags(&self) -> &[&str] {
        &["bullet", "ul", "ol", "blank_lines"]
    }

    fn check(&self, parser: &MarkdownParser, _config: Option<&Value>) -> Vec<Violation> {
        let mut violations = Vec::new();
        let lines = parser.lines();
        let mut in_list = false;
        let mut current_marker: Option<ListMarker> = None;
        let mut last_list_line: usize = 0;
        let code_block_lines = parser.get_code_block_line_numbers();
        let html_block_lines = parser.html_block_lines();

        for (line_num, line) in lines.iter().enumerate() {
            if code_block_lines.contains(&(line_num + 1)) {
                continue;
            }
            let trimmed = line.trim_start();
            // Raw HTML never starts a list, but it does end one: the formatter
            // separates a list from a following HTML block like any block.
            let list_marker = if html_block_lines.contains(&(line_num + 1)) {
                None
            } else {
                get_list_marker(trimmed)
            };
            let is_indented = !line.is_empty()
                && line
                    .chars()
                    .next()
                    .expect("non-empty, checked above")
                    .is_whitespace();

            if list_marker.is_some() && in_list && is_indented {
                // Indented list-marker line while already inside a list: this is a
                // nested sub-list, not a sibling list at the same level. CommonMark
                // and markdownlint don't require blank lines around nested lists —
                // only around the outermost list — so treat it like any other
                // indented continuation line and leave the enclosing list's
                // marker/state untouched.
            } else if let Some(marker) = list_marker {
                if !in_list {
                    // Starting a new list
                    in_list = true;
                    current_marker = Some(marker);
                    last_list_line = line_num;

                    // Check if previous line is blank (unless it's the first line).
                    // Comment/front-matter lines count as blank here too.
                    if line_num > 0 && !parser.is_blank_line(line_num) {
                        // Detect broken ordered list continuation: a line that
                        // looks like an ordered list item (e.g. "6.") following
                        // non-list text won't be parsed as a list item because
                        // only "1." can interrupt a paragraph (CommonMark §5.2).
                        if marker == ListMarker::Ordered && !starts_with_one(trimmed) {
                            // Report on the interrupting line (previous line),
                            // not the list-like line — that's where the break is.
                            violations.push(Violation {
                                line: line_num, // previous line (0-indexed → 1-indexed)
                                column: Some(1),
                                rule: self.name().to_owned(),
                                message: "Line breaks ordered list continuation; subsequent \
                                         numbered items are parsed as text, not list items"
                                    .to_owned(),
                                fix: None,
                            });
                        } else {
                            violations.push(Violation {
                                line: line_num + 1,
                                column: Some(1),
                                rule: self.name().to_owned(),
                                message: "List should be surrounded by blank lines \
                                         (missing before)"
                                    .to_owned(),
                                fix: None,
                            });
                        }
                    }
                } else if Some(marker) != current_marker {
                    // Different list marker - this is a new list!
                    // The previous list needs a blank line after it (report at previous list line)
                    violations.push(Violation {
                        line: last_list_line + 1,
                        column: Some(1),
                        rule: self.name().to_owned(),
                        message: "List should be surrounded by blank lines (missing after)"
                            .to_owned(),
                        fix: None,
                    });
                    // Also this new list needs a blank line before it (report at new list line)
                    violations.push(Violation {
                        line: line_num + 1,
                        column: Some(1),
                        rule: self.name().to_owned(),
                        message: "List should be surrounded by blank lines (missing before)"
                            .to_owned(),
                        fix: None,
                    });
                    current_marker = Some(marker);
                    last_list_line = line_num;
                } else {
                    // Same marker, continue in list
                    last_list_line = line_num;
                }
            } else if in_list && is_indented && !line.trim().is_empty() {
                // Indented non-list line - this is a continuation of the list item
                // Do nothing, stay in list
            } else if in_list && !parser.is_blank_line(line_num + 1) {
                // Ending a list (non-blank, non-indented, non-list line). Comment
                // and front-matter lines count as blank and don't end the list.
                in_list = false;
                current_marker = None;

                // Check if next line should have been blank
                violations.push(Violation {
                    line: line_num + 1, // The line after the list
                    column: Some(1),
                    rule: self.name().to_owned(),
                    message: "List should be surrounded by blank lines (missing after)".to_owned(),
                    fix: None,
                });
            } else if in_list
                && parser.is_blank_line(line_num + 1)
                && !list_continues_after_blank(
                    parser,
                    lines,
                    line_num,
                    current_marker,
                    content_column(lines[last_list_line]),
                )
            {
                in_list = false;
                current_marker = None;
            }
        }

        violations
    }

    fn fixable(&self) -> bool {
        false
    }
}

/// After a blank line inside a list, reports whether the same list resumes.
/// A line indented to `content_col`, the content column of the open item,
/// continues it: that is a second block inside the item, and a sub-list after
/// that block is still nested. Indentation short of that column is not item
/// content, so the list ended at the blank line. Otherwise the first marker
/// found decides it: a matching marker continues the list, a different one
/// starts a new list. Any other non-blank content ends the list. Comment and
/// front-matter lines count as blank and don't end the lookahead.
fn list_continues_after_blank(
    parser: &MarkdownParser,
    lines: &[&str],
    line_num: usize,
    current_marker: Option<ListMarker>,
    content_col: usize,
) -> bool {
    for (offset, future_line) in lines.iter().enumerate().skip(line_num + 1) {
        let inside_item = indent_width(future_line) >= content_col;
        if let Some(future_marker) = get_list_marker(future_line.trim_start()) {
            return Some(future_marker) == current_marker || inside_item;
        } else if !parser.is_blank_line(offset + 1) {
            return inside_item;
        }
    }
    false
}

/// Width of the whitespace a line opens with.
fn indent_width(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Column at which the content of the list item on `line` begins: its indent,
/// its marker, and the spaces after the marker. A line that holds no list
/// marker has no content column beyond its own indent.
fn content_column(line: &str) -> usize {
    let indent = indent_width(line);
    let trimmed = &line[indent..];
    let marker_end = match get_list_marker(trimmed) {
        Some(ListMarker::Ordered) => {
            // Also covers the escaped `\6.` form `get_list_marker` accepts.
            let check = trimmed.strip_prefix('\\').unwrap_or(trimmed);
            match check.find(". ") {
                Some(dot) => trimmed.len() - check.len() + dot + 1,
                None => return indent,
            }
        }
        Some(_) => 1,
        None => return indent,
    };
    let after_marker = &trimmed[marker_end..];
    indent + marker_end + (after_marker.len() - after_marker.trim_start().len())
}

/// Returns true if the line starts with `1.` or `1)` (the only ordered marker
/// that can interrupt a paragraph in `CommonMark`).
fn starts_with_one(trimmed: &str) -> bool {
    let check = trimmed.strip_prefix('\\').unwrap_or(trimmed);
    check.starts_with("1. ") || check.starts_with("1) ")
}

fn get_list_marker(trimmed: &str) -> Option<ListMarker> {
    // Check for unordered list markers
    if trimmed.starts_with("* ") {
        return Some(ListMarker::Asterisk);
    }
    if trimmed.starts_with("+ ") {
        return Some(ListMarker::Plus);
    }
    if trimmed.starts_with("- ") {
        return Some(ListMarker::Dash);
    }

    // Check for ordered list markers (also detect escaped markers like \6.)
    let check = if let Some(stripped) = trimmed.strip_prefix('\\') {
        stripped
    } else {
        trimmed
    };
    if let Some(dot_pos) = check.find(". ") {
        let prefix = &check[..dot_pos];
        if !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_digit()) {
            return Some(ListMarker::Ordered);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint::rules::rendered;
    use indoc::indoc;

    /// A blank line followed by an indented block keeps the list open, so a
    /// sub-list after that block is nested and needs no blank line of its own
    /// -- which is what `mdlint format` emits.
    #[test]
    fn test_sublist_after_a_second_block_in_an_item() {
        let content = indoc! {"
            - Item

              Lead text:
              - a

            Text after"};
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        assert_eq!(rendered(&violations), Vec::<String>::new());
    }

    /// Indentation short of the item's content column is not item content, so
    /// the list ended at the blank line and the list after it still needs one.
    #[test]
    fn test_under_indented_block_ends_the_list() {
        let content = indoc! {"
            # H

            1. y

              text here
            - e"};
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        assert_eq!(
            rendered(&violations),
            ["test.md:6:1: MD032 List should be surrounded by blank lines (missing before)"]
        );
    }

    #[test]
    fn test_properly_surrounded() {
        let content = indoc! {"
            Text before

            * Item 1
            * Item 2

            Text after"};
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        assert_eq!(violations.len(), 0);
    }

    #[test]
    fn test_missing_blank_before() {
        let content = indoc! {"
            Text before
            * Item 1
            * Item 2

            Text after"};
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        assert_eq!(
            rendered(&violations),
            ["test.md:2:1: MD032 List should be surrounded by blank lines (missing before)"]
        );
    }

    #[test]
    fn test_missing_blank_after() {
        let content = indoc! {"
            Text before

            * Item 1
            * Item 2
            Text after"};
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        assert_eq!(
            rendered(&violations),
            ["test.md:5:1: MD032 List should be surrounded by blank lines (missing after)"]
        );
    }

    #[test]
    fn test_first_line() {
        let content = indoc! {"
            * Item 1
            * Item 2

            Text after"};
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        assert_eq!(violations.len(), 0); // First line is OK
    }

    #[test]
    fn test_wrapped_list_item() {
        // List items that wrap to multiple lines should not be treated as list ending
        let content = indoc! {"
            Text before

            * This is a long list item
              that wraps to the next line
            * Item 2

            Text after"};
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        // Should have 0 violations - the wrapped line is a continuation, not a new paragraph
        assert_eq!(violations.len(), 0);
    }

    #[test]
    fn test_multiple_wrapped_lines() {
        // Multiple continuation lines in a single list item
        let content = indoc! {"
            Text

            * Item with multiple
              lines of text
              spanning across
              multiple lines
            * Item 2

            Text after"};
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        // Should have 0 violations
        assert_eq!(violations.len(), 0);
    }

    #[test]
    fn test_wrapped_with_nested_list() {
        // Wrapped items with nested list
        let content = indoc! {"
            Text

            * Item 1 that
              wraps across lines
              * Nested item
            * Item 2

            Text after"};
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        // Should have 0 violations
        assert_eq!(violations.len(), 0);
    }

    #[test]
    fn test_list_in_code_block_not_flagged() {
        let content = indoc! {"
            Text before

            ```markdown
            - item 1
            - item 2
            ```

            Text after"};
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        assert_eq!(violations.len(), 0);
    }

    #[test]
    fn test_mixed_markers_are_separate_lists() {
        // Different list markers are treated as separate lists
        let content = indoc! {"
            Text

            * Item asterisk
            + Item plus
            - Item dash

            Text after"};
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        // Each marker change starts a new list, so every boundary reports both
        // "previous list needs a blank after" and "new list needs a blank
        // before".
        assert_eq!(
            rendered(&violations),
            [
                "test.md:3:1: MD032 List should be surrounded by blank lines (missing after)",
                "test.md:4:1: MD032 List should be surrounded by blank lines (missing before)",
                "test.md:4:1: MD032 List should be surrounded by blank lines (missing after)",
                "test.md:5:1: MD032 List should be surrounded by blank lines (missing before)",
            ]
        );
    }

    #[test]
    fn test_nested_list_different_marker_tight_not_flagged() {
        // Regression test for issue #67: a nested ordered list directly under a
        // bullet item, with no blank lines separating it from the parent item's
        // text or the next sibling item, is not a set of separate top-level lists
        // and must not be flagged. This is exactly the output `mdlint format`
        // produces for this construct.
        let content = indoc! {"
            # Example

            - First item:
              1. One
              2. Two
            - Second item
        "};
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        assert_eq!(violations.len(), 0);
    }

    #[test]
    fn test_nested_list_different_marker_loose_not_flagged() {
        // Same construct as above, but with the blank lines that make the outer
        // list loose. Both forms are valid CommonMark and neither should be
        // flagged by MD032.
        let content = indoc! {"
            # Example

            - First item:

              1. One
              2. Two

            - Second item
        "};
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        assert_eq!(violations.len(), 0);
    }

    #[test]
    fn test_comment_around_list_counts_as_blank() {
        let content = "<!-- note -->\n* Item 1\n* Item 2\n<!-- note -->\nText after";
        let parser = MarkdownParser::new(content);
        let rule = MD032;
        let violations = rule.check(&parser, None);

        assert_eq!(violations.len(), 0);
    }

    #[test]
    fn test_marker_inside_html_block_is_not_a_list() {
        let content = "<div>\n- item\n</div>\n";
        let parser = MarkdownParser::new(content);

        assert_eq!(MD032.check(&parser, None).len(), 0);
    }

    #[test]
    fn test_html_block_right_after_list() {
        let content = "- item\n<div>\nx\n</div>\n";
        let parser = MarkdownParser::new(content);

        assert_eq!(
            rendered(&MD032.check(&parser, None)),
            ["test.md:2:1: MD032 List should be surrounded by blank lines (missing after)"]
        );
    }
}
