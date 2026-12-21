use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use futures_util::stream;
use nuvio_application::ports::Subscription;
use tokio::sync::broadcast;
use uuid::Uuid;

type Rooms<T> = Arc<RwLock<HashMap<Uuid, broadcast::Sender<Arc<T>>>>>;

/// Keep a bounded channel only while a room has listeners.
#[derive(Debug)]
pub(super) struct RoomChannels<T, const CAPACITY: usize>(Rooms<T>);

impl<T, const CAPACITY: usize> Default for RoomChannels<T, CAPACITY> {
    fn default() -> Self {
        Self(Default::default())
    }
}

impl<T: Send + Sync + 'static, const CAPACITY: usize> RoomChannels<T, CAPACITY> {
    pub fn subscribe(&self, party_id: Uuid) -> Subscription<T> {
        let receiver = self
            .0
            .write()
            .unwrap()
            .entry(party_id)
            .or_insert_with(|| broadcast::channel(CAPACITY).0)
            .subscribe();
        let listener = Listener {
            rooms: self.0.clone(),
            party_id,
            receiver: Some(receiver),
        };
        Box::pin(stream::unfold(listener, |mut listener| async move {
            // A lagged socket may have missed a removal. Disconnect it.
            let event = listener.receiver.as_mut()?.recv().await.ok()?;
            Some((event, listener))
        }))
    }

    pub fn publish(&self, party_id: Uuid, event: T) {
        if let Some(sender) = self.0.read().unwrap().get(&party_id) {
            let _ = sender.send(Arc::new(event));
        }
    }
}

struct Listener<T> {
    rooms: Rooms<T>,
    party_id: Uuid,
    receiver: Option<broadcast::Receiver<Arc<T>>>,
}

impl<T> Drop for Listener<T> {
    fn drop(&mut self) {
        // Release the receiver before counting, even on a failed WebSocket upgrade.
        self.receiver.take();
        let mut rooms = self.rooms.write().unwrap();
        if rooms
            .get(&self.party_id)
            .is_some_and(|tx| tx.receiver_count() == 0)
        {
            rooms.remove(&self.party_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use futures_util::StreamExt;

    use super::*;

    #[tokio::test]
    async fn shares_events_and_removes_the_room_after_the_last_listener() {
        let rooms = RoomChannels::<String, 2>::default();
        let id = Uuid::new_v4();
        let mut first = rooms.subscribe(id);
        let mut second = rooms.subscribe(id);
        rooms.publish(id, "one".into());
        assert!(Arc::ptr_eq(
            &first.next().await.unwrap(),
            &second.next().await.unwrap()
        ));
        drop(first);
        rooms.publish(id, "two".into());
        assert_eq!(*second.next().await.unwrap(), "two");
        drop(second);
        assert!(rooms.0.read().unwrap().is_empty());
        drop(rooms.subscribe(id));
        assert!(rooms.0.read().unwrap().is_empty());
    }

    #[tokio::test]
    async fn lag_ends_a_subscription_and_releases_the_channel() {
        let rooms = RoomChannels::<u8, 1>::default();
        let id = Uuid::new_v4();
        let mut slow = rooms.subscribe(id);
        rooms.publish(id, 1);
        rooms.publish(id, 2);
        assert!(slow.next().await.is_none());
        assert!(rooms.0.read().unwrap().is_empty());
    }
}
