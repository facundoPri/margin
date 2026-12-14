use super::*;

#[test]
fn list_levels_follow_indentation() {
    let doc = parse_document("- a\n  - [ ] b\n    1. c\n  - d\n\n- e\n      - f\npara\n  - g");
    assert_eq!(list_levels(&doc), vec![0, 1, 2, 1, 0, 0, 1, 0, 0]);
}

#[test]
fn image_ref_only_matches_whole_line_images() {
    let line = "![](20260101-000000.assets/a b.png)";
    assert_eq!(
        image_ref(line),
        None,
        "spaces in the path are not a reference"
    );
    let line = "  ![shot](n.assets/x.png)  ";
    assert_eq!(&line[image_ref(line).unwrap()], "n.assets/x.png");
    assert_eq!(image_ref("![](x.png) tail"), None);
    assert_eq!(image_ref("text ![](x.png)"), None);
    assert_eq!(image_ref("![]()"), None);
    assert_eq!(image_ref("[](x.png)"), None);
}

#[test]
fn image_width_parses_and_serializes() {
    let line = "![a](n.assets/x.png){width=320}";
    assert_eq!(&line[image_ref(line).unwrap()], "n.assets/x.png");
    assert_eq!(image_width(line), Some(320));
    assert_eq!(image_width("![](x.png)"), None, "a plain reference");
    assert_eq!(image_width("text {width=3}"), None, "not an image");
    // A malformed suffix is not a width, and the line is not a reference.
    assert_eq!(image_ref("![](x.png){width=}"), None);
    assert_eq!(image_ref("![](x.png){width=1x}"), None);
    assert_eq!(image_ref("![](x.png){width=0}"), None);

    assert_eq!(
        set_image_width("  ![](x.png)", 240).as_deref(),
        Some("  ![](x.png){width=240}")
    );
    assert_eq!(
        set_image_width("![](x.png){width=320} ", 100).as_deref(),
        Some("![](x.png){width=100}"),
        "replaces the old width"
    );
    assert_eq!(set_image_width("para", 10), None);
    let round = set_image_width("![](x.png)", 512).unwrap();
    assert_eq!(image_width(&round), Some(512));
}

#[test]
fn code_blocks_span_fence_to_fence() {
    let doc = parse_document("a\n```rust\nlet x;\n```\nb\n```\n```\n```py\nopen");
    let blocks = code_blocks(&doc);
    assert_eq!(
        blocks,
        vec![
            CodeBlock {
                open: 1,
                close: Some(3)
            },
            CodeBlock {
                open: 5,
                close: Some(6)
            },
            CodeBlock {
                open: 7,
                close: None
            },
        ]
    );
    assert_eq!(blocks[0].lines(9), 1..4);
    assert_eq!(blocks[0].body(9), 2..3);
    assert_eq!(blocks[1].body(9), 6..6, "an empty block");
    assert_eq!(blocks[2].lines(9), 7..9, "unclosed: to the end");
    assert_eq!(blocks[2].body(9), 8..9);
    assert_eq!(fence_language("```rust"), Some("rust"));
    assert_eq!(fence_language("  ```` py  extra"), Some("py"));
    assert_eq!(fence_language("```"), None);
    assert_eq!(fence_language("text"), None);
}

use InlineStyle::*;

fn one(line: &str) -> LineInfo {
    let mut infos = parse_document(line);
    assert_eq!(infos.len(), 1, "{line:?} is one line");
    infos.remove(0)
}

fn kind(line: &str) -> LineKind {
    one(line).kind
}

fn kinds(text: &str) -> Vec<LineKind> {
    parse_document(text).into_iter().map(|i| i.kind).collect()
}

/// (marker text, content text)
fn parts(line: &str) -> (&str, &str) {
    let info = one(line);
    (&line[info.marker], &line[info.content])
}

/// (style, span text, marker texts) for every span of a single line.
fn spans(line: &str) -> Vec<(InlineStyle, &str, Vec<&str>)> {
    one(line)
        .spans
        .into_iter()
        .map(|s| {
            let markers = s.markers.iter().map(|m| &line[m.clone()]).collect();
            (s.style, &line[s.range], markers)
        })
        .collect()
}

fn styles(line: &str) -> Vec<(InlineStyle, &str)> {
    spans(line).into_iter().map(|(s, t, _)| (s, t)).collect()
}

fn plain(line: &str) -> String {
    one(line).plain_text(line)
}

fn cont(prefix: &str) -> Continuation {
    Continuation::Continue(prefix.to_string())
}

// ---- document ----------------------------------------------------------------

