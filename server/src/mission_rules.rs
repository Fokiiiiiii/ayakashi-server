/// Client enum value for MissionCategory::Recommendation.
pub const RECOMMENDATION_MISSION_CATEGORY: i64 = 8;

// Unknown condition IDs stay unsupported until their semantics are verified.
const NON_STORY_RECOMMENDATION_CONDITIONS: &[i64] =
    &[4, 6, 26, 28, 29, 30, 31, 32, 35, 37, 47, 49, 50, 61];

/// Checks completion using a progress rate already computed from server state.
pub fn is_completed_non_story_beginner_mission(
    mission_category: i64,
    completion_condition: i64,
    server_progress_rate: f64,
) -> bool {
    mission_category == RECOMMENDATION_MISSION_CATEGORY
        && NON_STORY_RECOMMENDATION_CONDITIONS.contains(&completion_condition)
        && server_progress_rate.is_finite()
        && server_progress_rate >= 1.0
}
