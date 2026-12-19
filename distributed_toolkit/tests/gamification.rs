//! Gamification aggregate lifecycle and idempotency.

use distributed::{AggregateBuilder, InMemoryRepository};
use distributed_toolkit::gamification::{
    skool_level_thresholds, Achievement, AchievementKind, CommunityLeaderboard, LeaderboardWindow,
    PointsLedger, Streak, StreakCadence,
};

#[tokio::test]
async fn points_achievements_streaks_and_leaderboard_round_trip() {
    let ledgers = InMemoryRepository::new().aggregate::<PointsLedger>();
    let mut ledger = PointsLedger::default();
    ledger
        .open("led-1", "org-1", "user-1", skool_level_thresholds())
        .unwrap();
    ledger.award_points("post-1", 5, "post").unwrap();
    ledger.award_points("post-1", 5, "post").unwrap();
    ledgers.publish_events().commit(&mut ledger).await.unwrap();
    let loaded = ledgers.get("led-1").await.unwrap().unwrap();
    assert_eq!(loaded.points, 5);
    assert_eq!(loaded.level, 2);

    let achievements = InMemoryRepository::new().aggregate::<Achievement>();
    let mut achievement = Achievement::default();
    achievement
        .define(
            "ach-1",
            "org-1",
            "user-1",
            "First post",
            AchievementKind::SingleShot,
            1,
        )
        .unwrap();
    achievement.record_progress("post-1", 1).unwrap();
    achievements
        .publish_events()
        .commit(&mut achievement)
        .await
        .unwrap();
    assert!(achievements.get("ach-1").await.unwrap().unwrap().unlocked);

    let streaks = InMemoryRepository::new().aggregate::<Streak>();
    let mut streak = Streak::default();
    streak
        .open(
            "st-1",
            "org-1",
            "user-1",
            StreakCadence::Daily,
            1,
            1,
            vec![2],
        )
        .unwrap();
    streak.record_activity("d0", 0).unwrap();
    streak.record_activity("d1", 86_400_000).unwrap();
    streaks.publish_events().commit(&mut streak).await.unwrap();
    assert_eq!(streaks.get("st-1").await.unwrap().unwrap().current, 2);

    let boards = InMemoryRepository::new().aggregate::<CommunityLeaderboard>();
    let mut board = CommunityLeaderboard::default();
    board.open("org-1").unwrap();
    board.record_points("user-1", "post-1", 5, 1).unwrap();
    boards.publish_events().commit(&mut board).await.unwrap();
    let loaded = boards.get("org-1").await.unwrap().unwrap();
    let ranks = loaded.rankings(LeaderboardWindow::AllTime, 1);
    assert_eq!(ranks[0].subject_id, "user-1");
    assert_eq!(ranks[0].points, 5);
}