#[test]
fn empty_document_is_one_blank_line() {
    assert_eq!(kinds(""), vec![LineKind::Blank]);
}

#[test]
fn one_info_per_line_including_trailing_newline() {
    assert_eq!(parse_document("a\nb\n").len(), 3);
}

#[test]
fn blank_lines_are_whitespace_only() {
    assert_eq!(
        kinds("  \n\t\nx"),
        vec![LineKind::Blank, LineKind::Blank, LineKind::Paragraph]
    );
}

#[test]
fn crlf_is_excluded_from_content() {
    let infos = parse_document("# Title\r\nbody\r\n");
    assert_eq!(infos[0].kind, LineKind::Heading(1));
    assert_eq!(infos[0].content, 2..7);
    assert_eq!(infos[1].content, 0..4);
}

#[test]
fn crlf_task_is_still_a_task() {
    assert_eq!(kinds("- [ ]\r\n")[0], LineKind::Task { checked: false });
}

// ---- headings ------------------------------------------------------------------

#[test]
fn heading_levels_one_to_six() {
    for level in 1..=6u8 {
        let line = format!("{} Title", "#".repeat(level as usize));
        assert_eq!(kind(&line), LineKind::Heading(level));
    }
}

#[test]
fn seven_hashes_is_paragraph() {
    assert_eq!(kind("####### x"), LineKind::Paragraph);
}

#[test]
fn hashtag_without_space_is_paragraph() {
    assert_eq!(kind("#tag"), LineKind::Paragraph);
    assert_eq!(kind("#"), LineKind::Paragraph);
}

#[test]
fn heading_marker_and_content() {
    assert_eq!(parts("## Plan"), ("## ", "Plan"));
}

#[test]
fn heading_with_tab_separator() {
    assert_eq!(kind("#\tTitle"), LineKind::Heading(1));
}

#[test]
fn empty_heading_has_empty_content() {
    assert_eq!(parts("## "), ("## ", ""));
}

#[test]
fn heading_content_has_inline_spans() {
    assert_eq!(styles("# **Big** plan"), vec![(Bold, "**Big**")]);
}

// ---- lists -----------------------------------------------------------------------

#[test]
fn bullets_with_all_markers() {
    for line in ["- a", "* a", "+ a"] {
        assert_eq!(kind(line), LineKind::Bullet, "{line}");
        assert_eq!(parts(line).1, "a");
    }
}

#[test]
fn dash_without_space_is_paragraph() {
    assert_eq!(kind("-a"), LineKind::Paragraph);
    assert_eq!(kind("-"), LineKind::Paragraph);
    assert_eq!(kind("-5 + 3"), LineKind::Paragraph);
}

#[test]
fn empty_bullet_is_bullet_with_empty_content() {
    assert_eq!(kind("- "), LineKind::Bullet);
    assert_eq!(parts("- "), ("- ", ""));
}

#[test]
fn nested_bullet_indent_and_marker_skip_whitespace() {
    let info = one("    - deep");
    assert_eq!(info.kind, LineKind::Bullet);
    assert_eq!(info.indent, 4);
    assert_eq!(info.marker, 4..6);
    assert_eq!(info.content, 6..10);
}

#[test]
fn tab_indent_counts_four_columns() {
    let info = one("\t\t- x");
    assert_eq!(info.indent, 8);
    assert_eq!(info.marker, 2..4);
}

#[test]
fn mixed_indent() {
    assert_eq!(one(" \t* x").indent, 5);
}

#[test]
fn ordered_with_dot_and_paren() {
    assert_eq!(kind("1. a"), LineKind::Ordered(1));
    assert_eq!(kind("12) a"), LineKind::Ordered(12));
    assert_eq!(parts("12) a"), ("12) ", "a"));
}

#[test]
fn ordered_keeps_written_number() {
    assert_eq!(kind("007. x"), LineKind::Ordered(7));
}

#[test]
fn number_without_delimiter_space_is_paragraph() {
    assert_eq!(kind("1.5 + 2"), LineKind::Paragraph);
    assert_eq!(kind("3.14"), LineKind::Paragraph);
    assert_eq!(kind("2024"), LineKind::Paragraph);
    assert_eq!(kind("1."), LineKind::Paragraph);
}

#[test]
fn overlong_ordered_number_is_paragraph() {
    assert_eq!(kind("1234567890. x"), LineKind::Paragraph);
}

#[test]
fn ordered_content_is_what_calc_sees() {
    assert_eq!(parts("2. 5 + 5").1, "5 + 5");
}

// ---- tasks ---------------------------------------------------------------------

