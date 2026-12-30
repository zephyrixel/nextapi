use futures_util::StreamExt;
use redis::{AsyncCommands, Script, aio::MultiplexedConnection};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::sync::{Mutex, Notify};

use crate::StorageError as Error;

type Subscribers = Arc<Mutex<HashMap<i64, Arc<Notify>>>>;

pub struct RedisWaitRoom {
    connection: MultiplexedConnection,
    subscribers: Subscribers,
    reader: tokio::task::JoinHandle<()>,
}

pub struct Ticket {
    pub resource: i64,
    call: i64,
    pub signal: Arc<Notify>,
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
            reader,
        })
    }

    pub async fn ping(&self) -> Result<(), Error> {
        if self.reader.is_finished() {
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

    async fn update(&self, resource: i64, call: i64, action: &str, ttl: u64) -> Result<i64, Error> {
        let tag = format!("nextapi.{{{resource}}}");
        Script::new(QUEUE)
            .key(format!("{tag}.queue"))
            .key(format!("{tag}.expiry"))
            .key(format!("{tag}.seq"))
            .arg(action)
            .arg(call)
            .arg(ttl)
            .invoke_async(&mut self.connection.clone())
            .await
            .map_err(|_| Error::Unavailable)
    }

    pub async fn join(&self, resource: i64, call: i64, timeout: Duration) -> Result<Ticket, Error> {
        if self.reader.is_finished() {
            return Err(Error::Unavailable);
        }
        let signal = Arc::new(Notify::new());
        self.subscribers.lock().await.insert(call, signal.clone());
        match self
            .update(resource, call, "join", timeout.as_millis() as u64)
            .await
        {
            Ok(1) => Ok(Ticket {
                resource,
                call,
                signal,
            }),
            other => {
                self.subscribers.lock().await.remove(&call);
                Err(other.err().unwrap_or(Error::Rate))
            }
        }
    }
    pub async fn leave(&self, ticket: Ticket) {
        self.subscribers.lock().await.remove(&ticket.call);
        let _ = self.update(ticket.resource, ticket.call, "pass", 0).await;
    }
    pub async fn wake(&self, resource: i64) {
        let _ = self.update(resource, 0, "wake", 0).await;
    }
}
impl Drop for RedisWaitRoom {
    fn drop(&mut self) {
        self.reader.abort()
    }
}
