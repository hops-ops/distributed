//! Portable friendship and directional blocks.
//!
//! Game workers can use this module without the `oidc` feature: it has no
//! HTTP client and no web-server dependency. Accounts stay on
//! [`crate::UserAccount`]; a game profile stores the account id.

mod block;
mod friendship;

pub use block::{block_id_for, Block, BlockState};
pub use friendship::{friendship_id_for, Friendship, FriendshipState};

/// Map a verified game ticket principal onto the shared account id.
pub fn account_id_for_game_ticket(issuer: &str, principal: &str) -> String {
    crate::crypto::user_id_for(issuer, principal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friendship_is_shared_by_either_direction_and_blocks_are_directional() {
        let mut friendship = Friendship::default();
        friendship.request("alice", "bob").unwrap();
        let id = friendship.friendship_id.clone();
        friendship.accept("bob").unwrap();
        assert!(friendship.accepted);
        assert_eq!(id, friendship_id_for("bob", "alice"));

        let mut block = Block::default();
        block.block("alice", "bob").unwrap();
        assert!(block.active);
        assert_ne!(block.block_id, block_id_for("bob", "alice"));
    }

    #[test]
    fn game_tickets_map_to_the_same_account_across_games() {
        let mob_pit = account_id_for_game_ticket("https://games.example", "alice");
        let second_game = account_id_for_game_ticket("https://games.example", "alice");
        let other = account_id_for_game_ticket("https://games.example", "bob");
        assert_eq!(mob_pit, second_game);
        assert_ne!(mob_pit, other);
    }
}