#[test]
fn unchecked_and_checked_tasks() {
    assert_eq!(kind("- [ ] todo"), LineKind::Task { checked: false });
    assert_eq!(kind("- [x] done"), LineKind::Task { checked: true });
    assert_eq!(kind("- [X] done"), LineKind::Task { checked: true });
}

#[test]
fn tasks_with_star_and_plus() {
    assert_eq!(kind("* [ ] a"), LineKind::Task { checked: false });
    assert_eq!(kind("+ [x] a"), LineKind::Task { checked: true });
}

#[test]
fn task_marker_includes_box_and_space() {
    assert_eq!(parts("  - [x] done"), ("- [x] ", "done"));
}

#[test]
fn task_without_text() {
    assert_eq!(parts("- [ ]"), ("- [ ]", ""));
    assert_eq!(parts("- [ ] "), ("- [ ] ", ""));
}

#[test]
fn bracket_glued_to_text_is_bullet() {
    assert_eq!(kind("- [ ]x"), LineKind::Bullet);
    assert_eq!(kind("- [y] x"), LineKind::Bullet);
    assert_eq!(kind("- [] x"), LineKind::Bullet);
}

// ---- quotes, separators -------------------------------------------------------------

#[test]
fn quotes() {
    assert_eq!(parts("> said"), ("> ", "said"));
    assert_eq!(parts(">said"), (">", "said"));
    assert_eq!(kind(">"), LineKind::Quote);
}

#[test]
fn separators() {
    for line in [
        "---",
        "***",
        "___",
        "- - -",
        "* * * *",
        "  ----------",
        "---  ",
    ] {
        assert_eq!(kind(line), LineKind::Separator, "{line:?}");
    }
}

#[test]
fn not_separators() {
    assert_eq!(kind("--"), LineKind::Paragraph);
    assert_eq!(kind("-*-"), LineKind::Paragraph);
    assert_eq!(kind("--- x"), LineKind::Paragraph);
    assert_eq!(kind("**"), LineKind::Paragraph);
}

#[test]
fn separator_marker_covers_syntax_and_content_is_empty() {
    assert_eq!(parts("- - -"), ("- - -", ""));
}

// ---- fences --------------------------------------------------------------------

#[test]
fn fenced_block_lines() {
    let text = "a\n```rust\nlet x = 1;\n# not heading\n```\nb";
    assert_eq!(
        kinds(text),
        vec![
            LineKind::Paragraph,
            LineKind::Fence,
            LineKind::Code,
            LineKind::Code,
            LineKind::Fence,
            LineKind::Paragraph,
        ]
    );
}

#[test]
fn unterminated_fence_runs_to_end() {
    assert_eq!(
        kinds("```\n- a\n**b**"),
        vec![LineKind::Fence, LineKind::Code, LineKind::Code]
    );
}

#[test]
fn code_lines_have_no_spans_and_full_content() {
    let infos = parse_document("```\n  **x** `y`\n```");
    assert!(infos[1].spans.is_empty());
    assert_eq!(infos[1].content, 0..11);
    assert_eq!(infos[1].marker, 0..0);
    assert_eq!(infos[1].indent, 2);
}

#[test]
fn fence_marker_and_info_string() {
    let infos = parse_document("```js\n```");
    assert_eq!(infos[0].marker, 0..3);
    assert_eq!(infos[0].content, 3..5);
}

#[test]
fn closing_fence_with_info_string_does_not_close() {
    assert_eq!(
        kinds("```\n```py\nx\n```"),
        vec![
            LineKind::Fence,
            LineKind::Code,
            LineKind::Code,
            LineKind::Fence
        ]
    );
}

#[test]
fn closing_fence_needs_at_least_opening_length() {
    assert_eq!(
        kinds("````\n```\n````\nx"),
        vec![
            LineKind::Fence,
            LineKind::Code,
            LineKind::Fence,
            LineKind::Paragraph
        ]
    );
}

#[test]
fn indented_fence() {
    assert_eq!(
        kinds("  ```\nx\n  ```"),
        vec![LineKind::Fence, LineKind::Code, LineKind::Fence]
    );
}

#[test]
fn inline_triple_backticks_with_text_is_not_fence() {
    assert_eq!(
        kinds("```a```\nx"),
        vec![LineKind::Paragraph, LineKind::Paragraph]
    );
}

#[test]
fn two_backticks_is_not_fence() {
    assert_eq!(kind("``"), LineKind::Paragraph);
}

#[test]
fn blank_line_inside_fence_is_code() {
    assert_eq!(
        kinds("```\n\n```"),
        vec![LineKind::Fence, LineKind::Code, LineKind::Fence]
    );
}

