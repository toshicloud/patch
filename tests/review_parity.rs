use serde_json::Value;
use toshi_patch::review::{
    analyze_diff, classify_file, detect_file_status, detect_review_badges, is_auto_folded_path,
    parse_and_order_unified_diff,
};

fn fixture() -> Value {
    serde_json::from_str(include_str!("../testdata/diff_review_cases.json"))
        .expect("shared golden fixture is valid JSON")
}

fn cases<'a>(fixture: &'a Value, key: &str) -> &'a [Value] {
    fixture[key]
        .as_array()
        .unwrap_or_else(|| panic!("fixture[{key}] must be an array"))
        .as_slice()
}

#[test]
fn classify_file_matches_shared_fixture() {
    for case in cases(&fixture(), "classify") {
        let path = case["path"].as_str().expect("classify path");
        let actual = serde_json::to_value(classify_file(path)).expect("serialize tier");
        assert_eq!(actual, case["expected"], "classify {path}");
    }
}

#[test]
fn auto_folded_matches_shared_fixture() {
    for case in cases(&fixture(), "autoFolded") {
        let path = case["path"].as_str().expect("autoFolded path");
        let actual = serde_json::to_value(is_auto_folded_path(path)).expect("serialize bool");
        assert_eq!(actual, case["expected"], "autoFolded {path}");
    }
}

#[test]
fn file_status_matches_shared_fixture() {
    for case in cases(&fixture(), "fileStatus") {
        let diff = case["diff"].as_str().expect("fileStatus diff");
        let actual = serde_json::to_value(detect_file_status(diff)).expect("serialize status");
        assert_eq!(actual, case["expected"], "fileStatus {diff:?}");
    }
}

#[test]
fn badges_match_shared_fixture() {
    for case in cases(&fixture(), "badges") {
        let path = case["path"].as_str().expect("badges path");
        let patch = case["patch"].as_str().expect("badges patch");
        let actual =
            serde_json::to_value(detect_review_badges(path, patch)).expect("serialize badges");
        assert_eq!(actual, case["expected"], "badges {path}");
    }
}

#[test]
fn analyze_matches_shared_fixture() {
    for case in cases(&fixture(), "analyze") {
        let id = case["id"].as_str().expect("analyze id");
        let path = case["path"].as_str().expect("analyze path");
        let patch = case["patch"].as_str().expect("analyze patch");
        let actual = serde_json::to_value(analyze_diff(id, path, patch)).expect("serialize review");
        assert_eq!(actual, case["expected"], "analyze {id} {path}");
    }
}

#[test]
fn parse_and_order_matches_shared_fixture() {
    for case in cases(&fixture(), "parseAndOrder") {
        let id_prefix = case["idPrefix"].as_str().expect("parseAndOrder idPrefix");
        let patch = case["patch"].as_str().expect("parseAndOrder patch");
        let actual = serde_json::to_value(parse_and_order_unified_diff(patch, id_prefix))
            .expect("serialize reviews");
        assert_eq!(actual, case["expected"], "parseAndOrder {id_prefix}");
    }
}
