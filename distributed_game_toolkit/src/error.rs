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
    fn quantities_and_amounts_reject_zero() {
        assert!(require_quantity(0).is_err());
        assert_eq!(require_quantity(2).unwrap(), 2);
        assert!(require_amount(0).is_err());
        assert_eq!(require_currency("gold").unwrap(), "gold");
    }
}
