use inference::{chat::Proof, failure::Evidence};

use super::delivery::{DeliveryError, FailureCode};

pub struct Interrupted {
    pub proof: Proof,
    pub cause: &'static str,
    pub error: DeliveryError,
}

impl Interrupted {
    pub fn new(proof: Proof, cause: &'static str, error: impl Into<DeliveryError>) -> Self {
        Self {
            proof,
            cause,
            error: error.into(),
        }
    }

    pub fn unknown(cause: &'static str) -> Self {
        Self::new(
            Proof::Unknown,
            cause,
            DeliveryError::from_code(FailureCode::Upstream),
        )
    }
}

pub fn proof(proof: Proof, sent: bool, bound: bool, cause: &str) -> Proof {
    if !sent {
        Proof::NotSent
    } else if bound && cause == "content" {
        Proof::Unknown
    } else {
        proof
    }
}

pub fn interpret(evidence: Evidence) -> Interrupted {
    use super::delivery::FailureCode as Code;
    use Evidence::*;
    let (proof, cause, code, retry_after) = match evidence {
        ContentRefused => (Proof::Rejected, "content", Code::Forbidden, None),
        NotSent => (Proof::NotSent, "connect", Code::Unavailable, None),
        ModelPermission => (Proof::Rejected, "model_permission", Code::Upstream, None),
        AuthorizationRejected => (Proof::Rejected, "authorization", Code::Upstream, None),
        RateLimited(seconds) => (
            Proof::Rejected,
            "upstream_limit",
            Code::RateLimited,
            seconds,
        ),
        Timeout => (Proof::Unknown, "deadline", Code::Timeout, None),
        Unavailable(seconds) => (Proof::Unknown, "unavailable", Code::Unavailable, seconds),
        Invalid => (Proof::Unknown, "open", Code::Upstream, None),
    };
    Interrupted {
        proof,
        cause,
        error: DeliveryError { code, retry_after },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_respects_send_and_output_boundaries() {
        let refused = interpret(Evidence::ContentRefused);
        assert_eq!(
            proof(refused.proof, false, false, refused.cause),
            Proof::NotSent
        );
        assert_eq!(
            proof(refused.proof, true, false, refused.cause),
            Proof::Rejected
        );
        assert_eq!(
            proof(refused.proof, true, true, refused.cause),
            Proof::Unknown
        );
        let timeout = interpret(Evidence::Timeout);
        assert_eq!(
            proof(timeout.proof, false, false, timeout.cause),
            Proof::NotSent
        );
        assert_eq!(
            proof(timeout.proof, true, false, timeout.cause),
            Proof::Unknown
        );
        let unsent = interpret(Evidence::NotSent);
        assert_eq!(
            proof(unsent.proof, true, false, unsent.cause),
            Proof::NotSent
        );
    }
}