// ---- inline spans ------------------------------------------------------------

#[test]
fn bold_with_markers() {
    assert_eq!(spans("a **b** c"), vec![(Bold, "**b**", vec!["**", "**"])]);
    assert_eq!(styles("__b__"), vec![(Bold, "__b__")]);
}

#[test]
fn italic_star_and_underscore() {
    assert_eq!(
        styles("*i* and _j_"),
        vec![(Italic, "*i*"), (Italic, "_j_")]
    );
}

#[test]
fn bold_italic() {
    assert_eq!(
        spans("***x***"),
        vec![(BoldItalic, "***x***", vec!["***", "***"])]
    );
}

#[test]
fn strike() {
    assert_eq!(
        spans("~~gone~~"),
        vec![(Strike, "~~gone~~", vec!["~~", "~~"])]
    );
}

#[test]
fn single_tilde_is_plain() {
    assert!(spans("~5 apples~").is_empty());
}

#[test]
fn code_span() {
    assert_eq!(
        spans("run `cargo test` now"),
        vec![(Code, "`cargo test`", vec!["`", "`"])]
    );
}

#[test]
fn double_backtick_code_may_contain_backtick() {
    assert_eq!(styles("``a ` b``"), vec![(Code, "``a ` b``")]);
}

#[test]
fn no_styling_inside_code() {
    assert_eq!(styles("`**not bold**`"), vec![(Code, "`**not bold**`")]);
}

#[test]
fn code_span_hides_closing_emphasis() {
    // The `*` inside code cannot close the italic.
    assert!(styles("*a `*` b").iter().all(|(s, _)| *s == Code));
}

#[test]
fn link_markers() {
    assert_eq!(
        spans("see [docs](https://x.y/a_b) ok"),
        vec![(
            Link,
            "[docs](https://x.y/a_b)",
            vec!["[", "](https://x.y/a_b)"]
        )]
    );
}

#[test]
fn link_url_with_parens() {
    assert_eq!(
        styles("[w](https://en.wikipedia.org/wiki/A_(b))"),
        vec![(Link, "[w](https://en.wikipedia.org/wiki/A_(b))")]
    );
}

#[test]
fn bracket_without_url_is_plain() {
    assert!(spans("[x] and [y]").is_empty());
    assert!(spans("[x] (y)").is_empty());
    assert!(spans("[open(").is_empty());
}

#[test]
fn unclosed_delimiters_are_plain() {
    for line in ["**bold", "*it", "`code", "~~gone", "__x", "a ** b", "[t](u"] {
        assert!(spans(line).is_empty(), "{line:?}");
    }
}

#[test]
fn mismatched_lengths_do_not_pair() {
    assert!(spans("**a*").is_empty());
}

#[test]
fn whitespace_after_opener_is_not_emphasis() {
    assert!(spans("a * b * c").is_empty());
    assert!(spans("** x **").is_empty());
}

#[test]
fn whitespace_before_closer_is_not_emphasis() {
    assert!(spans("*a *").is_empty());
}

#[test]
fn intraword_underscore_is_plain() {
    assert!(spans("snake_case_name").is_empty());
    assert!(spans("my_var = 5").is_empty());
}

#[test]
fn math_multiplication_is_plain() {
    assert!(spans("2*3*4").is_empty());
    assert!(spans("width*height*2").is_empty());
    assert!(spans("2**3**2").is_empty());
}

#[test]
fn multiple_spans_sorted() {
    let s = one("**a** _b_ `c` ~~d~~ [e](f)");
    let starts: Vec<usize> = s.spans.iter().map(|s| s.range.start).collect();
    let mut sorted = starts.clone();
    sorted.sort();
    assert_eq!(starts, sorted);
    assert_eq!(s.spans.len(), 5);
    for pair in s.spans.windows(2) {
        assert!(pair[0].range.end <= pair[1].range.start);
    }
}

#[test]
fn nested_emphasis_reports_outer_span_only() {
    assert_eq!(styles("*a **b** c*"), vec![(Italic, "*a **b** c*")]);
}

#[test]
fn escaped_delimiters_are_plain() {
    assert!(spans(r"\*not\*").is_empty());
    assert!(spans(r"\`x\`").is_empty());
}

#[test]
fn escaped_closer_is_skipped() {
    assert_eq!(styles(r"*a\*b*"), vec![(Italic, r"*a\*b*")]);
}

#[test]
fn span_ranges_are_line_offsets_after_marker() {
    let info = one("- **x**");
    assert_eq!(info.spans[0].range, 2..7);
    assert_eq!(info.spans[0].markers, vec![2..4, 5..7]);
}

