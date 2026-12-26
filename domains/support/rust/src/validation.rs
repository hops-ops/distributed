//! Shared validation for toolkit command inputs.

/// Longest display name a profile or session may carry.
pub const DISPLAY_NAME_MAX: usize = 32;
/// Shortest player handle.
pub const HANDLE_MIN: usize = 3;
/// Longest player handle.
pub const HANDLE_MAX: usize = 24;
/// Longest free-form metadata value.
pub const METADATA_VALUE_MAX: usize = 256;
/// Longest metadata key.
pub const METADATA_KEY_MAX: usize = 64;
/// Most metadata entries on one profile.
pub const METADATA_MAX: usize = 32;
/// Longest entitlement or badge id.
pub const ENTITLEMENT_MAX: usize = 64;
/// Most entitlements on one profile.
pub const ENTITLEMENTS_MAX: usize = 64;
/// Longest mute/block list.
pub const LIST_MAX: usize = 256;
/// Longest guild or party name.
pub const GROUP_NAME_MAX: usize = 48;
/// Most members in a guild.
pub const GUILD_MEMBERS_MAX: usize = 100;
/// Most members in a party.
pub const PARTY_MEMBERS_MAX: usize = 8;
/// Longest review or release reason / notes.
pub const REASON_MAX: usize = 500;
/// Longest content or channel identifier.
pub const ID_MAX: usize = 64;
/// Longest content version string.
pub const VERSION_MAX: usize = 64;
/// Longest generation-job input spec.
pub const INPUT_SPEC_MAX: usize = 2048;
/// Most artifacts one generation job may publish.
pub const ARTIFACTS_MAX: usize = 16;
/// Most error-history entries kept on one generation job.
pub const ERROR_HISTORY_MAX: usize = 16;
/// SHA-256 hex digest length.
pub const SHA256_HEX_LEN: usize = 64;
/// Most teams a matchmaking pool may form.
pub const TEAM_COUNT_MAX: u32 = 8;
/// Most players on one matchmaking team.
pub const TEAM_SIZE_MAX: u32 = 8;
/// Most tickets waiting in one pool.
pub const QUEUE_MAX: usize = 256;
/// Most applied match ids retained on one skill rating.
pub const APPLIED_MATCHES_MAX: usize = 256;
/// Most players in one lobby.
pub const LOBBY_SLOTS_MAX: u32 = 16;
/// Shortest private join code.
pub const JOIN_CODE_MIN: usize = 4;
/// Longest private join code.
pub const JOIN_CODE_MAX: usize = 12;
/// Most map or rule vote options.
pub const VOTE_OPTIONS_MAX: usize = 16;

/// Longest idempotency / transaction / lock id.
pub const OP_ID_MAX: usize = 64;
/// Longest currency code.
pub const CURRENCY_MAX: usize = 32;
/// Longest equipment slot name.
pub const SLOT_MAX: usize = 32;
/// Most distinct stacks or unique instances in one inventory.
pub const INVENTORY_SLOTS_MAX: usize = 256;
/// Most currencies on one wallet.
pub const CURRENCIES_MAX: usize = 16;
/// Most items or currency lines on one trade offer.
pub const OFFER_LINES_MAX: usize = 16;
/// Most bids retained on one auction listing.
pub const AUCTION_BIDS_MAX: usize = 64;
/// Most item definitions in one catalog version.
pub const CATALOG_ITEMS_MAX: usize = 512;
/// Most loot-table entries.
pub const LOOT_ENTRIES_MAX: usize = 64;
/// Most purchases recorded per player on one store offer.
pub const PURCHASE_LIMIT_MAX: u32 = 1_000;
/// House fee in basis points cannot exceed 100%.
pub const HOUSE_FEE_BPS_MAX: u32 = 10_000;

