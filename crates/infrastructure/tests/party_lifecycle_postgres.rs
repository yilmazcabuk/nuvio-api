//! Opt-in, disposable PostgreSQL checks. Age only synthetic seats instead of sleeping.
mod party_support;

use std::time::Duration;

use futures_util::{FutureExt, StreamExt};
use nuvio_domain::party::{PartyEvent, PartyReaction, PARTY_HEARTBEAT_GRACE_SECS};
use party_support::{fixture, identity, user, Result};
use sqlx::PgPool;
use uuid::Uuid;

async fn age(pool: &PgPool, ids: &[Uuid], seconds: i32) -> Result<()> {
    let rows = sqlx::query("UPDATE watch_party_members SET last_seen_at=NOW()-make_interval(secs => $2::int) WHERE id=ANY($1)")
        .bind(ids).bind(seconds).execute(pool).await?;
    assert_eq!(rows.rows_affected(), ids.len() as u64);
    Ok(())
}

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn explicit_handoff_preserves_the_room_and_only_one_host_wins() -> Result<()> {
    let (pool, party) = fixture().await?;
    let owner = user(&pool).await?;
    let guest = user(&pool).await?;
    let created = party.create(owner, identity("host"), "{}", None).await?;
    let room = created.party.unwrap();
    let host = created.member_id.unwrap();
    party.set_host_only(room.id, owner, "host", true).await?;
    let first = party
        .join(&room.code, guest, identity("first"))
        .await?
        .member_id
        .unwrap();
    let second = party
        .join(&room.code, guest, identity("second"))
        .await?
        .member_id
        .unwrap();
    let mut events = party.subscribe(room.id);
    assert!(party
        .transfer_host(room.id, guest, "host", first)
        .await
        .is_err());
    assert_eq!(
        party
            .transfer_host(room.id, guest, "first", second)
            .await?
            .error
            .as_deref(),
        Some("not_host")
    );
    for target in [host, Uuid::new_v4()] {
        assert_eq!(
            party
                .transfer_host(room.id, owner, "host", target)
                .await?
                .error
                .as_deref(),
            Some("target_not_found")
        );
    }
    assert!(events.next().now_or_never().is_none());

    let (a, b) = tokio::try_join!(
        party.transfer_host(room.id, owner, "host", first),
        party.transfer_host(room.id, owner, "host", second),
    )?;
    let (accepted, rejected) = if a.error.is_none() { (a, b) } else { (b, a) };
    assert_eq!(rejected.error.as_deref(), Some("not_host"));
    assert_eq!(accepted.member_id, Some(host));
    assert_eq!(accepted.members.len(), 3);
    let new_room = accepted.party.unwrap();
    assert!(new_room.host_only);
    assert_eq!(new_room.host_user_id, guest);
    let next = new_room.host_member_id.unwrap();
    assert!([first, second].contains(&next));
    let event = tokio::time::timeout(Duration::from_secs(1), events.next())
        .await?
        .unwrap();
    assert_eq!(event.sender_member_id, Some(host));
    assert!(matches!(event.payload, PartyEvent::Control {
        host_only: true, host_member_id: Some(id)
    } if id == next));
    assert!(events.next().now_or_never().is_none());
    assert!(
        !party
            .socket_permissions(room.id, owner, host)
            .await?
            .is_host
    );
    assert!(
        party
            .socket_permissions(room.id, guest, next)
            .await?
            .is_host
    );
    assert_eq!(
        party.end(room.id, owner, "host").await?.error.as_deref(),
        Some("not_host")
    );
    assert_eq!(party.preview(&room.code).await?.host.unwrap().id, next);
    // The previous host retained a seat, so normal handoff can promote them again.
    party
        .leave(
            room.id,
            guest,
            if next == first { "first" } else { "second" },
        )
        .await?;
    assert_eq!(party.preview(&room.code).await?.host.unwrap().id, host);
    Ok(())
}

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn guest_reactions_require_active_membership_and_do_not_enter_chat_or_presence() -> Result<()>
{
    let (pool, party) = fixture().await?;
    let owner = user(&pool).await?;
    let guest = user(&pool).await?;
    let room = party
        .create(owner, identity("host"), "{}", None)
        .await?
        .party
        .unwrap();
    party.set_host_only(room.id, owner, "host", true).await?;
    let seat = party
        .join(&room.code, guest, identity("guest"))
        .await?
        .member_id
        .unwrap();
    let mut events = party.subscribe(room.id);
    let reaction = PartyReaction::parse("clap").unwrap();
    assert!(party.react(room.id, owner, seat, reaction).await.is_err());
    party.react(room.id, guest, seat, reaction).await?;
    let event = tokio::time::timeout(Duration::from_secs(1), events.next())
        .await?
        .unwrap();
    assert_eq!(event.sender_member_id, Some(seat));
    assert!(matches!(event.payload, PartyEvent::Reaction {
        member_id, reaction: signal
    } if member_id == seat && signal == reaction));
    assert!(party
        .list_messages(room.id, guest, "guest", None)
        .await?
        .messages
        .is_empty());
    assert!(party.presence(room.id).is_empty());
    party.remove_member(room.id, owner, "host", seat).await?;
    assert!(party.react(room.id, guest, seat, reaction).await.is_err());
    assert_eq!(
        party
            .transfer_host(room.id, owner, "host", seat)
            .await?
            .error
            .as_deref(),
        Some("target_not_found")
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn preview_shows_only_public_details_for_active_seats_without_joining() -> Result<()> {
    let (pool, party) = fixture().await?;
    let owner = user(&pool).await?;
    let guest = user(&pool).await?;
    let mut host = identity("host");
    host.avatar_color = Some("#acB123".into());
    host.avatar_url = Some("https://private.invalid/avatar?token=secret".into());
    let created = party.create(owner, host, "{}", None).await?;
    let room = created.party.unwrap();
    let mut visitor = identity("guest");
    visitor.display_name = "J\u{202e}a\nne".into();
    visitor.avatar_url = Some("file:///private/avatar.jpg".into());
    visitor.avatar_color = Some("#abcdef/path".into());
    let joined = party.join(&room.code, guest, visitor).await?;
    for _ in 0..2 {
        let preview = party.preview(&room.code).await?;
        let host = preview.host.unwrap();
        assert_eq!(Some(host.id), created.member_id);
        assert_eq!(host.avatar_color.as_deref(), Some("#acB123"));
        assert!(host.avatar_url.is_none());
        assert_eq!(preview.participants.len(), 2);
        assert!(preview
            .participants
            .iter()
            .all(|member| member.avatar_url.is_none()));
        let visitor = preview
            .participants
            .iter()
            .find(|m| Some(m.id) == joined.member_id)
            .unwrap();
        assert_eq!(visitor.display_name, "Jane");
        assert!(visitor.avatar_color.is_none());
    }
    party.leave(room.id, guest, "guest").await?;
    let preview = party.preview(&room.code).await?;
    assert_eq!(preview.participants.len(), 1);
    assert_eq!(Some(preview.participants[0].id), created.member_id);
    party.end(room.id, owner, "host").await?;
    let ended = party.preview(&room.code).await?;
    assert!(ended.host.is_none() && ended.participants.is_empty());
    Ok(())
}

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn heartbeat_keeps_host_then_expiry_hands_off_once_and_closes_an_empty_room() -> Result<()> {
    let (pool, party) = fixture().await?;
    let owner = user(&pool).await?;
    let guest = user(&pool).await?;
    let created = party.create(owner, identity("host"), "{}", None).await?;
    let room = created.party.unwrap();
    let host = created.member_id.unwrap();
    party.set_host_only(room.id, owner, "host", true).await?;
    let idle = party
        .join(&room.code, guest, identity("idle"))
        .await?
        .member_id
        .unwrap();
    let next = party
        .join(&room.code, guest, identity("next"))
        .await?
        .member_id
        .unwrap();
    party
        .track_presence(room.id, owner, host, 1, "{}".into())
        .await?;

    // A short outage retains the host, permissions and presence.
    age(&pool, &[host], PARTY_HEARTBEAT_GRACE_SECS / 2).await?;
    let restored = party.heartbeat(room.id, owner, "host").await?;
    assert_eq!(restored.member_id, Some(host));
    assert_eq!(restored.party.unwrap().host_member_id, Some(host));
    assert!(party.presence(room.id).contains_key(&host));
    assert!(!party
        .socket_permissions(room.id, guest, next)
        .await?
        .can_control());

    // Expire the two oldest seats together. A simultaneous refresh must not publish twice.
    let mut events = party.subscribe(room.id);
    age(&pool, &[host, idle], PARTY_HEARTBEAT_GRACE_SECS + 1).await?;
    assert!(party
        .socket_permissions(room.id, owner, host)
        .await
        .is_err());
    let (a, b) = tokio::try_join!(
        party.heartbeat(room.id, guest, "next"),
        party.heartbeat(room.id, guest, "next")
    )?;
    for snapshot in [a, b] {
        assert_eq!(snapshot.members.len(), 1);
        let active = snapshot.party.unwrap();
        assert_eq!(active.host_member_id, Some(next));
        assert_eq!(active.host_user_id, guest);
        assert!(active.host_only);
    }
    assert!(party.presence(room.id).is_empty());
    assert!(party
        .socket_permissions(room.id, guest, next)
        .await?
        .can_control());
    assert_eq!(
        party
            .heartbeat(room.id, owner, "host")
            .await?
            .error
            .as_deref(),
        Some("not_member")
    );
    assert_eq!(
        party.end(room.id, owner, "host").await?.error.as_deref(),
        Some("not_member")
    );
    assert!(party
        .list_messages(room.id, owner, "host", None)
        .await
        .is_err());
    let mut left = vec![];
    for _ in 0..3 {
        let event = tokio::time::timeout(Duration::from_secs(1), events.next())
            .await?
            .unwrap();
        match event.payload {
            PartyEvent::Presence {
                member_id,
                joined: false,
                ..
            } => assert_eq!(member_id, host),
            PartyEvent::MemberLeft {
                member_id,
                host_member_id,
            } => {
                assert_eq!(host_member_id, Some(next));
                assert!(event.payload.closes_session(member_id));
                assert!(!event.payload.closes_session(next));
                left.push(member_id);
            }
            _ => panic!("unexpected room event"),
        }
    }
    assert_eq!(left.len(), 2);
    assert!(left.contains(&host) && left.contains(&idle));

    // With no clients left to poll, the periodic worker still retires the room.
    age(&pool, &[next], PARTY_HEARTBEAT_GRACE_SECS + 1).await?;
    party.expire_idle_members().await?;
    let event = tokio::time::timeout(Duration::from_secs(1), events.next())
        .await?
        .unwrap();
    assert!(matches!(event.payload, PartyEvent::Ended { party_id } if party_id == room.id));
    assert_eq!(
        party.preview(&room.code).await?.error.as_deref(),
        Some("party_ended")
    );
    assert_eq!(
        party
            .join(&room.code, guest, identity("new"))
            .await?
            .error
            .as_deref(),
        Some("party_ended")
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires NUVIO_TEST_DATABASE_URL for disposable PostgreSQL"]
async fn no_overbooking_or_restoring_removed_members_on_rejoin() -> Result<()> {
    let (pool, party) = fixture().await?;
    let user = user(&pool).await?;
    let room = party
        .create(user, identity("host"), "{}", None)
        .await?
        .party
        .unwrap();
    sqlx::query("UPDATE watch_parties SET max_members=2 WHERE id=$1")
        .bind(room.id)
        .execute(&pool)
        .await?;
    let first = party
        .join(&room.code, user, identity("first"))
        .await?
        .member_id;
    let reconnected = party.join(&room.code, user, identity("first")).await?;
    assert_eq!(reconnected.member_id, first);
    assert_eq!(reconnected.members.len(), 2);
    age(&pool, &[first.unwrap()], PARTY_HEARTBEAT_GRACE_SECS + 1).await?;
    assert_eq!(party.preview(&room.code).await?.participants.len(), 1);
    assert_eq!(
        party
            .heartbeat(room.id, user, "first")
            .await?
            .error
            .as_deref(),
        Some("not_member")
    );
    let other = party
        .join(&room.code, user, identity("other"))
        .await?
        .member_id
        .unwrap();
    assert_eq!(
        party
            .join(&room.code, user, identity("first"))
            .await?
            .error
            .as_deref(),
        Some("party_full")
    );
    party.remove_member(room.id, user, "host", other).await?;
    assert_eq!(
        party
            .join(&room.code, user, identity("other"))
            .await?
            .error
            .as_deref(),
        Some("removed")
    );
    assert_eq!(
        party
            .join(&room.code, user, identity("first"))
            .await?
            .member_id,
        first
    );
    party.leave(room.id, user, "host").await?;
    assert_eq!(
        party.preview(&room.code).await?.host.unwrap().id,
        first.unwrap()
    );
    party.end(room.id, user, "first").await?;
    Ok(())
}
