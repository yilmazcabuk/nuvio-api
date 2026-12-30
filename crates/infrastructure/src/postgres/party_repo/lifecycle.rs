use nuvio_application::ports::{ExpiredSeats, PartyScope};
use nuvio_domain::party::PARTY_HEARTBEAT_GRACE_SECS;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

/// The usual case is one read without a transaction. Only lock rooms that need work.
pub(super) async fn expire_idle_members(
    pool: &PgPool,
    scope: PartyScope<'_>,
) -> Result<Vec<ExpiredSeats>, sqlx::Error> {
    let (id, code) = match scope {
        PartyScope::Room(id) => (Some(id), None),
        PartyScope::Code(code) => (None, Some(code)),
        PartyScope::Maintenance => (None, None),
    };
    let candidates = sqlx::query_scalar::<_, Uuid>(
        "SELECT p.id FROM watch_parties p
         WHERE p.status='active' AND ($1::uuid IS NULL OR p.id=$1) AND ($2::text IS NULL OR p.code=$2)
           AND EXISTS (SELECT 1 FROM watch_party_members m
                       WHERE m.party_id=p.id AND m.status='active'
                         AND m.last_seen_at <= NOW() - make_interval(secs => $3::int))
         LIMIT 64",
    )
    .bind(id)
    .bind(code)
    .bind(PARTY_HEARTBEAT_GRACE_SECS)
    .fetch_all(pool)
    .await?;
    if candidates.is_empty() {
        return Ok(Vec::new());
    }

    let mut tx = pool.begin().await?;
    // Like explicit leave, join and playback changes, lock rooms before their members.
    // Recheck expiry under the lock so a heartbeat or another cleanup can win the race.
    let rooms = sqlx::query_as::<_, (Uuid, Option<Uuid>)>(
        "SELECT id, host_member_id FROM watch_parties
         WHERE id=ANY($1) AND status='active' ORDER BY id FOR UPDATE",
    )
    .bind(&candidates)
    .fetch_all(&mut *tx)
    .await?;
    let mut changes = Vec::new();
    for (party_id, host) in rooms {
        let members = sqlx::query_scalar::<_, Uuid>(
            "UPDATE watch_party_members SET status='left', is_host=false, left_at=NOW()
             WHERE party_id=$1 AND status='active'
               AND last_seen_at <= NOW() - make_interval(secs => $2::int)
             RETURNING id",
        )
        .bind(party_id)
        .bind(PARTY_HEARTBEAT_GRACE_SECS)
        .fetch_all(&mut *tx)
        .await?;
        if members.is_empty() {
            continue;
        }
        let host_member_id = match host {
            Some(id) if !members.contains(&id) => Some(id),
            _ => transfer_host(&mut tx, party_id, None).await?,
        };
        changes.push(ExpiredSeats {
            party_id,
            members,
            host_member_id,
        });
    }
    tx.commit().await?;
    Ok(changes)
}

/// Hold the room lock throughout. With no requested successor, a departing host
/// passes ownership to the longest-present eligible member or closes an empty room.
pub(super) async fn transfer_host(
    connection: &mut PgConnection,
    party_id: Uuid,
    target: Option<Uuid>,
) -> Result<Option<Uuid>, sqlx::Error> {
    let successor = sqlx::query_as::<_, (Uuid, Uuid)>(
        "SELECT id, user_id FROM watch_party_members
         WHERE party_id=$1 AND status='active' AND user_id IS NOT NULL
           AND ($2::uuid IS NULL OR id=$2)
           AND last_seen_at > NOW() - make_interval(secs => $3::int)
         ORDER BY joined_at, id LIMIT 1 FOR UPDATE",
    )
    .bind(party_id)
    .bind(target)
    .bind(PARTY_HEARTBEAT_GRACE_SECS)
    .fetch_optional(&mut *connection)
    .await?;
    if let Some((next, owner)) = successor {
        sqlx::query("UPDATE watch_party_members SET is_host=(id=$2) WHERE party_id=$1 AND (is_host OR id=$2)")
            .bind(party_id).bind(next).execute(&mut *connection).await?;
        sqlx::query("UPDATE watch_parties SET host_member_id=$2, host_user_id=$3, updated_at=NOW() WHERE id=$1")
            .bind(party_id).bind(next).bind(owner).execute(connection).await?;
        Ok(Some(next))
    } else {
        if target.is_none() {
            sqlx::query("UPDATE watch_parties SET status='ended', host_member_id=NULL, ended_at=NOW(), updated_at=NOW() WHERE id=$1")
                .bind(party_id).execute(connection).await?;
        }
        Ok(None)
    }
}

/// Keep a host action from landing after automatic host transfer or room closure.
pub(super) async fn lock_for_host_action(
    connection: &mut PgConnection,
    party_id: Uuid,
    device_id: &str,
) -> Result<Option<(Uuid, bool)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT m.id, m.id=p.host_member_id FROM watch_parties p
         JOIN watch_party_members m ON m.party_id=p.id
         WHERE p.id=$1 AND p.status='active' AND m.device_id=$2 AND m.status='active'
           AND m.last_seen_at > NOW() - make_interval(secs => $3::int)
         FOR UPDATE OF p",
    )
    .bind(party_id)
    .bind(device_id)
    .bind(PARTY_HEARTBEAT_GRACE_SECS)
    .fetch_optional(connection)
    .await
}
