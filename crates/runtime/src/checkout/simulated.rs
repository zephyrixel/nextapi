use application::write::Failure;
use commerce::{ConfirmPayment, top_up::Payment};
use payments::simulated::Simulated;
use std::sync::Arc;
use storage::PgPayments;

#[derive(Clone)]
pub struct Checkout {
    pub simulator: Option<Arc<Simulated>>,
    pub payments: PgPayments,
}

impl Checkout {
    pub async fn issue(&self, user: i64, order: i64) -> Result<(Payment, String), Failure> {
        let simulator = self.simulator.as_ref().ok_or(Failure::Missing)?;
        let payment = self.payments.simulate_capture(user, order).await?;
        Ok((payment, simulator.issue_notice(payment)))
    }

    pub async fn receive(
        &self,
        payment: Payment,
        proof: String,
        currency: String,
    ) -> Result<(), Failure> {
        let simulator = self.simulator.as_ref().ok_or(Failure::Missing)?;
        if currency != "USD" || !simulator.verify_notice(payment, &proof) {
            return Err(Failure::Forbidden);
        }
        ConfirmPayment::capture(&self.payments, payment).await?;
        Ok(())
    }
}
