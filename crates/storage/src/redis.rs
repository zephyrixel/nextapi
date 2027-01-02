use futures_util::{
    FutureExt, StreamExt,
    future::{BoxFuture, Shared},
};
use pool::{WaitError, WaitPlan, WaitRoom, Wake};
use redis::{AsyncCommands, Script, aio::MultiplexedConnection};
use std::{collections::HashMap, sync::Arc};
use tokio::sync::{Mutex, Notify};

use crate::StorageError as Error;

type Subscribers = Arc<Mutex<HashMap<i64, Arc<Notify>>>>;

pub struct RedisWaitRoom {
    connection: MultiplexedConnection,
    subscribers: Subscribers,
    reader: Shared<BoxFuture<'static, ()>>,
    subscription: tokio::task::AbortHandle,
}

pub struct Ticket {
    signal: Arc<Notify>,
    cleanup: Option<BoxFuture<'static, ()>>,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        // Cancellation can interrupt registration or the normal leave path.
        if let Some(cleanup) = self.cleanup.take() {
            tokio::spawn(cleanup);
        }
    }
}

// Both sets and the sequence share a Redis Cluster hash tag. A ticket merely
// schedules one new PostgreSQL admission attempt. It conveys no execution right.
const QUEUE: &str = include_str!("wait.lua");

impl RedisWaitRoom {
    pub async fn connect(endpoint: &str) -> Result<Self, Error> {
        let client = redis::Client::open(endpoint).map_err(|_| Error::Unavailable)?;
        let connection = client
            .get_multiplexed_async_connection()
            .await
            .map_err(|_| Error::Unavailable)?;
        let mut sub = client
            .get_async_pubsub()
            .await
            .map_err(|_| Error::Unavailable)?;
        sub.subscribe("nextapi.wake")
            .await
            .map_err(|_| Error::Unavailable)?;
        let subscribers: Subscribers = Arc::default();
        let pending = subscribers.clone();
        let reader = tokio::spawn(async move {
            let mut messages = sub.into_on_message();
            while let Some(msg) = messages.next().await {
                if let Ok(id) = msg.get_payload::<i64>()
                    && let Some(signal) = pending.lock().await.get(&id)
                {
                    signal.notify_one();
                }
            }
            for signal in pending.lock().await.values() {
                signal.notify_one()
            }
        });
        Ok(Self {
            connection,
            subscribers,
            subscription: reader.abort_handle(),
            reader: reader.map(drop).boxed().shared(),
        })
    }

    /// The subscription cannot terminate normally while the deployment is live.
    pub async fn disconnected(&self) {
        self.reader.clone().await;
    }

    pub async fn ping(&self) -> Result<(), Error> {
        if self.subscription.is_finished() {
            return Err(Error::Unavailable);
        }
        self.connection
            .clone()
            .ping::<String>()
            .await
            .map(|_| ())
            .map_err(|_| Error::Unavailable)
    }

    pub async fn throttle(
        &self,
        ip: std::net::IpAddr,
        category: &str,
        limit: i64,
    ) -> Result<(), Error> {
        let used: i64 = Script::new(
            "
            if tonumber(redis.call('get',KEYS[2]) or 0)>=30 then return -1 end
            local n=redis.call('incr',KEYS[1])
            if n==1 then redis.call('expire',KEYS[1],60) end
            return n",
        )
        .key(format!("nextapi.{{{ip}}}.{category}"))
        .key(format!("nextapi.{{{ip}}}.invalid"))
        .invoke_async(&mut self.connection.clone())
        .await
        .map_err(|_| Error::Unavailable)?;
        if used < 0 || used > limit {
            return Err(Error::Rate);
        }
        Ok(())
    }

    /// Charge only identities that the store has already authenticated.
    pub async fn throttle_subject(
        &self,
        category: &'static str,
        id: i64,
        limit: i64,
    ) -> Result<(), Error> {
        let n: i64 = Script::new(
            "local n=redis.call('incr',KEYS[1])
             if n==1 then redis.call('expire',KEYS[1],60) end
             return n",
        )
        .key(format!("nextapi.{category}.{id}"))
        .invoke_async(&mut self.connection.clone())
        .await
        .map_err(|_| Error::Unavailable)?;
        if n > limit {
            return Err(Error::Rate);
        }
        Ok(())
    }

    pub async fn reject_identity(&self, ip: std::net::IpAddr) -> Result<(), Error> {
        Script::new("if redis.call('incr',KEYS[1])==1 then redis.call('expire',KEYS[1],60) end")
            .key(format!("nextapi.{{{ip}}}.invalid"))
            .invoke_async(&mut self.connection.clone())
            .await
            .map_err(|_| Error::Unavailable)
    }

