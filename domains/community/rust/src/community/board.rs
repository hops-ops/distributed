//! Community boards (spaces) within an organization.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Who can see a board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BoardVisibility {
    #[default]
    Public,
    MembersOnly,
    EntitlementGated,
}

impl BoardVisibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::MembersOnly => "members_only",
            Self::EntitlementGated => "entitlement_gated",
        }
    }
}

/// Who may create posts on a board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PostingPermission {
    #[default]
    Members,
    Moderators,
    Admins,
}

impl PostingPermission {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Members => "members",
            Self::Moderators => "moderators",
            Self::Admins => "admins",
        }
    }
}

/// Caller context for board visibility and posting checks.
///
/// Aggregates do not load `Organization` or `Entitlement` streams; the command
/// handler fills this from those aggregates (or the session) before calling
/// domain rules.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommunityActor {
    pub principal_id: String,
    pub is_org_member: bool,
    pub is_moderator: bool,
    pub is_admin: bool,
    pub entitlement_keys: Vec<String>,
}

impl CommunityActor {
    pub fn member(principal_id: impl Into<String>) -> Self {
        Self {
            principal_id: principal_id.into(),
            is_org_member: true,
            is_moderator: false,
            is_admin: false,
            entitlement_keys: Vec::new(),
        }
    }

    pub fn holds_entitlement(&self, key: &str) -> bool {
        self.entitlement_keys.iter().any(|held| held == key)
    }
}

/// Public board state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct BoardState {
    pub board_id: String,
    pub org_id: String,
    pub name: String,
    pub visibility: String,
    pub posting: String,
    pub entitlement_key: Option<String>,
    pub pinned_post_ids: Vec<String>,
    pub archived: bool,
}

/// Space / category within an org tenant.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "board_id")]
pub struct Board {
    #[serde(skip, default)]
    pub entity: Entity,
    pub board_id: String,
    pub org_id: String,
    pub name: String,
    pub visibility: BoardVisibility,
    pub posting: PostingPermission,
    pub entitlement_key: Option<String>,
    pub pinned_post_ids: Vec<String>,
    pub archived: bool,
}

impl From<&Board> for BoardState {
    fn from(board: &Board) -> Self {
        Self {
            board_id: board.board_id.clone(),
            org_id: board.org_id.clone(),
            name: board.name.clone(),
            visibility: board.visibility.as_str().into(),
            posting: board.posting.as_str().into(),
            entitlement_key: board.entitlement_key.clone(),
            pinned_post_ids: board.pinned_post_ids.clone(),
            archived: board.archived,
        }
    }
}

impl Board {
    pub fn is_created(&self) -> bool {
        !self.board_id.is_empty()
    }

    pub fn is_pinned(&self, post_id: &str) -> bool {
        self.pinned_post_ids.iter().any(|id| id == post_id)
    }
}

/// Whether `actor` may read the board.
pub fn can_view(board: &Board, actor: &CommunityActor) -> bool {
    if !board.is_created() || board.archived {
        return false;
    }
    if actor.is_admin || actor.is_moderator {
        return true;
    }
    match board.visibility {
        BoardVisibility::Public => true,
        BoardVisibility::MembersOnly => actor.is_org_member,
        BoardVisibility::EntitlementGated => {
            actor.is_org_member
                && board
                    .entitlement_key
                    .as_deref()
                    .is_some_and(|key| actor.holds_entitlement(key))
        }
    }
}

/// Whether `actor` may create a post on the board.
pub fn can_post(board: &Board, actor: &CommunityActor) -> bool {
    if !can_view(board, actor) {
        return false;
    }
    match board.posting {
        PostingPermission::Members => actor.is_org_member || actor.is_admin,
        PostingPermission::Moderators => actor.is_moderator || actor.is_admin,
        PostingPermission::Admins => actor.is_admin,
    }
}

fn require_manager(actor: &CommunityActor) -> ToolkitResult<()> {
    if actor.is_admin || actor.is_moderator {
        Ok(())
    } else {
        Err(ToolkitError::rejected("moderator role required"))
    }
}

/// Create payload for a board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateBoard {
    pub board_id: String,
    pub org_id: String,
    pub name: String,
    pub visibility: BoardVisibility,
    pub posting: PostingPermission,
    pub entitlement_key: Option<String>,
}

