#[path = "../src/mission_rules.rs"]
mod mission_rules;

use mission_rules::is_completed_non_story_beginner_mission;

#[test]
fn completed_non_story_beginner_conditions_are_accepted() {
    for condition in [4, 6, 26, 28, 29, 30, 31, 32, 35, 37, 47, 49, 50, 61] {
        assert!(is_completed_non_story_beginner_mission(8, condition, 1.0));
    }
}

#[test]
fn story_unknown_and_other_category_conditions_are_rejected() {
    assert!(!is_completed_non_story_beginner_mission(8, 2, 1.0));
    assert!(!is_completed_non_story_beginner_mission(8, 62, 1.0));
    assert!(!is_completed_non_story_beginner_mission(6, 4, 1.0));
}

#[test]
fn incomplete_or_non_finite_progress_is_rejected() {
    assert!(!is_completed_non_story_beginner_mission(8, 4, 0.99));
    assert!(!is_completed_non_story_beginner_mission(8, 4, f64::NAN));
    assert!(!is_completed_non_story_beginner_mission(
        8,
        4,
        f64::INFINITY
    ));
}
