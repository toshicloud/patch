use super::*;

fn edit(text: &str, old: &str, new: &str) -> Result<String, usize> {
    let places = locate(text, old);
    if places.len() == 1 {
        Ok(replace(text, &places, new))
    } else {
        Err(places.len())
    }
}

#[test]
fn an_exact_place_is_taken_before_the_retry_is_tried() {
    // The file holds the text once exactly and once in typographic quotes: the exact place applies, alone.
    let text = "say('one')\nsay(\u{2018}one\u{2019})\n";
    assert_eq!(
        edit(text, "'one'", "'two'"),
        Ok("say('two')\nsay(\u{2018}one\u{2019})\n".to_owned())
    );
}

#[test]
fn typographic_variants_locate_a_place_the_file_holds_in_its_own_form() {
    let text = "say(\u{2018}one\u{2019})\n";
    assert_eq!(
        edit(text, "say('one')", "say('two')"),
        Ok("say('two')\n".to_owned())
    );
    // A double quote is not a single one, so one place of two is found; twin: two such places refuse with their
    // number.
    assert_eq!(
        edit("\u{2018}one\u{2019} \u{201C}one\u{201D}", "'one'", "x"),
        Ok("x \u{201C}one\u{201D}".to_owned())
    );
    assert_eq!(
        edit("\u{2018}one\u{2019} \u{2018}one\u{2019}", "'one'", "x"),
        Err(2)
    );
    // Dashes and the typographic spaces.
    assert_eq!(
        edit("a\u{2013}b\u{00A0}c", "a-b c", "z"),
        Ok("z".to_owned())
    );
}

#[test]
fn u1680_u2000_and_u2001_are_not_spaces_within_a_line() {
    for c in ['\u{1680}', '\u{2000}', '\u{2001}', '\u{200B}'] {
        let text = format!("a{c}= 1\nb = 2\n");
        assert_eq!(
            edit(&text, "a = 1\nb = 2", "a = 3\nb = 2"),
            Err(0),
            "{c:?} within the line"
        );
    }
}

#[test]
fn the_last_way_ignores_trailing_whitespace_as_trim_end_does() {
    for c in [
        '\u{000B}', '\u{000C}', '\u{FEFF}', '\u{1680}', '\u{2000}', '\u{2001}', '\u{2028}',
        '\u{2029}', ' ', '\t', '\u{3000}',
    ] {
        let text = format!("a = 1{c}\nb = 2\n");
        assert_eq!(
            edit(&text, "a = 1\nb = 2", "a = 3\nb = 2"),
            Ok("a = 3\nb = 2\n".to_owned()),
            "{c:?} at the end"
        );
    }
    // Twins: characters other trimming functions take for whitespace, which trimEnd keeps.
    for c in [
        '\u{001F}', '\u{001C}', '\u{200B}', '\u{001E}', '\u{001D}', '\u{0085}',
    ] {
        let text = format!("a = 1{c}\nb = 2\n");
        assert_eq!(
            edit(&text, "a = 1\nb = 2", "a = 3\nb = 2"),
            Err(0),
            "{c:?} at the end"
        );
    }
}

#[test]
fn a_lone_carriage_return_ending_the_place_stays_where_old_string_has_no_line_break_at_its_end() {
    assert_eq!(
        edit("a = 1 \nb = 2\r", "a = 1\nb = 2", "a = 3\nb = 2"),
        Ok("a = 3\nb = 2\r".to_owned())
    );
    // Twin: U+0085 is not trailing whitespace.
    assert_eq!(
        edit("a = 1 \nb = 2\u{0085}", "a = 1\nb = 2", "a = 3\nb = 2"),
        Err(0)
    );
}

#[test]
fn the_last_way_reads_typographic_variants_too_and_ignores_trailing_space_in_old_string() {
    let text = "x = \u{2018}a\u{2019}  \ny = 1\n";
    assert_eq!(edit(text, "x = 'a'\ny = 1", "z"), Ok("z\n".to_owned()));
    assert_eq!(
        edit("a = 1\nb = 2\n", "a = 1   \nb = 2", "z"),
        Ok("z\n".to_owned())
    );
}

#[test]
fn the_typographic_way_wins_over_the_trailing_one() {
    // One place by each way: the typographic one is taken, and the other stays.
    let text = "q(\u{2018}a\u{2019})\nnext\nq('a') \nnext\n";
    assert_eq!(
        edit(text, "q('a')\nnext", "done"),
        Ok("done\nq('a') \nnext\n".to_owned())
    );
}

