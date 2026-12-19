//! Playground mounts for `distributed_identity` and `distributed_toolkit`.
//!
//! The existing Zitadel ingress stays the source of imported profiles. These
//! commands exercise the shared account, organization, invitation, feature
//! flag, and contact aggregates through the same GraphQL service.

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::{
    guards, AggregateDependencies, CausalCommandContext, HandlerError, Routes, ServiceStores,
};
use distributed_identity::crypto::user_id_for;
use distributed_identity::rbac::OrgRole;
use distributed_identity::{Invitation, Organization, UserAccount};
use distributed_toolkit::entitlements::FeatureFlag;
use distributed_toolkit::nurture::{Contact, LifecycleStage};
use serde::{Deserialize, Serialize};

/// Issuer recorded on playground user accounts.
pub const PLAYGROUND_ISSUER: &str = "https://offline-oidc.e2e.invalid";

pub const ACCOUNT_PROVISION: &str = "identity.account.provision";
pub const ORGANIZATION_CREATE: &str = "identity.organization.create";
pub const INVITATION_CREATE: &str = "identity.invitation.create";
pub const INVITATION_ACCEPT: &str = "identity.invitation.accept";
pub const FEATURE_FLAG_DEFINE: &str = "toolkit.feature_flag.define";
pub const CONTACT_OPEN: &str = "toolkit.contact.open";
pub const CONTACT_CONSENT: &str = "toolkit.contact.consent";

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct AccountProvisionInput {
    pub email: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, distributed::command::CommandOutput)]
pub struct AccountPayload {
    pub user_id: String,
    pub subject: String,
    pub email: String,
    pub display_name: String,
    pub status: String,
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct OrganizationCreateInput {
    pub org_id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, distributed::command::CommandOutput)]