#[sourced(
    entity,
    events = "BoardEvent",
    aggregate_type = "toolkit.board",
    domain_state = BoardState,
)]
impl Board {
    pub fn create(&mut self, spec: CreateBoard, actor: &CommunityActor) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("board already exists"));
        }
        require_manager(actor)?;
        let spec = CreateBoard {
            board_id: require_nonempty(&spec.board_id, "board_id")?,
            org_id: require_nonempty(&spec.org_id, "org_id")?,
            name: require_nonempty(&spec.name, "name")?,
            visibility: spec.visibility,
            posting: spec.posting,
            entitlement_key: normalize_entitlement(spec.visibility, spec.entitlement_key)?,
        };
        self.record_created(spec)?;
        Ok(())
    }

    #[event("toolkit.board.created", version = 1, domain)]
    fn record_created(&mut self, spec: CreateBoard) {
        self.entity.set_id(&spec.board_id);
        self.board_id = spec.board_id;
        self.org_id = spec.org_id;
        self.name = spec.name;
        self.visibility = spec.visibility;
        self.posting = spec.posting;
        self.entitlement_key = spec.entitlement_key;
        self.pinned_post_ids = Vec::new();
        self.archived = false;
    }

    pub fn set_visibility(
        &mut self,
        visibility: BoardVisibility,
        entitlement_key: Option<String>,
        actor: &CommunityActor,
    ) -> ToolkitResult<()> {
        self.require_live()?;
        require_manager(actor)?;
        let entitlement_key = normalize_entitlement(visibility, entitlement_key)?;
        if self.visibility == visibility && self.entitlement_key == entitlement_key {
            return Ok(());
        }
        self.record_visibility_set(visibility, entitlement_key)?;
        Ok(())
    }

    #[event("toolkit.board.visibility_set", version = 1, domain)]
    fn record_visibility_set(
        &mut self,
        visibility: BoardVisibility,
        entitlement_key: Option<String>,
    ) {
        self.visibility = visibility;
        self.entitlement_key = entitlement_key;
    }

    pub fn set_posting(
        &mut self,
        posting: PostingPermission,
        actor: &CommunityActor,
    ) -> ToolkitResult<()> {
        self.require_live()?;
        require_manager(actor)?;
        if self.posting == posting {
            return Ok(());
        }
        self.record_posting_set(posting)?;
        Ok(())
    }

    #[event("toolkit.board.posting_set", version = 1, domain)]
    fn record_posting_set(&mut self, posting: PostingPermission) {
        self.posting = posting;
    }

    pub fn pin_post(&mut self, post_id: &str, actor: &CommunityActor) -> ToolkitResult<()> {
        self.require_live()?;
        require_manager(actor)?;
        let post_id = require_nonempty(post_id, "post_id")?;
        if self.is_pinned(&post_id) {
            return Ok(());
        }
        self.record_pinned(post_id)?;
        Ok(())
    }

    #[event("toolkit.board.pinned", version = 1, domain)]
    fn record_pinned(&mut self, post_id: String) {
        self.pinned_post_ids.push(post_id);
    }

    pub fn unpin_post(&mut self, post_id: &str, actor: &CommunityActor) -> ToolkitResult<()> {
        self.require_live()?;
        require_manager(actor)?;
        let post_id = require_nonempty(post_id, "post_id")?;
        if !self.is_pinned(&post_id) {
            return Ok(());
        }
        self.record_unpinned(post_id)?;
        Ok(())
    }

    #[event("toolkit.board.unpinned", version = 1, domain)]
    fn record_unpinned(&mut self, post_id: String) {
        self.pinned_post_ids.retain(|id| id != &post_id);
    }

    pub fn archive(&mut self, actor: &CommunityActor) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("board not found"));
        }
        require_manager(actor)?;
        if self.archived {
            return Ok(());
        }
        self.record_archived()?;
        Ok(())
    }

    #[event("toolkit.board.archived", version = 1, domain)]
    fn record_archived(&mut self) {
        self.archived = true;
    }

    fn require_live(&self) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("board not found"));
        }
        if self.archived {
            return Err(ToolkitError::rejected("board is archived"));
        }
        Ok(())
    }
}

fn normalize_entitlement(
    visibility: BoardVisibility,
    entitlement_key: Option<String>,
) -> ToolkitResult<Option<String>> {
    match visibility {
        BoardVisibility::EntitlementGated => {
            let key = entitlement_key.unwrap_or_default();
            Ok(Some(require_nonempty(&key, "entitlement_key")?))
        }
        BoardVisibility::Public | BoardVisibility::MembersOnly => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn admin() -> CommunityActor {
        CommunityActor {
            principal_id: "admin".into(),
            is_org_member: true,
            is_moderator: true,
            is_admin: true,
            entitlement_keys: Vec::new(),
        }
    }

    fn member(id: &str) -> CommunityActor {
        CommunityActor::member(id)
    }

    #[test]
    fn public_board_is_visible_and_members_can_post() {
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
        let guest = CommunityActor {
            principal_id: "guest".into(),
            ..CommunityActor::default()
        };
        assert!(can_view(&board, &guest));
        assert!(!can_post(&board, &guest));
        assert!(can_post(&board, &member("alice")));
    }

    #[test]
    fn members_only_and_entitlement_gated_visibility() {
        let mut board = Board::default();
        board
            .create(
                CreateBoard {
                    board_id: "b1".into(),
                    org_id: "org-1".into(),
                    name: "VIP".into(),
                    visibility: BoardVisibility::MembersOnly,
                    posting: PostingPermission::Members,
                    entitlement_key: None,
                },
                &admin(),
            )
            .unwrap();
        let guest = CommunityActor {
            principal_id: "guest".into(),
            ..CommunityActor::default()
        };
        assert!(!can_view(&board, &guest));
        assert!(can_view(&board, &member("alice")));

        board
            .set_visibility(
                BoardVisibility::EntitlementGated,
                Some("pro".into()),
                &admin(),
            )
            .unwrap();
        assert!(!can_view(&board, &member("alice")));
        let mut paid = member("alice");
        paid.entitlement_keys.push("pro".into());
        assert!(can_view(&board, &paid));
        assert!(can_post(&board, &paid));
    }

    #[test]
    fn posting_permission_and_pins_are_idempotent() {
        let mut board = Board::default();
        board
            .create(
                CreateBoard {
                    board_id: "b1".into(),
                    org_id: "org-1".into(),
                    name: "Announce".into(),
                    visibility: BoardVisibility::Public,
                    posting: PostingPermission::Moderators,
                    entitlement_key: None,
                },
                &admin(),
            )
            .unwrap();
        assert!(!can_post(&board, &member("alice")));
        board.pin_post("p1", &admin()).unwrap();
        board.pin_post("p1", &admin()).unwrap();
        assert_eq!(board.pinned_post_ids, vec!["p1".to_string()]);
        board.unpin_post("p1", &admin()).unwrap();
        board.unpin_post("p1", &admin()).unwrap();
        assert!(board.pinned_post_ids.is_empty());
        assert!(board.pin_post("p1", &member("alice")).is_err());
        board.archive(&admin()).unwrap();
        assert!(!can_view(&board, &admin()));
    }
}