#[test]
fn old_string_ending_in_a_line_break_takes_the_line_feed_of_the_place() {
    assert_eq!(edit("a  \nb\n", "a\n", "c\n"), Ok("c\nb\n".to_owned()));
}

#[test]
fn crlf_endings_are_written_as_the_file_has_them() {
    let text = "a = 1\r\nb = 2\r\n";
    let (old, new) = (crlf("a = 1\nb = 2"), crlf("a = 3\nb = 2"));
    assert_eq!(edit(text, &old, &new), Ok("a = 3\r\nb = 2\r\n".to_owned()));
    // The last way strips a CRLF's carriage return before it trims the line.
    assert_eq!(
        edit("a = 1 \r\nb = 2\r\n", &old, &new),
        Ok("a = 3\r\nb = 2\r\n".to_owned())
    );
}

#[test]
fn places_never_overlap() {
    assert_eq!(locate("aaaa", "aa").len(), 2);
    assert_eq!(locate("x\nx\nx\n", "x\nx").len(), 1);
}

#[test]
fn previews_merge_adjacent_and_overlapping_context_without_repeating_lines() {
    let text = "outside\nabove\n  padded  \r\n\thit\r\nbody\nafter\nshared\nnext\n  hit\n    hit\nend\nbelow\noutside\n";
    let places = locate(text, "hit");
    let preview = edit_hints::match_previews(text, &places);
    assert!(preview.starts_with("Matches:\n- lines 2-12 (match at line 4, line 9, line 10):"));
    assert!(preview.contains("  3:   padded  \n  4: \thit\n"));
    assert_eq!(preview.matches("shared").count(), 1);
    assert!(preview.ends_with("  12: below"));
    assert!(!preview.contains("outside"));
}

#[test]
fn previews_bound_bytes_preserve_the_first_window_and_list_overflow_locations() {
    let line = format!("{}😀tail", "a".repeat(159));
    let text = format!("{line}\n{line}\nhit\n{line}\n{line}\ngap\n").repeat(7);
    let preview = edit_hints::match_previews(&text, &locate(&text, "hit"));
    assert!(preview.len() <= 2048);
    assert!(preview.contains("lines 1-5 (match at line 3)"));
    assert!(preview.contains(&format!("  5: {}…", "a".repeat(159))));
    assert!(!preview.contains('😀'));
    assert!(preview.contains("- line 27: hit"));
    assert!(preview.ends_with("(+2 more at lines 33, 39)"));

    let wide = "界".repeat(160);
    let text = format!("{wide}\n{wide}\nhit {wide}\n{wide}\n{wide}\n");
    let preview = edit_hints::match_previews(&text, &locate(&text, "hit"));
    assert!(preview.len() <= 2048);
    assert!(
        preview.contains("  1: 界") && preview.contains("  3: hit ") && preview.contains("  5: 界")
    );
}

#[test]
fn one_line_typo_shows_verbatim_context_only_in_small_files() {
    let text = "outside\nabove\nfn f() {\n\t  dispatch_request(payload);  \n}\nbelow\noutside\n";
    let typo = "dispatch_requset(payload);";
    let hint = miss_hint(text, typo, "").unwrap();
    assert!(hint.contains("  2: above\n  3: fn f() {\n  4: \t  dispatch_request(payload);  \n"));
    assert!(hint.ends_with("  6: below"));
    assert!(!hint.contains("outside"));
    assert!(miss_hint(&format!("{text}{}", "x".repeat(200 * 1024)), typo, "").is_none());
}

#[test]
fn multiline_miss_falls_back_to_four_lines_around_the_longest_distinct_anchor() {
    let text = "outside\nabove\na\nb\nc\n  dispatch_request(payload);\nd\ne\nf\nbelow\noutside\n";
    let file_lines: Vec<_> = text.lines().collect();
    for anchor in ["dispatch_request(payload);", "dispatch_requset(payload);"] {
        let search = [
            "missing",
            "--------------------------------",
            anchor,
            "wrong",
        ];
        assert!(voted_lines(&file_lines, &search).is_none());
        let hint = miss_hint(text, &search.join("\n"), "").unwrap();
        assert!(hint.starts_with("Nearest lines:"), "{hint}");
        assert!(hint.contains("lines 2-10 (match at line 6)"), "{hint}");
        assert!(hint.contains("  6:   dispatch_request(payload);"), "{hint}");
        assert!(hint.ends_with("  10: below"), "{hint}");
        assert!(!hint.contains("outside"), "{hint}");
    }
}

