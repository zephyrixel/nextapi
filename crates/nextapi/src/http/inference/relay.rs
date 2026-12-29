use super::*;
use tokio::time::{sleep_until, timeout_at};
use wire::chat::Part;

impl Call {
    pub(super) async fn exchange(&self, permit: Permit) -> Outcome {
        let lease = permit.lease();
        let mut bound = false;
        // Measure from before the database took its snapshot. Pool and commit
        // latency must never extend an unconfirmed lease.
        let checked = Instant::from_std(permit.checked());
        if self.output.is_closed()
            || self.app.shutdown.is_cancelled()
            || checked.elapsed() >= Duration::from_secs(27)
            || self.started.elapsed() >= Duration::from_secs(40)
        {
            return Outcome {
                proof: Proof::NotSent,
                bound,
                terminal: None,
                cause: "cancel_before_send",
            };
        }
        let outcome = tokio::select! {
            biased;
            result=self.forward(permit,&mut bound)=>result,
            _=self.output.closed()=>Err((Proof::Unknown,"client_gone")),
            _=self.app.shutdown.cancelled()=>Err((Proof::Unknown,"shutdown")),
            _=sleep_until(self.started+Duration::from_secs(120))=>Err((Proof::Unknown,"deadline")),
            _=self.keep_alive(lease,checked)=>Err((Proof::Unknown,"lost_lease")),
        };
        match outcome {
            Ok((body, units)) => Outcome {
                proof: Proof::Complete(units),
                bound,
                terminal: Some(body),
                cause: "metered",
            },
            Err((proof, cause)) => Outcome {
                proof,
                bound,
                terminal: None,
                cause,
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

    async fn forward(
        &self,
        permit: Permit,
        bound: &mut bool,
    ) -> Result<(Vec<u8>, chat::Usage), (Proof, &'static str)> {
        let lease = permit.lease();
        let mut exchange = self
            .app
            .models
            .open(
                permit.consume(),
                lease.call,
                &self.plan.platform,
                &self.input,
                self.format,
            )
            .await
            .map_err(|p| (p, "open"))?;
        if let Some(t) = &self.timing {
            t.upstream_open.get_or_init(Instant::now);
        }
        loop {
            let part = exchange
                .next(&self.input)
                .await
                .map_err(|p| (p, "incomplete"))?;
            if let Some(t) = &self.timing {
                t.upstream_frame.get_or_init(Instant::now);
            }
            if !*bound && matches!(part, Part::Data(_)) {
                self.app
                    .store
                    .bind_output(lease)
                    .await
                    .map_err(|_| (Proof::Unknown, "bind_failed"))?;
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
                        return Err((Proof::Unknown, "slow_client"));
                    }
                    if let Some(t) = &self.timing {
                        t.first_write.get_or_init(Instant::now);
                    }
                }
                Part::Checkpoint { body, units, next } => {
                    // Until the pull, the last complete meter is authoritative.
                    // Failure to confirm new funds must never start more work.
                    if !*bound {
                        return Err((Proof::Unknown, "missing_source"));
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
                        return Ok((body, units));
                    }
                    self.app
                        .models
                        .resume(&mut exchange, next)
                        .await
                        .map_err(|p| (p, "continuation"))?;
                }
                Part::Final { body, units } => {
                    if let Some(t) = &self.timing {
                        t.upstream_end.get_or_init(Instant::now);
                    }
                    return Ok((body, units));
                }
            }
        }
    }
}
