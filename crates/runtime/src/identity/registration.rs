use crate::{
    credentials::password_hash,
    mail::{Challenges, challenge::Signup},
};
use access::registration::{Purpose, valid_code};
use application::{
    registration::email::{
        Confirmation, Domain, Policy, Registration, RegistrationService, Request,
    },
    write::{AuthenticatedWrite, Failure},
};
use sha2::{Digest, Sha256};
use std::{net::IpAddr, sync::Arc};

pub async fn create_member(
    (members, budget): (storage::PgMemberAdmin, Arc<tokio::sync::Semaphore>),
    (write, name, password): (AuthenticatedWrite, String, String),
) -> Result<i64, Failure> {
    if !access::registration::valid_local_name(&name) {
        return Err(Failure::Invalid);
    }
    let verifier = password_hash(budget, password, None).await?;
    Ok(members.create_member(write, name, verifier).await?)
}

#[derive(Clone)]
pub struct Email {
    pub policy: Arc<Policy>,
    pub challenges: Challenges,
}

#[derive(Clone)]
pub struct RegistrationDriver {
    pub email: Option<Email>,
    pub challenge: Option<Arc<Signup>>,
    pub admin_only: bool,
    pub promotions: storage::PgPromotions,
    pub community: storage::PgCommunity,
    pub budget: Arc<tokio::sync::Semaphore>,
}

impl RegistrationDriver {
    fn email(&self) -> Result<&Email, Failure> {
        self.email.as_ref().ok_or(Failure::Denied)
    }
    async fn preview(&self, address: &str, code: &str) -> Result<String, Failure> {
        let domain = application::registration::email::promotion_domain(address, code)?;
        Ok(self
            .promotions
            .promotion_reward(domain, &Sha256::digest(code))
            .await?)
    }
}

impl RegistrationService for RegistrationDriver {
    async fn request(&self, input: Request, ip: IpAddr, locale: &str) -> Result<(), Failure> {
        let email = self.email()?;
        let delivery = email.policy.request(self.admin_only, input)?;
        if let Some(signup) = delivery.signup {
            self.challenge
                .as_ref()
                .ok_or(Failure::Denied)?
                .signup(&email.challenges.origin, ip, signup.challenge.as_deref())
                .await?;
            if let Some(code) = signup.promotion.as_deref() {
                self.preview(&delivery.address, code).await?;
            }
            if let Some(code) = email.policy.invitation(signup.invitation)? {
                self.community.invitation(&Sha256::digest(code)).await?;
            }
        }
        email
            .challenges
            .queue(delivery.kind, &delivery.address, "", locale)
            .await
    }
    async fn confirm(&self, mut input: Confirmation) -> Result<(), Failure> {
        let email = self.email()?;
        let address = email
            .policy
            .mailbox(self.admin_only, &input.address, input.purpose)?;
        if !valid_code(&input.code) {
            return Err(Failure::Invalid);
        }
        let digest = crate::mail::challenge_digest("", &input.code);
        let verifier = password_hash(
            self.budget.clone(),
            std::mem::take(&mut input.password),
            None,
        )
        .await?;
        let accounts = &email.challenges.accounts;
        match email.policy.signup(input)? {
            Some(signup) => {
                let promotion = signup.promotion.map(Sha256::digest);
                let invitation = signup.invitation.map(Sha256::digest);
                accounts
                    .register_email(Registration {
                        digest: &digest,
                        address: &address,
                        verifier: &verifier,
                        limit: email.policy.domains.limit,
                        group: signup.group,
                        promotion: promotion.as_deref(),
                        referral: signup.referral.as_deref(),
                        invitation: invitation.as_deref(),
                        terms: signup.terms.as_deref(),
                    })
                    .await?
            }
            None => {
                accounts
                    .reset_password(&digest, &address, &verifier)
                    .await?
            }
        }
        Ok(())
    }
    async fn invitation(&self, code: String) -> Result<String, Failure> {
        let value = self
            .email
            .as_ref()
            .ok_or(Failure::Forbidden)?
            .policy
            .invitation_preview(code)?;
        Ok(self.community.invitation(&Sha256::digest(value)).await?)
    }
    async fn promotion(&self, raw: &str, code: String) -> Result<String, Failure> {
        let address = self
            .email()?
            .policy
            .mailbox(self.admin_only, raw, Purpose::Register)?;
        self.preview(&address, &code).await
    }
    async fn domain(&self, raw: &str) -> Result<(Domain, i64), Failure> {
        let email = self.email()?;
        let domain = email.policy.domain(raw)?;
        let count = email.challenges.accounts.domain_users(&domain.name).await?;
        Ok((domain, count))
    }
}
