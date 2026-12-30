use super::*;
use storage::pg::oauth::Pause;
use tokio::time::{sleep_until, timeout_at};
use wire::chat::Part;

use providers::{Exchange, connector::Failure};

struct Interrupted {
    proof: Proof,
    cause: &'static str,
    error: DeliveryError,
}

impl Interrupted {
    fn new(proof: Proof, cause: &'static str, code: ErrorCode) -> Self {
        Self {
            proof,
            cause,
            error: code.into(),
        }
    }

    fn unknown(cause: &'static str) -> Self {
        Self::new(Proof::Unknown, cause, ErrorCode::Upstream)
    }
}

impl From<Failure> for Interrupted {
    fn from(error: Failure) -> Self {
        match error {
            Failure::Content => Self::new(Proof::Rejected,"content",ErrorCode::Forbidden),
            Failure::NotSent => Self::new(Proof::NotSent, "connect", ErrorCode::Unavailable),
            Failure::Forbidden => {
                Self::new(Proof::Rejected, "model_permission", ErrorCode::Upstream)
            }
            Failure::Rejected => Self::new(Proof::Rejected, "authorization", ErrorCode::Upstream),
            Failure::RateLimited(retry_after) => Self {
                proof: Proof::Rejected,
                cause: "upstream_limit",
                error: DeliveryError {
                    code: ErrorCode::RateLimited,
                    cause: None,
                    retry_after,
                },
            },
            Failure::Timeout => Self::new(Proof::Unknown, "deadline", ErrorCode::Timeout),
            Failure::Unavailable(retry_after) => Self {
                proof: Proof::Unknown,
                cause: "unavailable",
                error: DeliveryError {
                    code: ErrorCode::Unavailable,
                    cause: None,
                    retry_after,
                },
            },
            Failure::Invalid => Self::unknown("open"),
        }
    }
}

impl Call {
    pub(super) async fn exchange(&self, permit: Permit) -> Outcome<DeliveryError> {
        let lease = permit.lease();
        let mut bound = false;
        let mut sent = false;
        // Measure from before the database took its snapshot. Pool and commit
        // latency must never extend an unconfirmed lease.
        let checked = Instant::from_std(permit.checked());
        if self.output.is_closed()
            || self.app.shutdown.is_cancelled()
            || checked.elapsed() >= Duration::from_secs(27)
            || self.started.elapsed() >= Duration::from_secs(40)
        {
            return Outcome::Interrupted {
                proof: Proof::NotSent,
                bound,
                error: ErrorCode::Unavailable.into(),
                cause: "cancel_before_send",
            };
        }
        let outcome = tokio::select! {
            biased;
            result=self.forward(permit,&mut bound,&mut sent)=>result,
            _=self.output.closed()=>Err(Interrupted::unknown("client_gone")),
            _=async {
                self.app.shutdown.cancelled().await;
                tokio::time::sleep(Duration::from_secs(15)).await;
            }=>Err(Interrupted::unknown("shutdown")),
            _=sleep_until(self.started+Duration::from_secs(120))=>Err(Interrupted::from(Failure::Timeout)),
            _=self.keep_alive(lease,checked)=>Err(Interrupted::unknown("lost_lease")),
        };
        match outcome {
            Ok((terminal, usage)) => Outcome::Complete { usage, terminal },
            Err(Interrupted {
                proof,
                cause,
                error,
            }) => Outcome::Interrupted {
                proof: if sent { proof } else { Proof::NotSent },
                bound,
                cause,
                error,
            },
        }
    }

    async fn keep_alive(&self, lease: Lease, mut base: Instant) {
        loop {
            sleep_until(base + Duration::from_secs(10)).await;
            let started = Instant::now();
            if !matches!(
                timeout_at(base + Duration::from_secs(27), self.app.store.renew(lease)).await,
                Ok(Ok(()))
            ) {
                return;
            }
            base = started;
        }
    }