#[test]
fn spans_after_unicode_use_byte_offsets() {
    let line = "café **ñ**";
    let info = one(line);
    assert_eq!(&line[info.spans[0].range.clone()], "**ñ**");
}

#[test]
fn emphasis_next_to_unicode_letters_is_intraword() {
    assert!(spans("é*x*é").is_empty());
}

#[test]
fn emphasis_next_to_punctuation() {
    assert_eq!(styles("(*x*)."), vec![(Italic, "*x*")]);
}

#[test]
fn quote_and_task_content_has_spans() {
    assert_eq!(styles("> **q**"), vec![(Bold, "**q**")]);
    assert_eq!(styles("- [ ] `x`"), vec![(Code, "`x`")]);
}

#[test]
fn separators_and_fences_have_no_spans() {
    assert!(one("***").spans.is_empty());
    assert!(parse_document("```**a**")[0].spans.is_empty());
}

// ---- plain text / strip_markers --------------------------------------------------

#[test]
fn plain_text_drops_inline_markers() {
    assert_eq!(plain("## **Big** _plan_ for `x`"), "Big plan for x");
}

#[test]
fn plain_text_keeps_link_text_only() {
    assert_eq!(plain("- see [docs](http://a.b)!"), "see docs!");
}

#[test]
fn strip_markers_block_prefix() {
    assert_eq!(strip_markers("## Plan "), "Plan");
    assert_eq!(strip_markers("  - [x] done"), "done");
    assert_eq!(strip_markers("3. x"), "x");
    assert_eq!(strip_markers("> q"), "q");
    assert_eq!(strip_markers("---"), "");
    assert_eq!(strip_markers("plain"), "plain");
}

// ---- toggle_task --------------------------------------------------------------

#[test]
fn toggle_unchecked_to_checked_and_back() {
    assert_eq!(toggle_task("- [ ] buy").as_deref(), Some("- [x] buy"));
    assert_eq!(toggle_task("- [x] buy").as_deref(), Some("- [ ] buy"));
    assert_eq!(toggle_task("- [X] buy").as_deref(), Some("- [ ] buy"));
}

#[test]
fn toggle_preserves_indent_and_marker_char() {
    assert_eq!(toggle_task("\t  * [ ] a").as_deref(), Some("\t  * [x] a"));
}

#[test]
fn toggle_empty_task() {
    assert_eq!(toggle_task("- [ ]").as_deref(), Some("- [x]"));
}

#[test]
fn toggle_non_task_is_none() {
    for line in ["- buy", "buy", "[ ] buy", "1. [ ] x", ""] {
        assert_eq!(toggle_task(line), None, "{line:?}");
    }
}

#[test]
fn toggle_keeps_crlf() {
    assert_eq!(toggle_task("- [ ] a\r").as_deref(), Some("- [x] a\r"));
}

// ---- continuation -----------------------------------------------------------------

#[test]
fn continue_bullets() {
    assert_eq!(continuation("- item"), cont("- "));
    assert_eq!(continuation("* item"), cont("* "));
    assert_eq!(continuation("+ item"), cont("+ "));
}

#[test]
fn continue_nested_bullet_keeps_indent() {
    assert_eq!(continuation("    - item"), cont("    - "));
    assert_eq!(continuation("\t- item"), cont("\t- "));
}

#[test]
fn continue_task_is_unchecked() {
    assert_eq!(continuation("  - [x] done"), cont("  - [ ] "));
    assert_eq!(continuation("- [ ] todo"), cont("- [ ] "));
}

#[test]
fn continue_ordered_increments() {
    assert_eq!(continuation("3. x"), cont("4. "));
    assert_eq!(continuation("9) x"), cont("10) "));
    assert_eq!(continuation("  1. x"), cont("  2. "));
}

#[test]
fn continue_quotes() {
    assert_eq!(continuation("> q"), cont("> "));
    assert_eq!(continuation("> > q"), cont("> > "));
    assert_eq!(continuation(">q"), cont("> "));
}

#[test]
fn empty_items_end_the_list() {
    for line in [
        "- ", "  - ", "- [ ] ", "- [x]", "4. ", "> ", ">", "> >", "-   ",
    ] {
        assert_eq!(continuation(line), Continuation::EndList, "{line:?}");
    }
}

#[test]
fn non_list_lines_have_no_continuation() {
    for line in ["text", "# Heading", "---", "", "-", "1.5", "```"] {
        assert_eq!(continuation(line), Continuation::None, "{line:?}");
    }
}

#[test]
fn continuation_ignores_trailing_cr() {
    assert_eq!(continuation("- a\r"), cont("- "));
}
