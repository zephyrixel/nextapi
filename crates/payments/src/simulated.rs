//! Authenticated local notifications cover the original instance and transaction.
use commerce::top_up::Payment;
use hmac::{Hmac, Mac};
use sha2::Sha256;

pub struct Simulated(Hmac<Sha256>);

impl Simulated {
    pub fn new(material: &[u8]) -> Self {
        Self(Hmac::<Sha256>::new_from_slice(material).expect("HMAC accepts arbitrary lengths"))
    }
    fn signed(&self, payment: Payment) -> Hmac<Sha256> {
        let mut mac = self.0.clone();
        mac.update(b"captured/USD");
        for field in [
            payment.instance,
            payment.order.get(),
            payment.transaction,
            payment.minor,
        ] {
            mac.update(&field.to_be_bytes());
        }
        mac
    }
    pub fn issue_notice(&self, payment: Payment) -> String {
        hex::encode(self.signed(payment).finalize().into_bytes())
    }
    pub fn verify_notice(&self, payment: Payment, currency: &str, proof: &str) -> bool {
        currency == "USD"
            && hex::decode(proof)
                .is_ok_and(|bytes| self.signed(payment).verify_slice(&bytes).is_ok())
    }
}
