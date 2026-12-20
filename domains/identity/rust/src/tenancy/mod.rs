//! Organizations and invitations.

mod invitation;
mod organization;

pub use invitation::{
    Invitation, InvitationAcceptedDomainEvent, InvitationCreatedDomainEvent,
    InvitationRevokedDomainEvent, InvitationState, InvitationStatus,
};
pub use organization::{
    Member, Organization, OrganizationCreatedDomainEvent, OrganizationMemberAddedDomainEvent,
    OrganizationMemberRemovedDomainEvent, OrganizationRoleChangedDomainEvent, OrganizationState,
};

/// Accept an invitation, then add the invitee to the organization.
///
/// The two aggregates stay independent. Callers commit the invitation first;
/// if the process stops before the organization commit, retrying this
/// function is safe because accept and join are both idempotent.
pub fn accept_invitation_and_join(
    invitation: &mut Invitation,
    organization: &mut Organization,
    token: &str,
    user_id: &str,
    now_ms: i64,
) -> crate::error::IdentityResult<()> {
    if invitation.org_id != organization.org_id {
        return Err(crate::error::IdentityError::rejected(
            "invitation does not belong to this organization",
        ));
    }
    invitation.accept(token, user_id, now_ms)?;
    organization.join_from_invitation(user_id, invitation.role)
}
