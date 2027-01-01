use super::*;
use pool::resources::checks::{self, FailureAction, Pause};
use tokio::time::{sleep_until, timeout_at};
use wire::chat::Part;
use wire::native::action::{Cache, Kind};

use gateway::invoke::{
    evidence::{self, Interrupted},
    relay,
};
use providers::{Exchange, connector::Failure};

enum Source {
    Exchange(Box<Exchange>),
    Ready(Option<Part>),
    Voice(Box<providers::grok::Voice>),
}

fn provider_failure(error: Failure) -> Interrupted {
    evidence::interpret(error.evidence())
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
            || self.execution.shutdown.is_cancelled()
            || checked.elapsed() >= Duration::from_secs(27)
            || self.started.elapsed() >= Duration::from_secs(40)
        {
            return Outcome::Interrupted {
                proof: Proof::NotSent,
                bound,
                error: Error::Unavailable.into(),
                cause: "cancel_before_send",
            };
        }
        let outcome = tokio::select! {
            biased;
            result=self.forward(permit,&mut bound,&mut sent)=>result,
            _=self.output.closed()=>Err(Interrupted::unknown("client_gone")),
            _=async {
                self.execution.shutdown.cancelled().await;
                tokio::time::sleep(Duration::from_secs(15)).await;
            }=>Err(Interrupted::unknown("shutdown")),
            _=sleep_until(self.started+Duration::from_secs(120))=>Err(evidence::interpret(inference::failure::Evidence::Timeout)),
            _=self.keep_alive(lease,checked)=>Err(Interrupted::unknown("lost_lease")),
        };
        Self::outcome(outcome, sent, bound)
    }

    fn outcome(
        outcome: Result<(Vec<u8>, chat::Usage), Interrupted>,
        sent: bool,
        bound: bool,
    ) -> Outcome<DeliveryError> {
        match outcome {
            Ok((terminal, usage)) => Outcome::Complete { usage, terminal },
            Err(Interrupted {
                proof,
                cause,
                error,
            }) => Outcome::Interrupted {
                proof: evidence::proof(proof, sent, bound, cause),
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
                timeout_at(
                    base + Duration::from_secs(27),
                    self.execution.leases.renew(lease)
                )
                .await,
                Ok(Ok(()))
            ) {
                return;
            }
            base = started;
        }
    }

    async fn open(&self, permit: Permit, sent: &mut bool) -> Result<Source, Interrupted> {
        let checked = permit.checked();
        let lease = permit.lease();
        let account = permit.consume();
        let stale =
            || Interrupted::new(Proof::NotSent, "authorization_changed", Error::Unsatisfied);
        match (
            &self.execution.deployment,
            self.target.for_account(account).map_err(|_| stale())?,
        ) {
            (Backend::Configured(config), Target::Remote { provider, request }) => {
                let (client, tokens, facts) = config
                    .credentials(
                        &self.execution.inference_access,
                        &self.execution.proxy_routes,
                        &self.plan,
                        account,
                        provider,
                    )
                    .await
                    .map_err(|_| stale())?;
                let bound = client.bind(&tokens, request, &facts).map_err(|_| {
                    Interrupted::new(Proof::NotSent, "adaptation", Error::Unsatisfied)
                })?;
                if self.output.is_closed()
                    || self.execution.shutdown.is_cancelled()
                    || checked.elapsed() >= Duration::from_secs(27)
                {
                    return Err(Interrupted::new(
                        Proof::NotSent,
                        "cancel_before_send",
                        Error::Unavailable,
                    ));
                }
                use invoke::registration::{self, Action, Registration};
                let action = match &self.input {
                    Input::Action(action) => match action.kind {
                        Kind::Search(_) => Some(Action::Search {
                            kind: action.kind.operation(),
                            native: action.native,
                            connector: action.proxy,
                        }),
                        Kind::Cache(Cache::Update | Cache::Delete) => Some(Action::ModifyObject {
                            reference: action.reference,
                            version: action.version,
                        }),
                        _ => None,
                    },
                    _ => None,
                };
                let i = self.plan.invocation();
                let registrations =
                    registration::before_send(action, request.allow_ai_credits, || {
                        client.search_quota(i.group.get())
                    })
                    .map_err(|_| stale())?;
                for registration in registrations {
                    match registration {
                        Registration::Search(search) => self
                            .execution
                            .search
                            .search_start(i, provider, search)
                            .await
                            .map_err(|e| {
                                Interrupted::new(Proof::NotSent, "search_limit", Error::from(e))
                            })?,
                        Registration::ModifyObject { id, version } => self
                            .execution
                            .provider_objects
                            .lock_object(id, version, lease)
                            .await
                            .map_err(|_| stale())?,
                        Registration::Credits => self
                            .execution
                            .provider_objects
                            .credit_permission(lease)
                            .await
                            .map_err(|_| stale())?,
                    }
                }
                *sent = true;

                let result = match &self.input {
                    Input::Action(a) if matches!(a.kind, Kind::Tts | Kind::Stt) => client
                        .media(&tokens, request, a)
                        .await
                        .and_then(|(body, measurement)| {
                            let units =
                                gateway::meter::media_units(self.plan.route().meter, measurement)
                                    .ok_or(Failure::Invalid)?;
                            Ok(Source::Ready(Some(Part::Final {
                                body,
                                units: wire::native::action::units(units),
                            })))
                        }),
                    Input::Action(a) if a.kind == Kind::Realtime => client
                        .realtime(&tokens, request.upstream())
                        .await
                        .map(|s| Source::Voice(Box::new(s))),
                    _ => client
                        .infer(&tokens, bound, &self.input)
                        .await
                        .map(|s| Source::Exchange(Box::new(s))),
                };
                if let Err(failure) = &result
                    && let Some(generation) = self.plan.authorization(account)
                {
                    let search = matches!(&self.input, Input::Action(a) if matches!(a.kind, Kind::Search(_)));
                    match checks::after_failure(failure.evidence(), search) {
                        FailureAction::Pause(pause) => {
                            let model = &self.plan.route().model;
                            let affected = if matches!(pause, Pause::Limited(_)) {
                                client.limited_models(model)
                            } else {
                                vec![model.clone()]
                            };
                            let _ = self
                                .execution
                                .account_checks
                                .pause_models(account.get(), generation, &affected, pause)
                                .await;
                        }
                        FailureAction::Recheck => {
                            let _ = self
                                .execution
                                .account_checks
                                .recheck_authorization(account.get(), generation)
                                .await;
                        }
                        FailureAction::Keep => {}
                    }
                }
                result.map_err(provider_failure)
            }
            #[cfg(feature = "fixtures")]
            (Backend::Fixture(models), Target::Fixture(format)) => {
                let Input::Conversation(input, _) = &self.input else {
                    return Err(stale());
                };
                *sent = true;
                models
                    .open(
                        account,
                        lease.call,
                        self.plan.route().platform.as_str(),
                        input,
                        *format,
                    )
                    .await
                    .map(|s| Source::Exchange(Box::new(s)))
                    .map_err(|p| Interrupted::new(p, "open", Error::Upstream))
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
        // A streaming response must produce an actual protocol frame. Headers
        // and empty keepalives alone cannot renew the first-output deadline.
        let end = self.started + Duration::from_secs(120);
        let first = if self.input.stream() || self.audio.is_some() {
            (Instant::now() + Duration::from_secs(60)).min(end)
        } else {
            end
        };
        let source = timeout_at(first, self.open(permit, sent))
            .await
            .map_err(|_| evidence::interpret(inference::failure::Evidence::Timeout))??;
        if let Some(t) = &self.timing {
            t.upstream_open.get_or_init(Instant::now);
        }

        self.read(source, lease, first, bound).await
    }

    async fn read(
        &self,
        source: Source,
        lease: Lease,
        deadline: Instant,
        bound: &mut bool,
    ) -> Result<(Vec<u8>, chat::Usage), Interrupted> {
        let mut stream = Stream {
            call: self,
            source,
            lease,
            deadline,
            end: self.started + Duration::from_secs(120),
        };
        let limit = self
            .execution
            .deployment
            .integrations()
            .map(|_| self.plan.bound());
        relay::forward(&mut stream, bound, limit).await
    }
}

struct Stream<'a> {
    call: &'a Call,
    source: Source,
    lease: Lease,
    deadline: Instant,
    end: Instant,
}