pub struct OrganizationPayload {
    pub org_id: String,
    pub name: String,
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct InvitationCreateInput {
    pub invitation_id: String,
    pub org_id: String,
    pub email: String,
    pub role: String,
    pub token: String,
    pub expires_at_ms: i64,
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct InvitationAcceptInput {
    pub invitation_id: String,
    pub token: String,
    pub now_ms: i64,
}

#[derive(Debug, Clone, Serialize, distributed::command::CommandOutput)]
pub struct InvitationPayload {
    pub invitation_id: String,
    pub org_id: String,
    pub status: String,
    pub accepted_by: Option<String>,
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct FeatureFlagDefineInput {
    pub flag_key: String,
    pub enabled: bool,
    pub rollout_bps: u16,
    pub allow_users: Vec<String>,
}

#[derive(Debug, Clone, Serialize, distributed::command::CommandOutput)]
pub struct FeatureFlagPayload {
    pub flag_key: String,
    pub enabled: bool,
    pub rollout_bps: u16,
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct ContactOpenInput {
    pub contact_id: String,
    pub org_id: String,
    pub email: String,
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct ContactConsentInput {
    pub contact_id: String,
    pub email_opt_in: bool,
    pub sms_opt_in: bool,
}

#[derive(Debug, Clone, Serialize, distributed::command::CommandOutput)]
pub struct ContactPayload {
    pub contact_id: String,
    pub email: String,
    pub email_opt_in: bool,
    pub unsubscribed: bool,
}

fn rejected(error: impl ToString) -> HandlerError {
    HandlerError::Rejected(error.to_string())
}

/// Mount the playground identity and toolkit commands and their projections.
pub fn routes<St: ServiceStores>(
    stores: &St,
    projections: &distributed::projection::LocalProjectionMounts,
) -> (
    Routes<AggregateDependencies<St, UserAccount>>,
    Routes<AggregateDependencies<St, Organization>>,
    Routes<AggregateDependencies<St, Invitation>>,
    Routes<AggregateDependencies<St, FeatureFlag>>,
    Routes<AggregateDependencies<St, Contact>>,
) {
    let accounts = Routes::for_aggregate(stores)
        .typed_command(
            typed_command::<AccountProvisionInput, Succeeded<AccountPayload>>(ACCOUNT_PROVISION)
                .field_name("identity_accounts_provision")
                .roles(["user", "admin"]),
        )
        .shard_by(|input: &AccountProvisionInput| input.email.clone())
        .guarded(guards::authenticated, handle_account_provision)
        .consume_projection(
            projections.projector(distributed_identity::projections::USER_ACCOUNTS),
        );

    let organizations = Routes::for_aggregate(stores)
        .typed_command(
            typed_command::<OrganizationCreateInput, Succeeded<OrganizationPayload>>(
                ORGANIZATION_CREATE,
            )
            .field_name("identity_organizations_create")
            .roles(["user", "admin"]),
        )
        .shard_by(|input: &OrganizationCreateInput| input.org_id.clone())
        .guarded(guards::authenticated, handle_organization_create)
        .consume_projection(
            projections.projector(distributed_identity::projections::ORGANIZATIONS),
        );

    let invitations = Routes::for_aggregate(stores)
        .typed_command(
            typed_command::<InvitationCreateInput, Succeeded<InvitationPayload>>(INVITATION_CREATE)
                .field_name("identity_invitations_create")
                .roles(["admin"]),
        )
        .shard_by(|input: &InvitationCreateInput| input.invitation_id.clone())
        .guarded(guards::authenticated, handle_invitation_create)
        .typed_command(
            typed_command::<InvitationAcceptInput, Succeeded<InvitationPayload>>(INVITATION_ACCEPT)
                .field_name("identity_invitations_accept")
                .roles(["user", "admin"]),
        )
        .shard_by(|input: &InvitationAcceptInput| input.invitation_id.clone())
        .guarded(guards::authenticated, handle_invitation_accept);

    let flags = Routes::for_aggregate(stores)
        .typed_command(
            typed_command::<FeatureFlagDefineInput, Succeeded<FeatureFlagPayload>>(
                FEATURE_FLAG_DEFINE,
            )
            .field_name("toolkit_feature_flags_define")
            .roles(["admin"]),
        )
        .shard_by(|input: &FeatureFlagDefineInput| input.flag_key.clone())
        .guarded(guards::authenticated, handle_feature_flag_define)
        .consume_projection(projections.projector(distributed_toolkit::projections::FEATURE_FLAGS));

    let contacts = Routes::for_aggregate(stores)
        .typed_command(
            typed_command::<ContactOpenInput, Succeeded<ContactPayload>>(CONTACT_OPEN)
                .field_name("toolkit_contacts_open")
                .roles(["user", "admin"]),
        )
        .shard_by(|input: &ContactOpenInput| input.contact_id.clone())
        .guarded(guards::authenticated, handle_contact_open)
        .typed_command(
            typed_command::<ContactConsentInput, Succeeded<ContactPayload>>(CONTACT_CONSENT)
                .field_name("toolkit_contacts_consent")
                .roles(["user", "admin"]),
        )
        .shard_by(|input: &ContactConsentInput| input.contact_id.clone())
        .guarded(guards::authenticated, handle_contact_consent);

    (accounts, organizations, invitations, flags, contacts)
}

async fn handle_account_provision(
    ctx: &CausalCommandContext<'_, UserAccount>,
    input: AccountProvisionInput,
) -> Result<PreparedCommand<Succeeded<AccountPayload>>, HandlerError> {
    let subject = ctx.user_id()?.to_string();
    let user_id = user_id_for(PLAYGROUND_ISSUER, &subject);
    let repo = ctx.repo();
    let mut account = match repo.get(&user_id).await? {
        Some(existing) => existing,
        None => repo.create(),
    };
    account
        .provision(PLAYGROUND_ISSUER, &subject, input.email, input.display_name)
        .map_err(rejected)?;
    let payload = AccountPayload {
        user_id: account.user_id.clone(),
        subject: account.subject.clone(),
        email: account.email.clone(),
        display_name: account.display_name.clone(),
        status: format!("{:?}", account.status).to_lowercase(),
    };
    repo.publish_events().commit(account)?.succeeded(payload)
}

async fn handle_organization_create(
    ctx: &CausalCommandContext<'_, Organization>,
    input: OrganizationCreateInput,
) -> Result<PreparedCommand<Succeeded<OrganizationPayload>>, HandlerError> {
    let owner = ctx.user_id()?.to_string();
    let repo = ctx.repo();
    let mut organization = match repo.get(&input.org_id).await? {
        Some(existing) => existing,
        None => repo.create(),
    };
    organization
        .create(input.org_id, input.name, owner)
        .map_err(rejected)?;
    let payload = OrganizationPayload {
        org_id: organization.org_id.clone(),
        name: organization.name.clone(),
    };
    repo.publish_events()
        .commit(organization)?
        .succeeded(payload)
}

async fn handle_invitation_create(
    ctx: &CausalCommandContext<'_, Invitation>,
    input: InvitationCreateInput,
) -> Result<PreparedCommand<Succeeded<InvitationPayload>>, HandlerError> {
    let role = OrgRole::parse(&input.role).ok_or_else(|| {
        HandlerError::Rejected(format!("unknown organization role '{}'", input.role))
    })?;
    let repo = ctx.repo();
    let mut invitation = match repo.get(&input.invitation_id).await? {
        Some(existing) => existing,
        None => repo.create(),
    };
    invitation
        .create(
            input.invitation_id,
            input.org_id,
            input.email,
            role,
            &input.token,
            input.expires_at_ms,
        )
        .map_err(rejected)?;
    let payload = invitation_payload(&invitation);
    repo.publish_events().commit(invitation)?.succeeded(payload)
}

async fn handle_invitation_accept(
    ctx: &CausalCommandContext<'_, Invitation>,
    input: InvitationAcceptInput,
) -> Result<PreparedCommand<Succeeded<InvitationPayload>>, HandlerError> {
    let user_id = ctx.user_id()?.to_string();
    let repo = ctx.repo();
    let mut invitation = repo
        .get(&input.invitation_id)
        .await?
        .ok_or_else(|| HandlerError::NotFound(input.invitation_id.clone()))?;
    invitation
        .accept(&input.token, &user_id, input.now_ms)
        .map_err(rejected)?;
    let payload = invitation_payload(&invitation);
    repo.publish_events().commit(invitation)?.succeeded(payload)
}

fn invitation_payload(invitation: &Invitation) -> InvitationPayload {
    InvitationPayload {
        invitation_id: invitation.invitation_id.clone(),
        org_id: invitation.org_id.clone(),
        status: format!("{:?}", invitation.status).to_lowercase(),
        accepted_by: invitation.accepted_by.clone(),
    }
}

async fn handle_feature_flag_define(
    ctx: &CausalCommandContext<'_, FeatureFlag>,
    input: FeatureFlagDefineInput,
) -> Result<PreparedCommand<Succeeded<FeatureFlagPayload>>, HandlerError> {
    let repo = ctx.repo();
    let mut flag = match repo.get(&input.flag_key).await? {
        Some(existing) => existing,
        None => repo.create(),
    };
    if !flag.is_created() {
        flag.create(input.flag_key).map_err(rejected)?;
    }
    flag.set_enabled(input.enabled).map_err(rejected)?;
    flag.set_rollout(input.rollout_bps, input.allow_users)
        .map_err(rejected)?;
    let payload = FeatureFlagPayload {
        flag_key: flag.flag_key.clone(),
        enabled: flag.enabled,
        rollout_bps: flag.rollout_bps,
    };
    repo.publish_events().commit(flag)?.succeeded(payload)
}

async fn handle_contact_open(
    ctx: &CausalCommandContext<'_, Contact>,
    input: ContactOpenInput,
) -> Result<PreparedCommand<Succeeded<ContactPayload>>, HandlerError> {
    let user_id = ctx.user_id()?.to_string();
    let repo = ctx.repo();
    let mut contact = match repo.get(&input.contact_id).await? {
        Some(existing) => existing,
        None => repo.create(),
    };
    contact
        .open(
            input.contact_id,
            input.org_id,
            input.email,
            Some(user_id),
            LifecycleStage::Lead,
        )
        .map_err(rejected)?;
    let payload = contact_payload(&contact);
    repo.publish_events().commit(contact)?.succeeded(payload)
}

async fn handle_contact_consent(
    ctx: &CausalCommandContext<'_, Contact>,
    input: ContactConsentInput,
) -> Result<PreparedCommand<Succeeded<ContactPayload>>, HandlerError> {
    let user_id = ctx.user_id()?;
    let repo = ctx.repo();
    let mut contact = repo
        .get(&input.contact_id)
        .await?
        .ok_or_else(|| HandlerError::NotFound(input.contact_id.clone()))?;
    if contact.user_id.as_deref() != Some(user_id) && !ctx.session().has_role("admin") {
        return Err(HandlerError::Rejected(
            "actor cannot manage this contact".into(),
        ));
    }
    contact
        .set_consent(input.email_opt_in, input.sms_opt_in)
        .map_err(rejected)?;
    let payload = contact_payload(&contact);
    repo.publish_events().commit(contact)?.succeeded(payload)
}

fn contact_payload(contact: &Contact) -> ContactPayload {
    ContactPayload {
        contact_id: contact.contact_id.clone(),
        email: contact.email.clone(),
        email_opt_in: contact.email_opt_in,
        unsubscribed: contact.unsubscribed,
    }
}
