//! Community aggregate lifecycle through the in-memory repository.

use distributed::{AggregateBuilder, InMemoryRepository};
use distributed_toolkit::community::{
    Board, BoardVisibility, Comment, CommunityActor, CommunityEvent, CreateBoard, CreateComment,
    CreateCommunityEvent, CreatePost, Post, PostingPermission, Reaction, ReactionTargetKind,
    RsvpStatus,
};
use distributed_toolkit::ModerationReview;

fn admin() -> CommunityActor {
    CommunityActor {
        principal_id: "admin".into(),
        is_org_member: true,
        is_moderator: true,
        is_admin: true,
        entitlement_keys: Vec::new(),
    }
}

#[tokio::test]
async fn board_post_comment_reaction_event_and_review_round_trip() {
    let boards = InMemoryRepository::new().aggregate::<Board>();
    let mut board = Board::default();
    board
        .create(
            CreateBoard {
                board_id: "b1".into(),
                org_id: "org-1".into(),
                name: "General".into(),
                visibility: BoardVisibility::Public,
                posting: PostingPermission::Members,
                entitlement_key: None,
            },
            &admin(),
        )
        .unwrap();
    boards.publish_events().commit(&mut board).await.unwrap();

    let posts = InMemoryRepository::new().aggregate::<Post>();
    let mut post = Post::default();
    post.create(
        CreatePost {
            post_id: "p1".into(),
            title: "Hello".into(),
            body: "World".into(),
            at_ms: 1,
        },
        &board,
        &CommunityActor::member("alice"),
    )
    .unwrap();
    post.flag(&CommunityActor::member("bob"), "spam", 2)
        .unwrap();
    posts.publish_events().commit(&mut post).await.unwrap();
    board.pin_post("p1", &admin()).unwrap();
    boards.publish_events().commit(&mut board).await.unwrap();

    let comments = InMemoryRepository::new().aggregate::<Comment>();
    let mut comment = Comment::default();
    comment
        .create(
            CreateComment {
                comment_id: "c1".into(),
                parent_comment_id: None,
                body: "Nice".into(),
                at_ms: 3,
            },
            &post,
            &CommunityActor::member("bob"),
        )
        .unwrap();
    comments
        .publish_events()
        .commit(&mut comment)
        .await
        .unwrap();

    let reactions = InMemoryRepository::new().aggregate::<Reaction>();
    let mut reaction = Reaction::default();
    reaction
        .add(
            &CommunityActor::member("alice"),
            ReactionTargetKind::Post,
            "p1",
            "👍",
        )
        .unwrap();
    reactions
        .publish_events()
        .commit(&mut reaction)
        .await
        .unwrap();

    let events = InMemoryRepository::new().aggregate::<CommunityEvent>();
    let mut event = CommunityEvent::default();
    event
        .create(
            CreateCommunityEvent {
                event_id: "e1".into(),
                org_id: "org-1".into(),
                board_id: Some("b1".into()),
                title: "Meetup".into(),
                description: String::new(),
                starts_at_ms: 10,
                ends_at_ms: 20,
                capacity: Some(1),
            },
            &admin(),
        )
        .unwrap();
    event
        .rsvp(&CommunityActor::member("alice"), RsvpStatus::Going)
        .unwrap();
    events.publish_events().commit(&mut event).await.unwrap();

    let reviews = InMemoryRepository::new().aggregate::<ModerationReview>();
    let mut review = ModerationReview::default();
    let (subject_type, subject_id) = distributed_toolkit::community::post_moderation_subject(&post);
    review
        .open("r1", subject_type, subject_id, "bob", 4)
        .unwrap();
    reviews.publish_events().commit(&mut review).await.unwrap();
    assert_eq!(
        reviews.get("r1").await.unwrap().unwrap().subject_type,
        "community.post"
    );
}
