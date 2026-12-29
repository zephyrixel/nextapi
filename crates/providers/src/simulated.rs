use inference::{Connector, Event, EventSource, Exchange, Failure, Prepared, Target};
use std::time::Duration;

pub enum Step {
    Emit(Event),
    Pause(Duration),
    Reject(Failure),
    Disconnect,
}

pub struct SimulatedConnector {
    pub scenario: Vec<Step>,
}

pub struct SimulatedEvents {
    pub remaining: std::collections::VecDeque<Step>,
}

impl EventSource for SimulatedEvents {
    async fn next(&mut self) -> Result<Option<Event>, Failure> {
        todo!()
    }
}

impl Connector for SimulatedConnector {
    type Source = SimulatedEvents;
    async fn open(
        &self,
        _target: Target,
        _input: Prepared,
    ) -> Result<Exchange<Self::Source>, Failure> {
        todo!()
    }
}