    async fn open(&self, permit: Permit, sent: &mut bool) -> Result<Exchange, Interrupted> {
        let checked = permit.checked();
        let call = permit.lease().call;
        let account = permit.consume();
        let stale = || {
            Interrupted::new(
                Proof::NotSent,
                "authorization_changed",
                ErrorCode::Unsatisfied,
            )
        };
        match (&self.app.deployment, &self.target) {
            (crate::Deployment::Integration(config), Target::Remote { provider, request }) => {
                let (client, tokens) = config
                    .credentials(&self.app.store, &self.plan, account, provider)
                    .await
                    .map_err(|_| stale())?;
                if self.output.is_closed()
                    || self.app.shutdown.is_cancelled()
                    || checked.elapsed() >= Duration::from_secs(27)
                {
                    return Err(Interrupted::new(
                        Proof::NotSent,
                        "cancel_before_send",
                        ErrorCode::Unavailable,
                    ));
                }
                *sent = true;
                let result = client.infer(&tokens, request, call, &self.input).await;
                if let Err(failure) = &result
                    && let Some(generation) = self.plan.authorization(account)
                {
                    let pause = match failure {
                        Failure::Forbidden => Some(Pause::Permission),
                        Failure::RateLimited(seconds) => {
                            Some(Pause::Limited(seconds.unwrap_or(30)))
                        }
                        Failure::Unavailable(_) | Failure::Timeout => Some(Pause::Unavailable),
                        Failure::Rejected => {
                            let _ = self
                                .app
                                .store
                                .recheck_authorization(account.get(), generation)
                                .await;
                            None
                        }
                        _ => None,
                    };
                    if let Some(pause) = pause {
                        let _ = self
                            .app
                            .store
                            .pause_model(account.get(), generation, &self.plan.route().model, pause)
                            .await;
                    }
                }
                result.map_err(Into::into)
            }
            #[cfg(feature = "fixtures")]
            (crate::Deployment::Fixtures { models, .. }, Target::Fixture(format)) => {
                let Input::Conversation(input, _) = &self.input else {
                    return Err(stale());
                };
                *sent = true;
                models
                    .open(
                        account,
                        call,
                        self.plan.route().platform.as_str(),
                        input,
                        *format,
                    )
                    .await
                    .map_err(|p| Interrupted::new(p, "open", ErrorCode::Upstream))
            }
            #[cfg(feature = "fixtures")]
            _ => Err(stale()),
        }
    }

    async fn forward(
        &self,
        permit: Permit,
        bound: &mut bool,
        sent: &mut bool,
    ) -> Result<(Vec<u8>, chat::Usage), Interrupted> {
        let lease = permit.lease();
        let mut exchange = self.open(permit, sent).await?;
        if let Some(t) = &self.timing {
            t.upstream_open.get_or_init(Instant::now);
        }
        loop {
            let part = exchange
                .next(&self.input)
                .await
                .map_err(|_| if exchange.refused(){
                    Interrupted::new(if *bound {Proof::Unknown}else{Proof::Rejected},"content",ErrorCode::Forbidden)
                }else{Interrupted::unknown("incomplete")})?;
            if let Some(t) = &self.timing {
                t.upstream_frame.get_or_init(Instant::now);
            }
            if !*bound && matches!(part, Part::Data(_)) {
                self.app
                    .store
                    .bind_output(lease)
                    .await
                    .map_err(|_| Interrupted::unknown("bind_failed"))?;
                if let Some(t) = &self.timing {
                    t.bind.get_or_init(Instant::now);
                }
                *bound = true;
            }
            match part {
                Part::Data(bytes) => {
                    if !matches!(
                        timeout(Duration::from_secs(5), self.output.send(Ok(bytes))).await,
                        Ok(Ok(()))
                    ) {
                        return Err(Interrupted::unknown("slow_client"));
                    }
                    if let Some(t) = &self.timing {
                        t.first_write.get_or_init(Instant::now);
                    }
                }
                #[cfg(not(feature = "fixtures"))]
                Part::Checkpoint { .. } => {
                    return Err(Interrupted::unknown("unexpected_checkpoint"));
                }
                #[cfg(feature = "fixtures")]
                Part::Checkpoint { body, units, next } => {
                    // Until the pull, the last complete meter is authoritative.
                    // Failure to confirm new funds must never start more work.
                    if !*bound {
                        return Err(Interrupted::unknown("missing_source"));
                    }
                    if self
                        .app
                        .store
                        .extend_hold(lease, next, Some(units))
                        .await
                        .is_err()
                    {
                        if let Some(t) = &self.timing {
                            t.upstream_end.get_or_init(Instant::now);
                        }
                        self.capture(&body)
                            .map_err(|_| Interrupted::unknown("incomplete"))?;
                        return Ok((body, units));
                    }
                    let crate::Deployment::Fixtures { models, .. } = &self.app.deployment else {
                        return Err(Interrupted::unknown("unexpected_checkpoint"));
                    };
                    models
                        .resume(&mut exchange, next)
                        .await
                        .map_err(|_| Interrupted::unknown("continuation"))?;
                }
                Part::Final { body, units } => {
                    if self.app.integrations().is_some() && units.total > self.plan.bound() {
                        return Err(Interrupted::unknown("meter_over_limit"));
                    }
                    if let Some(t) = &self.timing {
                        t.upstream_end.get_or_init(Instant::now);
                    }
                    self.capture(&body)
                        .map_err(|_| Interrupted::unknown("incomplete"))?;
                    return Ok((body, units));
                }
            }
        }
    }
}