#[test]
fn multiline_miss_clamps_fuzzy_anchor_context_to_real_file_lines() {
    let text = "dispatch_request(payload);\r\nlast\r\n";
    let old = "10: missing\r\n11: dispatch_requset(payload);\r\n12: wrong\r\n";
    let hint = miss_hint(text, old, "").unwrap();
    assert!(hint.contains("omit prefixes"), "{hint}");
    assert!(
        hint.contains("Nearest lines:\n- lines 1-2 (match at line 1)"),
        "{hint}"
    );
    assert!(hint.ends_with("  2: last"), "{hint}");
}

#[test]
fn multiline_miss_retries_after_a_duplicated_anchor() {
    let repeated = "let configuration = load_default_configuration();";
    let text = format!("{repeated}\n{repeated}\ndispatch_request(payload);");
    // Repeated queries should use one attempt, not crowd out the unique anchor.
    let old = format!("{repeated}\n").repeat(4) + "dispatch_requset(payload);";
    let hint = miss_hint(&text, &old, "").unwrap();
    assert!(hint.contains("match at line 3"), "{hint}");
}

#[test]
fn multiline_miss_prefers_code_over_a_long_divider() {
    let divider = "// ================== x ==================";
    let text = format!("{divider}\ndispatch_request(payload);");
    let old = format!("{divider}\nmissing\ndispatch_requset(payload);");
    let hint = miss_hint(&text, &old, "").unwrap();
    assert!(hint.contains("match at line 2"), "{hint}");
}

#[test]
fn multiline_miss_skips_anchors_over_the_byte_or_work_budget() {
    for (length, rows) in [(200 * 1024 + 1, 2), (1_001, 1_000)] {
        let text = format!("dispatch_request(payload);\n{}", "x\n".repeat(rows - 1));
        let old = format!("{}\ndispatch_requset(payload);", "z".repeat(length));
        let hint = miss_hint(&text, &old, "").unwrap();
        assert!(hint.contains("match at line 1"), "{hint}");
    }
}

#[test]
fn multiline_miss_limits_distinct_anchor_attempts_to_four() {
    let text = "dispatch_request(payload);";
    let misses = [
        "aaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "bbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "ccccccccccccccccccccccccccc",
        "ddddddddddddddddddddddddddd",
    ];
    let old = |n| format!("{}\ndispatch_requset(payload);", misses[..n].join("\n"));
    assert!(miss_hint(text, &old(3), "").is_some());
    assert!(miss_hint(text, &old(4), "").is_none());
}

#[test]
fn multiline_miss_handles_empty_and_single_line_files() {
    let old = "missing\ndispatch_requset(payload);\nwrong";
    assert!(miss_hint("", old, "").is_none());
    let hint = miss_hint("dispatch_request(payload);", old, "").unwrap();
    assert_eq!(
        hint,
        "Nearest lines:\n- lines 1-1 (match at line 1):\n  1: dispatch_request(payload);"
    );
}

#[test]
fn multiline_miss_shows_the_aligned_span_and_one_line_of_context() {
    let text = "outside\nabove\nactual start\nkeep\nalso keep\nactual end\nbelow\noutside\n";
    let old = "wrong start\nkeep\nalso keep\nwrong end\n";
    assert_eq!(
        miss_hint(text, old, "").unwrap(),
        "Nearest lines:\n2: above\n3: actual start\n4: keep\n5: also keep\n6: actual end\n7: below"
    );
    assert_eq!(
        miss_hint(text, "also keep\nwrong end", "").unwrap(),
        "Nearest lines:\n4: keep\n5: also keep\n6: actual end\n7: below"
    );
}

#[test]
fn multiline_miss_caps_the_aligned_window_at_twelve_lines() {
    let text = format!("above\nkeep\n{}actual end\nbelow\n", "}\n".repeat(12));
    let old = format!("keep\n{}wrong end", "{\n".repeat(12));
    let hint = miss_hint(&text, &old, "").unwrap();
    assert!(
        hint.starts_with("Nearest lines:\n1: above\n2: keep\n"),
        "{hint}"
    );
    assert_eq!(hint.lines().skip(1).count(), 12);
    assert!(hint.ends_with("12: }"), "{hint}");
}

