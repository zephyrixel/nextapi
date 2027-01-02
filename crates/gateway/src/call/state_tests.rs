use super::*;
use core_types::{AccountId, CallId};

const USAGE: Usage = Usage {
    total: 8,
    input: Some(6),
    cached_input: Some(2),
    cache_written: Some(1),
    tier: Some(crate::chat::ServiceTier::Flex),
};

fn lease() -> Lease {
    Lease {
        call: CallId::try_from(1).unwrap(),
        generation: 2,
        account: AccountId::try_from(3).unwrap(),
    }
}

fn finish(proof: Proof) -> Finish {
    Finish {
        lease: lease(),
        proof,
        cause: "test",
    }
}

#[test]
fn only_persisted_states_decode() {
    use CallState::*;
    for state in [Waiting, Running, Review, Settled, Released] {
        assert_eq!(state.as_str().parse(), Ok(state));
    }
    for value in [
        "parsed",
        "authorized",
        "planned",
        "admitted",
        "rejected",
        "cancelled",
        "other",
        "",
    ] {
        assert!(value.parse::<CallState>().is_err());
    }
    assert_eq!(Waiting.expiry_proof(), Some(Proof::Rejected));
    assert_eq!(Running.expiry_proof(), Some(Proof::Unknown));
    for state in [Review, Settled, Released] {
        assert_eq!(state.expiry_proof(), None);
    }
}

#[test]
fn transitions_by_state_source_and_proof() {
    use CallState::*;
    use FinishSource::{Attempt, Manual};
    let deny = Err(TransitionError::Conflict);
    let release = Ok(FinishAction::Release);
    let review = Ok(FinishAction::Review);
    let settle = Ok(FinishAction::Settle(USAGE));
    let replay = Ok(FinishAction::Replay);
    let proofs = [
        Proof::NotSent,
        Proof::Rejected,
        Proof::Unknown,
        Proof::Complete(USAGE),
    ];
    for (state, source, expected) in [
        (Waiting, Attempt, [release, release, deny, deny]),
        (Running, Attempt, [release, release, review, settle]),
        (Review, Attempt, [deny, deny, replay, deny]),
        (Released, Attempt, [replay, replay, deny, deny]),
        (Settled, Attempt, [deny, deny, deny, replay]),
        (Waiting, Manual, [deny; 4]),
        (Running, Manual, [deny; 4]),
        (Review, Manual, [deny, release, deny, settle]),
        (Released, Manual, [deny; 4]),
        (Settled, Manual, [deny; 4]),
    ] {
        let evidence = (state == Settled).then_some(USAGE);
        for (proof, expected) in proofs.into_iter().zip(expected) {
            let decide =
                |current, bound| state.finish(current, bound, evidence, finish(proof), source);
            assert_eq!(
                decide(lease(), false),
                expected,
                "{state:?} {source:?} {proof:?}"
            );
            assert_eq!(
                decide(lease(), true),
                if expected == release { deny } else { expected }
            );
            for other in [
                Lease {
                    call: CallId::try_from(9).unwrap(),
                    ..lease()
                },
                Lease {
                    generation: 3,
                    ..lease()
                },
                Lease {
                    account: AccountId::try_from(4).unwrap(),
                    ..lease()
                },
            ] {
                assert_eq!(decide(other, false), Err(TransitionError::Stale));
            }
        }
    }
}

#[test]
fn replay_requires_every_observed_field() {
    for evidence in [
        None,
        Some(Usage { total: 9, ..USAGE }),
        Some(Usage {
            input: Some(5),
            ..USAGE
        }),
        Some(Usage {
            cached_input: None,
            ..USAGE
        }),
        Some(Usage {
            cache_written: Some(0),
            ..USAGE
        }),
        Some(Usage {
            tier: None,
            ..USAGE
        }),
    ] {
        assert_eq!(
            CallState::Settled.finish(
                lease(),
                true,
                evidence,
                finish(Proof::Complete(USAGE)),
                FinishSource::Attempt
            ),
            Err(TransitionError::Conflict)
        );
    }
}

#[test]
fn image_expiry_uses_dispatch_evidence_before_finalizing_funds() {
    use crate::media::{ImageState, MediaJobs};

    let expire = |state, external| MediaJobs::expire_image(lease(), state, external).unwrap();
    let action = |cmd| {
        CallState::Running
            .finish(lease(), false, None, cmd, FinishSource::Attempt)
            .unwrap()
    };

    let local = expire(ImageState::Queued, false);
    assert!(local.output.is_some());
    assert!(matches!(
        action(local.finish),
        FinishAction::Settle(Usage { total: 1, .. })
    ));

    let queued = expire(ImageState::Queued, true);
    assert_eq!(queued.state, ImageState::Failed);
    assert_eq!(action(queued.finish), FinishAction::Release);

    let sent = expire(ImageState::Sending, true);
    assert_eq!(sent.state, ImageState::Review);
    assert_eq!(action(sent.finish), FinishAction::Review);
    assert!(MediaJobs::expire_image(lease(), sent.state, true).is_none());
    assert!(matches!(
        CallState::Review.recovery(MeterSpec::IMAGES, true),
        Recovery::CheckReviewHold
    ));
}