/// Most friends on one relationship cell.
pub const FRIENDS_MAX: usize = 256;
/// Most pending friend requests on one side.
pub const FRIEND_REQUESTS_MAX: usize = 64;
/// Most mail messages kept in one inbox.
pub const MAIL_MAX: usize = 128;
/// Longest mail subject.
pub const MAIL_SUBJECT_MAX: usize = 80;
/// Longest mail body.
pub const MAIL_BODY_MAX: usize = 2_000;
/// Most attachments on one mail.
pub const MAIL_ATTACHMENTS_MAX: usize = 8;
/// Most idempotency keys retained on a progression / quest / pass cell.
pub const IDEMPOTENCY_KEYS_MAX: usize = 512;
/// Most quests tracked per player.
pub const QUESTS_MAX: usize = 64;
/// Most objectives on one quest.
pub const OBJECTIVES_MAX: usize = 16;
/// Most season-pass tiers.
pub const SEASON_TIERS_MAX: usize = 100;
/// Most achievements on one cell.
pub const ACHIEVEMENTS_MAX: usize = 128;
/// Most leaderboard entries retained on the aggregate.
pub const LEADERBOARD_ENTRIES_MAX: usize = 1_000;
/// Most reward brackets on a season rollover.
pub const REWARD_BRACKETS_MAX: usize = 16;
/// Most evidence refs on one report.
pub const EVIDENCE_MAX: usize = 16;
/// Most sanctions retained on one player ledger.
pub const SANCTIONS_MAX: usize = 64;
/// Most audit-trail entries on a sanction ledger.
pub const SANCTION_TRAIL_MAX: usize = 128;