impl relay::Stream for Stream<'_> {
    type Error = Interrupted;

    fn incomplete(cause: &'static str) -> Interrupted {
        Interrupted::unknown(cause)
    }

    async fn next(&mut self) -> Result<Part, Interrupted> {
        let deadline = self.deadline;
        // Sending microphone frames does not count as upstream activity.
        loop {
            let part = match &mut self.source {
                Source::Exchange(exchange) => timeout_at(deadline, exchange.next(&self.call.input))
                    .await
                    .map_err(|_| evidence::interpret(inference::failure::Evidence::Timeout))?
                    .map_err(|_| {
                        if exchange.refused() {
                            evidence::interpret(inference::failure::Evidence::ContentRefused)
                        } else {
                            Interrupted::unknown("incomplete")
                        }
                    })?,
                Source::Ready(part) => part
                    .take()
                    .ok_or_else(|| Interrupted::unknown("incomplete"))?,
                Source::Voice(voice) => {
                    let mut input = self
                        .call
                        .audio
                        .as_ref()
                        .ok_or_else(|| Interrupted::unknown("incomplete"))?
                        .lock()
                        .await;
                    tokio::select! {
                        _ = sleep_until(deadline) => return Err(evidence::interpret(inference::failure::Evidence::Timeout)),
                        frame = input.recv() => {
                            let frame = frame.ok_or_else(|| Interrupted::unknown("client_gone"))?;
                            timeout_at(deadline, voice.send(frame))
                                .await.map_err(|_| evidence::interpret(inference::failure::Evidence::Timeout))?.map_err(provider_failure)?;
                            continue
                        }
                        result=voice.next()=>{
                            match result.map_err(provider_failure)?{
                                (body,Some(measurement)) => {
                                    let units = gateway::meter::media_units(self.call.plan.route().meter, measurement)
                                        .ok_or_else(|| Interrupted::unknown("open"))?;
                                    Part::Final { body, units: wire::native::action::units(units) }
                                },
                                (body,None)=>Part::Data(body),
                            }
                        }
                    }
                }
            };
            if let Some(t) = &self.call.timing {
                t.upstream_frame.get_or_init(Instant::now);
            }

            return Ok(part);
        }
    }

    async fn bind(&mut self) -> Result<(), Interrupted> {
        self.call
            .execution
            .output_binding
            .bind(self.lease)
            .await
            .map_err(|_| Interrupted::unknown("bind_failed"))?;
        if let Some(t) = &self.call.timing {
            t.bind.get_or_init(Instant::now);
        }

        Ok(())
    }

    async fn write(&mut self, bytes: Vec<u8>) -> Result<(), Interrupted> {
        self.deadline = (Instant::now() + Duration::from_secs(50)).min(self.end);
        if !matches!(
            timeout(Duration::from_secs(5), self.call.output.send(Ok(bytes))).await,
            Ok(Ok(()))
        ) {
            return Err(Interrupted::unknown("slow_client"));
        }
        if let Some(t) = &self.call.timing {
            t.first_write.get_or_init(Instant::now);
        }

        Ok(())
    }

    async fn extend(&mut self, next: u32, units: chat::Usage) -> Result<bool, Interrupted> {
        #[cfg(feature = "fixtures")]
        {
            Ok(self
                .call
                .execution
                .hold_changes
                .extend_hold(self.lease, next, Some(units))
                .await
                .is_ok())
        }
        #[cfg(not(feature = "fixtures"))]
        {
            let _ = (next, units);
            Err(Interrupted::unknown("unexpected_checkpoint"))
        }
    }

    async fn resume(&mut self, next: u32) -> Result<(), Interrupted> {
        #[cfg(feature = "fixtures")]
        if let Backend::Fixture(models) = &self.call.execution.deployment
            && let Source::Exchange(exchange) = &mut self.source
        {
            return models
                .resume(exchange, next)
                .await
                .map_err(|_| Interrupted::unknown("continuation"));
        }
        let _ = next;
        Err(Interrupted::unknown("unexpected_checkpoint"))
    }

    async fn capture(&mut self, body: &mut Vec<u8>) -> Result<(), Interrupted> {
        let lease = self.lease;
        if let Some(t) = &self.call.timing {
            t.upstream_end.get_or_init(Instant::now);
        }
        if let Source::Exchange(exchange) = &self.source
            && let Some(credits) = exchange.credits_consumed()
        {
            self.call
                .execution
                .provider_objects
                .credit_observation(lease, credits)
                .await
                .map_err(|_| Interrupted::unknown("credit_evidence"))?;
        }
        self.call
            .capture_object(lease, body)
            .map_err(|_| Interrupted::unknown("incomplete"))?;
        self.call
            .capture(lease.account, body)
            .map_err(|_| Interrupted::unknown("incomplete"))?;

        Ok(())
    }
}

#[cfg(all(test, feature = "fixtures"))]
mod tests;