    async fn update(
        mut connection: MultiplexedConnection,
        resource: i64,
        call: i64,
        action: &str,
        ttl: u64,
    ) -> Result<i64, WaitError> {
        let tag = format!("nextapi.{{{resource}}}");
        Script::new(QUEUE)
            .key(format!("{tag}.queue"))
            .key(format!("{tag}.expiry"))
            .key(format!("{tag}.seq"))
            .arg(action)
            .arg(call)
            .arg(ttl)
            .invoke_async(&mut connection)
            .await
            .map_err(|_| WaitError::Unavailable)
    }

    pub async fn wake(&self, resource: i64) {
        let _ = Self::update(self.connection.clone(), resource, 0, "wake", 0).await;
    }
}

impl WaitRoom for RedisWaitRoom {
    type Ticket = Ticket;

    async fn join(&self, plan: WaitPlan) -> Result<Self::Ticket, WaitError> {
        if self.subscription.is_finished() {
            return Err(WaitError::Unavailable);
        }
        let ttl = plan
            .deadline
            .saturating_duration_since(std::time::Instant::now())
            .as_millis() as u64;
        if ttl == 0 {
            return Err(WaitError::Expired);
        }
        let call = plan.call.get();
        let resource = plan.capacity.get();
        let signal = Arc::new(Notify::new());
        let subscribers = self.subscribers.clone();
        subscribers.lock().await.insert(call, signal.clone());
        let connection = self.connection.clone();
        let mut ticket = Ticket {
            signal,
            cleanup: Some(Box::pin(async move {
                subscribers.lock().await.remove(&call);
                let _ = Self::update(connection, resource, call, "pass", 0).await;
            })),
        };
        if Self::update(self.connection.clone(), resource, call, "join", ttl).await? == 0 {
            self.subscribers.lock().await.remove(&call);
            ticket.cleanup = None;
            return Err(WaitError::Full);
        }
        Ok(ticket)
    }

    async fn wait(
        &self,
        ticket: &mut Ticket,
        until: std::time::Instant,
    ) -> Result<Wake, WaitError> {
        if self.subscription.is_finished() {
            return Err(WaitError::Unavailable);
        }
        tokio::select! {
            _ = ticket.signal.notified() => Ok(Wake::CapacityChanged),
            _ = tokio::time::sleep_until(until.into()) => Ok(Wake::LeaseBoundary),
        }
    }

    async fn leave(&self, mut ticket: Ticket) {
        if let Some(cleanup) = &mut ticket.cleanup {
            cleanup.await;
        }
        ticket.cleanup = None;
    }
}

impl Drop for RedisWaitRoom {
    fn drop(&mut self) {
        self.subscription.abort()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[tokio::test]
    #[ignore = "isolated Redis via tools/m0/postgres.py"]
    async fn wake_timeout_and_cancel_release_tickets() {
        let port = std::env::var("M0_REDIS_PORT").unwrap();
        let room = RedisWaitRoom::connect(&format!("redis://127.0.0.1:{port}"))
            .await
            .unwrap();
        let plan = WaitPlan {
            capacity: 1.try_into().unwrap(),
            call: 2.try_into().unwrap(),
            deadline: Instant::now() + Duration::from_secs(10),
        };
        let expired = WaitPlan {
            deadline: Instant::now(),
            ..plan
        };
        assert!(matches!(room.join(expired).await, Err(WaitError::Expired)));
        let mut ticket = room.join(plan).await.unwrap();
        room.wake(plan.capacity.get()).await;
        assert_eq!(
            room.wait(&mut ticket, plan.deadline).await,
            Ok(Wake::CapacityChanged)
        );
        assert_eq!(
            room.wait(&mut ticket, Instant::now()).await,
            Ok(Wake::LeaseBoundary)
        );
        let mut conn = room.connection.clone();
        let keys = ["nextapi.{1}.queue", "nextapi.{1}.expiry"];
        assert_eq!(conn.exists::<_, usize>(&keys).await.unwrap(), 2);
        room.leave(ticket).await;
        assert_eq!(conn.exists::<_, usize>(&keys).await.unwrap(), 0);
        drop(room.join(plan).await.unwrap());
        tokio::time::timeout(Duration::from_secs(2), async {
            while conn.exists::<_, usize>(&keys).await.unwrap() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(room.subscribers.lock().await.is_empty());
    }
}