#[test]
fn multiline_miss_keeps_late_votes_after_a_non_distinct_prefix() {
    let prefix = "}\n".repeat(12);
    let text = format!("{prefix}alpha\nbeta\nactual\ndelta\nepsilon\nzeta\neta\ntheta\nbelow\n");
    let old = format!("{prefix}alpha\nbeta\nwrong\ndelta\nepsilon\nzeta\neta\ntheta");
    let hint = miss_hint(&text, &old, "").unwrap();
    assert_eq!(hint.lines().skip(1).count(), 12);
    assert!(
        hint.contains("12: }\n13: alpha\n14: beta\n15: actual"),
        "{hint}"
    );
    assert!(hint.ends_with("20: theta\n21: below"), "{hint}");
}

#[test]
fn miss_hint_handles_unicode_numbers_negative_start_tie_order_and_utf16_cut() {
    // 19 UTF-16 units is too short for already-applied; 20 triggers it with 1-based line and count.
    let text = "12345678901234567890\n";
    assert!(miss_hint(text, "zzz", "1234567890123456789").is_none());
    assert_eq!(
        miss_hint(text, "zzz", "12345678901234567890").as_deref(),
        Some(
            "newString is already in the file at line 1 (1 match), so this edit may already be applied."
        )
    );

    // Non-ASCII numeric chars (½, Ⅻ) vote, whereas punctuation (_, $) do not.
    assert!(miss_hint("½\nother\n", "½\nmiss\n", "x").is_some());
    assert!(miss_hint("_\nother\n", "_\nmiss\n", "x").is_none());

    // Start before line 0: only the second line of oldString exists at file line 1.
    let neg = miss_hint("line_one\nline_two\n", "missing_before\nline_one\n", "x").unwrap();
    assert_eq!(neg, "Nearest lines:\n1: line_one\n2: line_two");

    // Tie-breaker keeps the start that received its first vote first (even if later in file).
    let tied = miss_hint("first\nspacer\nsecond\n", "second\nfirst\n", "x").unwrap();
    assert_eq!(tied, "Nearest lines:\n2: spacer\n3: second");

    // Cut at 200 UTF-16 units drops a split surrogate pair cleanly.
    let emoji_line = format!("{}😀tail", "a".repeat(199));
    let cut = cut_utf16(&emoji_line, 200);
    assert_eq!(cut, format!("{}…", "a".repeat(199)));
}

#[test]
fn miss_hint_reports_line_number_count_and_pass3_pass4_already_applied() {
    // Single exact match on line 3.
    let single = "line 1\nline 2\n    return compute_value(42);\nline 4\n";
    assert_eq!(
        miss_hint(
            single,
            "    return compute_value(10);",
            "    return compute_value(42);"
        )
        .as_deref(),
        Some(
            "newString is already in the file at line 3 (1 match), so this edit may already be applied."
        )
    );

    // Multiple exact matches: reports count and first 1-based line.
    let multi =
        "fn a() {\n    return compute_value(42);\n}\nfn b() {\n    return compute_value(42);\n}\n";
    assert_eq!(
        miss_hint(
            multi,
            "    return compute_value(10);",
            "    return compute_value(42);"
        )
        .as_deref(),
        Some(
            "newString is already in the file (2 matches, first at line 2); verify whether this edit was already applied or matched another region."
        )
    );

    // Pass 3 (trailing whitespace differs between file and newString): still detected with exact line.
    let pass3 = "header\nlet alpha = 123456;   \nlet beta = 789012;\n";
    assert_eq!(
        miss_hint(
            pass3,
            "let alpha = 0;\nlet beta = 0;",
            "let alpha = 123456;\nlet beta = 789012;"
        )
        .as_deref(),
        Some(
            "newString is already in the file at line 2 (1 match), so this edit may already be applied."
        )
    );

    // Pass 4 (re-indented block written via reindent_replacement, including tabs/step rescaling).
    let pass4_spaces =
        "fn outer() {\n        if ready {\n            dispatch_request(payload);\n        }\n}\n";
    assert_eq!(
        miss_hint(
            pass4_spaces,
            "if ready {\n    old_call(payload);\n}",
            "if ready {\n    dispatch_request(payload);\n}",
        )
        .as_deref(),
        Some(
            "newString is already in the file at line 2 (1 match), so this edit may already be applied."
        )
    );
    let pass4_rescaled = "if top:\n  if ready:\n    dispatch_request(payload)\n";
    assert_eq!(
        miss_hint(
            pass4_rescaled,
            "    if ready:\n        old_call(payload)",
            "    if ready:\n        dispatch_request(payload)",
        )
        .as_deref(),
        Some(
            "newString is already in the file at line 2 (1 match), so this edit may already be applied."
        )
    );

    // Pass 4a with multiple matches (same relative indent, different base indents) reports count and first line.
    let pass4a_multi = "fn a() {\n    if ready {\n        dispatch_request(payload);\n    }\n}\nfn b() {\n        if ready {\n            dispatch_request(payload);\n        }\n}\n";
    assert_eq!(
        miss_hint(
            pass4a_multi,
            "if ready {\n    old_call(payload);\n}",
            "if ready {\n    dispatch_request(payload);\n}",
        )
        .as_deref(),
        Some(
            "newString is already in the file (2 matches, first at line 2); verify whether this edit was already applied or matched another region."
        )
    );
    // Pass 4b with multiple matches (neither matching 4-space relative indent) also reports count and first line.
    let pass4b_multi = "fn a() {\n\tif ready {\n\t\tdispatch_request(payload);\n\t}\n}\nfn b() {\n  if ready {\n    dispatch_request(payload);\n  }\n}\n";
    assert_eq!(
        miss_hint(
            pass4b_multi,
            "if ready {\n    old_call(payload);\n}",
            "if ready {\n    dispatch_request(payload);\n}",
        )
        .as_deref(),
        Some(
            "newString is already in the file (2 matches, first at line 2); verify whether this edit was already applied or matched another region."
        )
    );

    // Trailing newline requirement preserved: extra '\n' absent from file must not false-positive.
    let one_nl = "def f(x):\n    return x * 2 + 10000\n";
    assert!(miss_hint(one_nl, "    return x + 2", "    return x * 2 + 10000\n\n").is_none());
    let two_nl = "def f(x):\n    return x * 2 + 10000\n\n";
    assert_eq!(
        miss_hint(two_nl, "    return x + 2", "    return x * 2 + 10000\n\n").as_deref(),
        Some(
            "newString is already in the file at line 2 (1 match), so this edit may already be applied."
        )
    );

    // Short newString (< 20 trimmed UTF-16 units) never triggers already-applied even via Pass 3/4.
    let short_file = "fn a() {\n    let x = 1234567;\n}\n";
    assert!(miss_hint(short_file, "zzz", "let x = 1234567;").is_none());
}