/// Trim `value` and reject empty or over-long identifiers.
pub fn require_id(field: &str, value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > ID_MAX {
        return Err(format!("{field} must be 1..={ID_MAX} characters"));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
    {
        return Err(format!(
            "{field} may contain only ASCII letters, digits, '-', '_', '.', ':'"
        ));
    }
    Ok(trimmed.to_string())
}

/// Display name: trimmed, 1..=[`DISPLAY_NAME_MAX`] characters.
pub fn validate_display_name(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let len = trimmed.chars().count();
    if len == 0 || len > DISPLAY_NAME_MAX {
        return Err(format!(
            "display_name must be 1..={DISPLAY_NAME_MAX} characters"
        ));
    }
    Ok(trimmed.to_string())
}

/// Handle: lowercase ASCII letters, digits, underscore; [`HANDLE_MIN`]..=[`HANDLE_MAX`].
pub fn validate_handle(value: &str) -> Result<String, String> {
    let trimmed = value.trim().to_ascii_lowercase();
    let len = trimmed.len();
    if !(HANDLE_MIN..=HANDLE_MAX).contains(&len) {
        return Err(format!(
            "handle must be {HANDLE_MIN}..={HANDLE_MAX} characters"
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err("handle may contain only lowercase letters, digits, and '_'".into());
    }
    Ok(trimmed)
}

/// Entitlement or badge id.
pub fn validate_entitlement(value: &str) -> Result<String, String> {
    require_id("entitlement", value).and_then(|id| {
        if id.len() > ENTITLEMENT_MAX {
            Err(format!(
                "entitlement must be 1..={ENTITLEMENT_MAX} characters"
            ))
        } else {
            Ok(id)
        }
    })
}

/// Metadata key and value.
pub fn validate_metadata_entry(key: &str, value: &str) -> Result<(String, String), String> {
    let key = key.trim();
    if key.is_empty() || key.len() > METADATA_KEY_MAX {
        return Err(format!(
            "metadata key must be 1..={METADATA_KEY_MAX} characters"
        ));
    }
    if value.len() > METADATA_VALUE_MAX {
        return Err(format!(
            "metadata value must be at most {METADATA_VALUE_MAX} characters"
        ));
    }
    Ok((key.to_string(), value.to_string()))
}

/// Guild or party display name.
pub fn validate_group_name(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let len = trimmed.chars().count();
    if len == 0 || len > GROUP_NAME_MAX {
        return Err(format!("name must be 1..={GROUP_NAME_MAX} characters"));
    }
    Ok(trimmed.to_string())
}

/// Review / release reason, truncated to [`REASON_MAX`].
pub fn clip_reason(value: &str) -> String {
    value.trim().chars().take(REASON_MAX).collect()
}

/// Content version: trimmed, 1..=[`VERSION_MAX`].
pub fn validate_version(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > VERSION_MAX {
        return Err(format!("version must be 1..={VERSION_MAX} characters"));
    }
    Ok(trimmed.to_string())
}

/// Generation input spec: trimmed, 1..=[`INPUT_SPEC_MAX`].
pub fn validate_input_spec(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > INPUT_SPEC_MAX {
        return Err(format!(
            "input_spec must be 1..={INPUT_SPEC_MAX} characters"
        ));
    }
    Ok(trimmed.to_string())
}

/// Lowercase hex SHA-256 digest.
pub fn validate_sha256(value: &str) -> Result<String, String> {
    let trimmed = value.trim().to_ascii_lowercase();
    if trimmed.len() != SHA256_HEX_LEN || !trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("sha256 must be 64 lowercase hex characters".into());
    }
    Ok(trimmed)
}

/// Finite skill rating or MMR.
pub fn validate_mmr(field: &str, value: f64) -> Result<f64, String> {
    if !value.is_finite() {
        return Err(format!("{field} must be a finite number"));
    }
    Ok(canonical_f64(value))
}

/// Round to 1e-6 so domain-event JSON stays canonical across a serde round-trip.
pub fn canonical_f64(value: f64) -> f64 {
    // At this magnitude the value already has no fractional bits.
    if value.abs() >= (1_u64 << 52) as f64 {
        return value;
    }
    (value * 1_000_000.0).round() / 1_000_000.0
}

/// Private lobby join code: trimmed ASCII alphanumeric, [`JOIN_CODE_MIN`]..=[`JOIN_CODE_MAX`].
pub fn validate_join_code(value: &str) -> Result<String, String> {
    let trimmed = value.trim().to_ascii_uppercase();
    let len = trimmed.len();
    if !(JOIN_CODE_MIN..=JOIN_CODE_MAX).contains(&len) {
        return Err(format!(
            "join_code must be {JOIN_CODE_MIN}..={JOIN_CODE_MAX} characters"
        ));
    }
    if !trimmed.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("join_code may contain only ASCII letters and digits".into());
    }
    Ok(trimmed)
}

fn shard_component(field: &str, value: &str) -> Result<String, String> {
    let value = require_id(field, value)?;
    if value.contains(':') {
        return Err(format!("{field} must not contain the shard separator"));
    }
    Ok(value)
}

/// Composite cell shard for a matchmaking pool: `{game_mode}:{region}`.
pub fn pool_shard(game_mode: &str, region: &str) -> Result<String, String> {
    let game_mode = shard_component("game_mode", game_mode)?;
    let region = shard_component("region", region)?;
    Ok(format!("{game_mode}:{region}"))
}

/// Composite cell shard for a skill rating: `{player_id}:{ladder_id}`.
pub fn rating_shard(player_id: &str, ladder_id: &str) -> Result<String, String> {
    let player_id = shard_component("player_id", player_id)?;
    let ladder_id = shard_component("ladder_id", ladder_id)?;
    Ok(format!("{player_id}:{ladder_id}"))
}

/// Idempotency, transaction, lock, or hold id.
pub fn require_op_id(field: &str, value: &str) -> Result<String, String> {
    let id = require_id(field, value)?;
    if id.len() > OP_ID_MAX {
        return Err(format!("{field} must be 1..={OP_ID_MAX} characters"));
    }
    Ok(id)
}

/// Currency code: same alphabet as [`require_id`], 1..=[`CURRENCY_MAX`].
pub fn require_currency(value: &str) -> Result<String, String> {
    let id = require_id("currency", value)?;
    if id.len() > CURRENCY_MAX {
        return Err(format!("currency must be 1..={CURRENCY_MAX} characters"));
    }
    Ok(id)
}

/// Equipment slot name.
pub fn require_slot(value: &str) -> Result<String, String> {
    let id = require_id("slot", value)?;
    if id.len() > SLOT_MAX {
        return Err(format!("slot must be 1..={SLOT_MAX} characters"));
    }
    Ok(id)
}

/// Quantity must be at least 1.
pub fn require_quantity(quantity: u32) -> Result<u32, String> {
    if quantity == 0 {
        Err("quantity must be at least 1".into())
    } else {
        Ok(quantity)
    }
}

/// Amount must be at least 1.
pub fn require_amount(amount: u64) -> Result<u64, String> {
    if amount == 0 {
        Err("amount must be at least 1".into())
    } else {
        Ok(amount)
    }
}

/// Free-form text clipped to `max` characters after trim.
pub fn clip_text(value: &str, max: usize) -> String {
    value.trim().chars().take(max).collect()
}

/// Required non-empty text of at most `max` characters.
pub fn require_text(field: &str, value: &str, max: usize) -> Result<String, String> {
    let trimmed = value.trim();
    let len = trimmed.chars().count();
    if len == 0 || len > max {
        return Err(format!("{field} must be 1..={max} characters"));
    }
    Ok(trimmed.to_string())
}

/// True when `ids` already contains `id`.
pub fn contains_id(ids: &[String], id: &str) -> bool {
    ids.iter().any(|held| held == id)
}

/// Insert `id` into a sorted unique list.
pub fn insert_sorted(ids: &mut Vec<String>, id: String) {
    if !contains_id(ids, &id) {
        ids.push(id);
        ids.sort();
    }
}

/// Remove `id` from a list.
pub fn remove_id(ids: &mut Vec<String>, id: &str) {
    ids.retain(|held| held != id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_are_normalized_and_rejected_when_invalid() {
        assert_eq!(validate_handle("  Hero_1 ").unwrap(), "hero_1");
        assert!(validate_handle("ab").is_err());
        assert!(validate_handle("has-dash").is_err());
        assert!(validate_handle(&"a".repeat(HANDLE_MAX + 1)).is_err());
    }

    #[test]
    fn display_names_reject_blank_and_overlong_values() {
        assert_eq!(validate_display_name("  Ada ").unwrap(), "Ada");
        assert!(validate_display_name("   ").is_err());
        assert!(validate_display_name(&"x".repeat(DISPLAY_NAME_MAX + 1)).is_err());
    }

    #[test]
    fn ids_accept_stream_safe_characters_only() {
        assert_eq!(require_id("guild_id", "raid-1").unwrap(), "raid-1");
        assert!(require_id("guild_id", "").is_err());
        assert!(require_id("guild_id", "no spaces").is_err());
    }

    #[test]
    fn pool_and_rating_shards_join_validated_ids() {
        assert_eq!(pool_shard("ranked", "us-east").unwrap(), "ranked:us-east");
        assert_eq!(rating_shard("p1", "season-1").unwrap(), "p1:season-1");
        assert!(pool_shard("ranked mode", "us-east").is_err());
        for (first, second) in [("a:b", "c"), ("a", "b:c")] {
            assert!(pool_shard(first, second).is_err());
            assert!(rating_shard(first, second).is_err());
        }
    }

    #[test]
    fn finite_ratings_stay_finite_after_rounding() {
        for n in [f64::MAX, f64::MIN, 1500.0] {
            assert_eq!(validate_mmr("rating", n).unwrap(), n);
        }
        assert_eq!(validate_mmr("rating", 1.12345678).unwrap(), 1.123457);
    }

    #[test]
    fn join_codes_are_normalized_and_mmr_must_be_finite() {
        assert_eq!(validate_join_code(" ab12 ").unwrap(), "AB12");
        assert!(validate_join_code("ab").is_err());
        assert!(validate_mmr("mmr", f64::NAN).is_err());
        assert_eq!(validate_mmr("mmr", 1500.0).unwrap(), 1500.0);
    }

    #[test]
    fn quantities_and_amounts_reject_zero() {
        assert!(require_quantity(0).is_err());
        assert_eq!(require_quantity(2).unwrap(), 2);
        assert!(require_amount(0).is_err());
        assert_eq!(require_currency("gold").unwrap(), "gold");
    }
}

#[cfg(test)]
mod contract_tests {
    use super::*;

    #[test]
    fn constrain_identifiers_and_count_text_as_characters() {
        assert_eq!(require_id("id", "  a:b-1 ").unwrap(), "a:b-1");
        for id in ["", "a/b", &"x".repeat(ID_MAX + 1)] {
            assert!(require_id("id", id).is_err());
        }
        assert_eq!(
            require_text("name", " こんにちは ", 5).unwrap(),
            "こんにちは"
        );
        assert!(require_text("name", "こんにちは", 4).is_err());
        assert_eq!(clip_text(" こんにちは ", 2), "こん");
    }
}
