//! Verify that playback responses, broadcasts and heartbeats describe the same commits.
mod party_support;

use std::time::Duration;

use futures_util::{FutureExt, StreamExt};
use nuvio_application::ports::Subscription;
use nuvio_domain::party::{PartyEvent, PartyRealtimeEvent, PartySnapshot};
use party_support::{fixture, identity, user, Result};
use sqlx::types::JsonValue;

const START: &str = r#"{"seq":1,"paused":true,"position_ms":0,"at":1,"media_key":"movie|tt1||"}"#;
const FIRST: &str =
    r#"{"seq":2,"paused":true,"position_ms":30000,"at":2,"media_key":"movie|tt1||"}"#;
const SECOND: &str =
    r#"{"seq":2,"paused":true,"position_ms":90000,"at":2,"media_key":"movie|tt1||"}"#;

fn playback(snapshot: PartySnapshot) -> Result<JsonValue> {
    assert!(snapshot.error.is_none());
    Ok(snapshot.party.unwrap().playback_json.unwrap().parse()?)
}

async fn next_state(events: &mut Subscription<PartyRealtimeEvent>) -> Result<JsonValue> {
    let next = tokio::time::timeout(Duration::from_secs(2), events.next())
        .await?
        .unwrap();
    match &next.payload {
        PartyEvent::Broadcast {
            event,
            payload_json,
        } if event == "state" => Ok(payload_json.parse()?),
        other => panic!("unexpected event {other:?}"),
    }
}

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn only_the_current_host_can_advance_and_release_a_wait() -> Result<()> {
    let (pool, service) = fixture().await?;
    let host = user(&pool).await?;
    let guest = user(&pool).await?;
    let room = service
        .create(host, identity("host"), "{}", Some(START))
        .await?
        .party
        .unwrap();
    let joined = service.join(&room.code, guest, identity("guest")).await?;
    let member = joined.member_id.unwrap();
    let media = r#"{"meta_type":"series","meta_id":"tt2","season":1,"episode":2}"#;
    let wait =
        r#"{"paused":true,"waiting":true,"position_ms":0,"at":7,"media_key":"series|tt2|1|2"}"#;
    let play = r#"{"paused":false,"position_ms":0,"at":9,"media_key":"series|tt2|1|2"}"#;
    let mut events = service.subscribe(room.id);
    let denied = service
        .update(room.id, guest, "guest", Some(media), Some(wait))
        .await?;
    assert_eq!(denied.error.as_deref(), Some("not_host"));
    let first_wait = wait.replace("series|tt2|1|2", "movie|tt1||");
    let denied = service
        .update(room.id, guest, "guest", None, Some(&first_wait))
        .await?;
    assert_eq!(denied.error.as_deref(), Some("not_host"));
    assert!(events.next().now_or_never().is_none());

    let committed = service
        .update(room.id, host, "host", Some(media), Some(wait))
        .await?;
    assert_eq!(committed.members.len(), 2);
    let state = playback(committed)?;
    assert_eq!(state["waiting"], true);
    assert_eq!(state["seq"], 2);
    let event = tokio::time::timeout(Duration::from_secs(1), events.next())
        .await?
        .unwrap();
    assert!(matches!(
        event.payload,
        PartyEvent::Media {
            playback_json: Some(_),
            ..
        }
    ));
    assert_eq!(next_state(&mut events).await?, state);

    let denied = service
        .update(room.id, guest, "guest", None, Some(play))
        .await?;
    assert_eq!(denied.error.as_deref(), Some("not_host"));
    service
        .broadcast(room.id, guest, member, "state".into(), play.into())
        .await?;
    for stale in [FIRST, r#"{"paused":false,"position_ms":0,"at":9}"#] {
        let ignored = service
            .update(room.id, host, "host", None, Some(stale))
            .await?;
        assert_eq!(ignored.ok, Some(false));
        assert_eq!(playback(ignored)?, state);
    }
    assert!(events.next().now_or_never().is_none());

    let transferred = service.transfer_host(room.id, host, "host", member).await?;
    assert_eq!(playback(transferred)?, state);
    let denied = service
        .update(room.id, host, "host", None, Some(play))
        .await?;
    assert_eq!(denied.error.as_deref(), Some("not_host"));
    let released = playback(
        service
            .update(room.id, guest, "guest", None, Some(play))
            .await?,
    )?;
    assert_eq!(released["seq"], 3);
    assert_eq!(released["paused"], false);
    let shared = playback(
        service
            .update(room.id, host, "host", None, Some(play))
            .await?,
    )?;
    assert_eq!(shared["seq"], 4);
    Ok(())
}

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn simultaneous_controls_and_socket_updates_have_one_committed_order() -> Result<()> {
    let (pool, service) = fixture().await?;
    let host = user(&pool).await?;
    let guest = user(&pool).await?;
    let created = service
        .create(host, identity("host"), "{}", Some(START))
        .await?;
    let room = created.party.unwrap();
    let joined = service.join(&room.code, guest, identity("guest")).await?;
    let mut events = service.subscribe(room.id);

    let (a, b) = tokio::try_join!(
        service.update(room.id, host, "host", None, Some(FIRST)),
        service.update(room.id, guest, "guest", None, Some(SECOND)),
    )?;
    let mut commits = [playback(a)?, playback(b)?];
    assert_eq!(commits[0]["position_ms"], 30000);
    assert_eq!(commits[1]["position_ms"], 90000);
    assert_eq!(
        commits[0]["member_id"],
        created.member_id.unwrap().to_string()
    );
    assert_eq!(
        commits[1]["member_id"],
        joined.member_id.unwrap().to_string()
    );
    commits.sort_by_key(|s| s["seq"].as_i64());
    assert_eq!(commits[0]["seq"], 2);
    assert_eq!(commits[1]["seq"], 3);

    let mut broadcasts = [
        next_state(&mut events).await?,
        next_state(&mut events).await?,
    ];
    broadcasts.sort_by_key(|s| s["seq"].as_i64());
    assert_eq!(broadcasts, commits);
    for (user, device) in [(host, "host"), (guest, "guest")] {
        assert_eq!(
            playback(service.heartbeat(room.id, user, device).await?)?,
            commits[1]
        );
    }

    // A socket command from an older snapshot has the same server-assigned ordering.
    service
        .broadcast(
            room.id,
            guest,
            joined.member_id.unwrap(),
            "state".into(),
            FIRST.into(),
        )
        .await?;
    let sent = next_state(&mut events).await?;
    assert_eq!(sent["seq"], 4);
    assert_eq!(sent["member_id"], joined.member_id.unwrap().to_string());
    assert_eq!(
        playback(service.heartbeat(room.id, host, "host").await?)?,
        sent
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn waiting_command_rechecks_permissions_and_stale_episode_cannot_overwrite() -> Result<()> {
    let (pool, service) = fixture().await?;
    let host = user(&pool).await?;
    let guest = user(&pool).await?;
    let room = service
        .create(host, identity("host"), "{}", Some(START))
        .await?
        .party
        .unwrap();
    service.join(&room.code, guest, identity("guest")).await?;
    let mut events = service.subscribe(room.id);

    // Hold the permission change open while a second connection attempts a seek.
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE watch_parties SET host_only=true WHERE id=$1")
        .bind(room.id)
        .execute(&mut *tx)
        .await?;
    let pending = service.update(room.id, guest, "guest", None, Some(FIRST));
    tokio::pin!(pending);
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut pending)
            .await
            .is_err()
    );
    tx.commit().await?;
    assert_eq!(pending.await?.error.as_deref(), Some("not_host"));

    let stale = SECOND.replace("tt1", "tt2");
    let ignored = service
        .update(room.id, host, "host", None, Some(&stale))
        .await?;
    assert_eq!(ignored.ok, Some(false));
    assert_eq!(playback(ignored)?["seq"], 1);
    assert!(events.next().now_or_never().is_none());
    Ok(())
}