#[test]
fn fuzzy_hint_requires_dominant_margin_min_length_and_bounded_work() {
    // Two near-equal fuzzy candidates diagnose ambiguity instead of silently picking the first.
    let ambig = "header\n    dispatch_request(payload_alpha);\nspacer\n    dispatch_request(payload_beta);\nfooter\n";
    let hint = miss_hint(ambig, "    dispatch_requset(payload_gamma);", "").unwrap();
    assert!(hint.starts_with("Ambiguous nearest lines"), "{hint}");
    assert!(hint.contains("line 2") && hint.contains("line 4"), "{hint}");

    // A single dominant winner still reports Nearest lines.
    let dominant = "header\n    dispatch_request(payload_alpha);\nfooter\n";
    let win = miss_hint(dominant, "    dispatch_requset(payload_alpha);", "").unwrap();
    assert!(win.starts_with("Nearest lines:"), "{win}");
    assert!(win.contains("dispatch_request(payload_alpha);"), "{win}");

    // Runner-up just below the score threshold (10/17 = 0.588 vs 9/17 = 0.529, gap 0.059 < 0.08) returns None.
    let borderline = "abcdefghijkXXXXXXX\nabcdefghijYYYYYYYY\n";
    assert!(miss_hint(borderline, "abcdefghijklmnopqr", "").is_none());

    // Short fuzzy queries (< 10 non-whitespace chars) fail safely while exact matching still works.
    let short_text = "dispatch_alpha();\nlet x = 1;\n";
    assert!(miss_hint(short_text, "dispatch_", "").is_none());
    assert!(miss_hint(short_text, "let x = 2", "").is_none());
    assert_eq!(locate_lf_view(short_text, "let x = 1;"), vec![18..28]);

    // Oversized line count (> 5000 lines, even under 200 KiB) guards fuzzy nearest().
    let many_lines = format!(
        "{}{}",
        "x\n".repeat(5_001),
        "dispatch_request(payload_alpha);\n"
    );
    assert!(many_lines.len() < 200 * 1024);
    assert!(miss_hint(&many_lines, "dispatch_requset(payload_alpha);", "").is_none());

    // Oversized O(L^2) duplicate-line input guards voted_lines().
    let repeated_file = "let value = compute();\n".repeat(400);
    let repeated_query = "let value = compute();\n".repeat(300) + "missing_tail_line();\n";
    assert!(miss_hint(&repeated_file, &repeated_query, "").is_none());
}
