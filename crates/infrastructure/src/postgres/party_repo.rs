mod lifecycle;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nuvio_application::ports::{ExpiredSeats, PartyController, PartyRepository, PartyScope};
use nuvio_domain::party::PARTY_HEARTBEAT_GRACE_SECS;
use nuvio_domain::party::{
    PartyChatHistory, PartyChatMessage, PartyChatSendResult, PartyIdentity, PartyMember,
    PartyPreview, PartyRoom, PartySnapshot, SocketPermissions,
};
use nuvio_domain::DomainError;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

#[derive(Debug, Clone, FromRow)]
struct PartyRoomRow {
    id: Uuid,
    code: String,
    host_user_id: Uuid,
    host_member_id: Option<Uuid>,
    host_only: bool,
    max_members: i32,
    media_json: String,
    playback_json: Option<String>,
    status: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<PartyRoomRow> for PartyRoom {
    fn from(r: PartyRoomRow) -> Self {
        Self {
            id: r.id,
            code: r.code,
            host_user_id: r.host_user_id,
            host_member_id: r.host_member_id,
            host_only: r.host_only,
            max_members: r.max_members,
            media_json: r.media_json,
            playback_json: r.playback_json,
            status: r.status,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

#[derive(Debug, Clone, FromRow)]
struct PartyMemberRow {
    id: Uuid,
    display_name: String,
    avatar_url: Option<String>,
    avatar_color: Option<String>,
}

impl From<PartyMemberRow> for PartyMember {
    fn from(r: PartyMemberRow) -> Self {
        Self {
            id: r.id,
            display_name: r.display_name,
            avatar_url: r.avatar_url,
            avatar_color: r.avatar_color,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PgPartyRepository {
    pool: PgPool,
}

impl PgPartyRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    fn err_snapshot(code: &str) -> PartySnapshot {
        PartySnapshot {
            party: None,
            members: vec![],
            member_id: None,
            server_time_ms: Utc::now().timestamp_millis(),
            error: Some(code.to_string()),
            ok: Some(false),
        }
    }

    async fn load_snapshot(
        &self,
        party_id: Uuid,
        member_id: Option<Uuid>,
    ) -> Result<PartySnapshot, DomainError> {
        let mut conn = self.pool.acquire().await.map_err(map_db_err)?;
        Self::load_snapshot_in(&mut conn, party_id, member_id).await
    }

    async fn load_snapshot_in(
        conn: &mut sqlx::PgConnection,
        party_id: Uuid,
        member_id: Option<Uuid>,
    ) -> Result<PartySnapshot, DomainError> {
        let party = sqlx::query_as::<_, PartyRoomRow>(
            r#"
            SELECT id, code, host_user_id, host_member_id, host_only, max_members,
                   media_json::text AS media_json, playback_json::text AS playback_json,
                   status, created_at, updated_at
            FROM watch_parties
            WHERE id = $1
            "#,
        )
        .bind(party_id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(map_db_err)?;

        let members = sqlx::query_as::<_, PartyMemberRow>(
            r#"
            SELECT id, display_name, avatar_url, avatar_color
            FROM watch_party_members
            WHERE party_id = $1 AND status = 'active'
            ORDER BY joined_at ASC
            "#,
        )
        .bind(party_id)
        .fetch_all(&mut *conn)
        .await
        .map_err(map_db_err)?;

        Ok(PartySnapshot {
            party: party.map(Into::into),
            members: members.into_iter().map(Into::into).collect(),
            member_id,
            server_time_ms: Utc::now().timestamp_millis(),
            error: None,
            ok: Some(true),
        })
    }
}

#[async_trait]
impl PartyRepository for PgPartyRepository {
    async fn expire_idle_members(
        &self,
        scope: PartyScope<'_>,
    ) -> Result<Vec<ExpiredSeats>, DomainError> {
        lifecycle::expire_idle_members(&self.pool, scope)
            .await
            .map_err(map_db_err)
    }

    async fn chat_device(
        &self,
        party: Uuid,
        user: Uuid,
        device: &str,
    ) -> Result<String, DomainError> {
        sqlx::query_scalar(
            "SELECT m.device_id FROM watch_party_members m
             JOIN watch_parties p ON p.id=m.party_id
             WHERE m.party_id=$1 AND m.user_id=$2 AND m.status='active' AND p.status='active'
               AND m.last_seen_at > NOW() - make_interval(secs => $4::int)
               AND (m.device_id=$3 OR m.id IN (
                   SELECT member_id FROM watch_party_companions WHERE user_id=$2 AND device_id=$3
               ))
             ORDER BY (m.device_id=$3) DESC LIMIT 1",
        )
        .bind(party)
        .bind(user)
        .bind(device)
        .bind(PARTY_HEARTBEAT_GRACE_SECS)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?
        .ok_or_else(|| DomainError::Forbidden("not a participant".into()))
    }

    async fn owns_device(
        &self,
        party: Uuid,
        user: Uuid,
        device: &str,
    ) -> Result<bool, DomainError> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM watch_party_members WHERE party_id=$1 AND user_id=$2 AND device_id=$3)")
            .bind(party).bind(user).bind(device).fetch_one(&self.pool).await.map_err(map_db_err)
    }

    async fn socket_permissions(
        &self,
        party: Uuid,
        user: Uuid,
        member: Uuid,
    ) -> Result<Option<SocketPermissions>, DomainError> {
        sqlx::query_as::<_, (bool, bool, String)>(
            "SELECT m.is_host, p.host_only, m.display_name FROM watch_party_members m
             JOIN watch_parties p ON p.id=m.party_id
             WHERE m.party_id=$1 AND m.user_id=$2 AND m.id=$3 AND m.status='active' AND p.status='active'
               AND m.last_seen_at > NOW() - make_interval(secs => $4::int)"
        )
        .bind(party)
        .bind(user)
        .bind(member)
        .bind(PARTY_HEARTBEAT_GRACE_SECS)
        .fetch_optional(&self.pool)
        .await
        .map(|row| row.map(|(is_host, host_only, display_name)| SocketPermissions {
            is_host,
            host_only,
            display_name,
        }))
        .map_err(map_db_err)
    }

    async fn create_party(
        &self,
        code: &str,
        host_user_id: Uuid,
        identity: &PartyIdentity,
        media_json: &str,
        playback_json: Option<&str>,
        max_members: i32,
    ) -> Result<PartySnapshot, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let party_id = sqlx::query_scalar::<_, Uuid>(
            r#"
            INSERT INTO watch_parties (code, host_user_id, max_members, media_json, playback_json)
            VALUES ($1, $2, $3, $4::jsonb, $5::jsonb)
            RETURNING id
            "#,
        )
        .bind(code)
        .bind(host_user_id)
        .bind(max_members)
        .bind(media_json)
        .bind(playback_json)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let member_id = sqlx::query_scalar::<_, Uuid>(
            r#"
            INSERT INTO watch_party_members (
                party_id, user_id, device_id, profile_index,
                display_name, avatar_url, avatar_color, is_host
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, TRUE)
            RETURNING id
            "#,
        )
        .bind(party_id)
        .bind(host_user_id)
        .bind(&identity.device_id)
        .bind(identity.profile_index)
        .bind(&identity.display_name)
        .bind(&identity.avatar_url)
        .bind(&identity.avatar_color)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_db_err)?;

        sqlx::query("UPDATE watch_parties SET host_member_id = $2 WHERE id = $1")
            .bind(party_id)
            .bind(member_id)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;

        tx.commit().await.map_err(map_db_err)?;
        self.load_snapshot(party_id, Some(member_id)).await
    }

    async fn join_party(
        &self,
        code: &str,
        user_id: Uuid,
        identity: &PartyIdentity,
    ) -> Result<PartySnapshot, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let party = sqlx::query_as::<_, PartyRoomRow>(
            r#"
            SELECT id, code, host_user_id, host_member_id, host_only, max_members,
                   media_json::text AS media_json, playback_json::text AS playback_json,
                   status, created_at, updated_at
            FROM watch_parties
            WHERE code = $1
            FOR UPDATE
            "#,
        )
        .bind(code)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let Some(party) = party else {
            return Ok(Self::err_snapshot("party_not_found"));
        };
        if party.status != "active" {
            return Ok(Self::err_snapshot("party_ended"));
        }

        let existing = sqlx::query_as::<_, (Uuid, String, Option<Uuid>)>(
            "SELECT id, status, user_id FROM watch_party_members WHERE party_id = $1 AND device_id = $2",
        )
        .bind(party.id)
        .bind(&identity.device_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?;

        if let Some((_, status, owner)) = &existing {
            if *owner != Some(user_id) {
                return Ok(Self::err_snapshot("not_member"));
            }
            if status == "removed" {
                return Ok(Self::err_snapshot("removed"));
            }
        }
        // A returning device also needs a free seat unless it is still within its grace period.
        if !matches!(&existing, Some((_, status, _)) if status == "active") {
            let count = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM watch_party_members WHERE party_id = $1 AND status = 'active'",
            )
            .bind(party.id)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_db_err)?;
            if count >= party.max_members as i64 {
                return Ok(Self::err_snapshot("party_full"));
            }
        }
        let member_id = if let Some((mid, _, _)) = existing {
            sqlx::query(
                r#"
                UPDATE watch_party_members
                SET status = 'active', user_id = $2, profile_index = $3,
                    display_name = $4, avatar_url = $5, avatar_color = $6,
                    joined_at = CASE WHEN status = 'active' THEN joined_at ELSE NOW() END,
                    last_seen_at = NOW(), left_at = NULL
                WHERE id = $1
                "#,
            )
            .bind(mid)
            .bind(user_id)
            .bind(identity.profile_index)
            .bind(&identity.display_name)
            .bind(&identity.avatar_url)
            .bind(&identity.avatar_color)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
            mid
        } else {
            sqlx::query_scalar::<_, Uuid>(
                r#"
                INSERT INTO watch_party_members (
                    party_id, user_id, device_id, profile_index,
                    display_name, avatar_url, avatar_color, is_host
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, FALSE)
                RETURNING id
                "#,
            )
            .bind(party.id)
            .bind(user_id)
            .bind(&identity.device_id)
            .bind(identity.profile_index)
            .bind(&identity.display_name)
            .bind(&identity.avatar_url)
            .bind(&identity.avatar_color)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_db_err)?
        };

        tx.commit().await.map_err(map_db_err)?;
        self.load_snapshot(party.id, Some(member_id)).await
    }

    async fn link_profile(
        &self,
        user_id: Uuid,
        device_id: &str,
        profile_index: i32,
        member_id: Option<Uuid>,
    ) -> Result<PartySnapshot, DomainError> {
        let target = if let Some(mid) = member_id {
            sqlx::query_as::<_, (Uuid, Uuid)>(
                r#"
                UPDATE watch_party_members
                SET profile_index = $3, user_id = $2, last_seen_at = NOW()
                WHERE id = $1 AND user_id = $2 AND profile_index = $3 AND status = 'active'
                  AND last_seen_at > NOW() - make_interval(secs => $4::int)
                  AND party_id IN (SELECT id FROM watch_parties WHERE status='active')
                RETURNING party_id, id
                "#,
            )
            .bind(mid)
            .bind(user_id)
            .bind(profile_index)
            .bind(PARTY_HEARTBEAT_GRACE_SECS)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_db_err)?
        } else {
            sqlx::query_as::<_, (Uuid, Uuid)>(
                r#"
                UPDATE watch_party_members
                SET profile_index = $3, user_id = $2, last_seen_at = NOW()
                WHERE id = (
                    SELECT m.id
                    FROM watch_party_members m
                    JOIN watch_parties p ON p.id = m.party_id
                    WHERE m.user_id = $2 AND m.profile_index = $3 AND m.status = 'active' AND p.status = 'active'
                      AND m.last_seen_at > NOW() - make_interval(secs => $4::int)
                    ORDER BY (m.device_id = $1) DESC, m.joined_at DESC
                    LIMIT 1
                )
                RETURNING party_id, id
                "#,
            )
            .bind(device_id)
            .bind(user_id)
            .bind(profile_index)
            .bind(PARTY_HEARTBEAT_GRACE_SECS)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_db_err)?
        };

        match target {
            Some((pid, mid)) => {
                sqlx::query(
                    "INSERT INTO watch_party_companions (user_id, device_id, member_id) VALUES ($1,$2,$3)
                     ON CONFLICT (user_id, device_id) DO UPDATE SET member_id=EXCLUDED.member_id"
                ).bind(user_id).bind(device_id).bind(mid).execute(&self.pool).await.map_err(map_db_err)?;
                self.load_snapshot(pid, Some(mid)).await
            }
            None => Ok(Self::err_snapshot("party_not_found")),
        }
    }

    async fn preview_party(&self, code: &str) -> Result<PartyPreview, DomainError> {
        let party = sqlx::query_as::<_, PartyRoomRow>(
            r#"
            SELECT id, code, host_user_id, host_member_id, host_only, max_members,
                   media_json::text AS media_json, playback_json::text AS playback_json,
                   status, created_at, updated_at
            FROM watch_parties
            WHERE code = $1
            "#,
        )
        .bind(code)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        let Some(party) = party else {
            return Ok(PartyPreview {
                media_json: None,
                host: None,
                participants: vec![],
                max_members: 0,
                error: Some("party_not_found".into()),
            });
        };
        if party.status != "active" {
            return Ok(PartyPreview {
                media_json: None,
                host: None,
                participants: vec![],
                max_members: party.max_members,
                error: Some("party_ended".into()),
            });
        }

        let participants = sqlx::query_as::<_, PartyMemberRow>(
            r#"
            SELECT id, display_name, NULL::text AS avatar_url, avatar_color
            FROM watch_party_members
            WHERE party_id = $1 AND status = 'active'
            ORDER BY joined_at, id
            "#,
        )
        .bind(party.id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?
        .into_iter()
        .map(|row| PartyMember::from(row).for_preview())
        .collect::<Vec<_>>();

        let host = party
            .host_member_id
            .and_then(|hid| participants.iter().find(|m| m.id == hid).cloned());

        Ok(PartyPreview {
            media_json: Some(party.media_json),
            host,
            participants,
            max_members: party.max_members,
            error: None,
        })
    }

    async fn heartbeat(
        &self,
        party_id: Uuid,
        device_id: &str,
    ) -> Result<PartySnapshot, DomainError> {
        let member = sqlx::query_as::<_, (Uuid, String)>(
            r#"
            UPDATE watch_party_members
            SET last_seen_at = CASE WHEN status='active' THEN NOW() ELSE last_seen_at END
            WHERE party_id = $1 AND device_id = $2
            RETURNING id, status
            "#,
        )
        .bind(party_id)
        .bind(device_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        let Some((member_id, status)) = member else {
            return Ok(Self::err_snapshot("not_member"));
        };
        if status == "removed" {
            return Ok(Self::err_snapshot("removed"));
        }
        if status != "active" {
            return Ok(Self::err_snapshot("not_member"));
        }

        let snap = self.load_snapshot(party_id, Some(member_id)).await?;
        if snap.party.as_ref().map(|p| p.status.as_str()) != Some("active") {
            return Ok(Self::err_snapshot("party_ended"));
        }
        Ok(snap)
    }

    async fn update_party(
        &self,
        party_id: Uuid,
        user_id: Uuid,
        controller: PartyController<'_>,
        media_json: Option<&str>,
        playback_json: Option<&str>,
    ) -> Result<PartySnapshot, DomainError> {
        // Lock the room before its member, just like join/leave. Check permissions,
        // assign a revision and read back this command's snapshot under those locks.
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;
        let party = sqlx::query_as::<_, (bool, String, Option<String>, bool)>(
            "SELECT host_only, status, playback_json->>'seq',
                    COALESCE(playback_json->>'waiting','false') = 'true'
                    OR COALESCE($2::jsonb->>'waiting','false') = 'true'
             FROM watch_parties WHERE id = $1 FOR UPDATE",
        )
        .bind(party_id)
        .bind(playback_json)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let Some((host_only, status, previous, waiting)) = party else {
            return Ok(Self::err_snapshot("party_not_found"));
        };
        if status != "active" {
            return Ok(Self::err_snapshot("party_ended"));
        }
        let (device, seat) = match controller {
            PartyController::Device(device) => (Some(device), None),
            PartyController::Member(member) => (None, Some(member)),
        };
        let member = sqlx::query_as::<_, (Uuid, bool)>(
            "SELECT id, is_host FROM watch_party_members
             WHERE party_id = $1 AND user_id = $2 AND (device_id = $3 OR id = $4)
               AND status = 'active' AND last_seen_at > NOW() - make_interval(secs => $5::int)
             FOR UPDATE",
        )
        .bind(party_id)
        .bind(user_id)
        .bind(device)
        .bind(seat)
        .bind(PARTY_HEARTBEAT_GRACE_SECS)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?;
        let Some((member_id, is_host)) = member else {
            return Ok(Self::err_snapshot("not_member"));
        };
        // A participant's late play or seek cannot release a host's wait.
        if !is_host && (host_only || waiting || media_json.is_some()) {
            return Ok(Self::err_snapshot("not_host"));
        }

        // Legacy rooms may lack a sequence. Client-proposed sequence and sender
        // never determine the order of accepted writes.
        let seq = previous
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|n| (0..i64::MAX - 1).contains(n))
            .unwrap_or(0)
            + 1;
        let result = sqlx::query(
            r#"
            UPDATE watch_parties
            SET media_json = COALESCE($2::jsonb, media_json),
                playback_json = CASE
                    WHEN $3::jsonb IS NOT NULL THEN
                        $3::jsonb || jsonb_build_object('seq', $4::bigint, 'member_id', $5::uuid)
                    WHEN $2::jsonb IS NOT NULL AND $2::jsonb <> media_json THEN NULL
                    ELSE playback_json END,
                updated_at = NOW()
            WHERE id = $1
              AND ($2::jsonb IS NOT NULL OR playback_json->>'media_key' IS NULL
                   OR $3::jsonb->>'media_key' = playback_json->>'media_key')
            "#,
        )
        .bind(party_id)
        .bind(media_json)
        .bind(playback_json)
        .bind(seq)
        .bind(member_id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let mut snapshot = Self::load_snapshot_in(&mut tx, party_id, Some(member_id)).await?;
        // An old episode's late command receives the current room, without a new event.
        snapshot.ok = Some(result.rows_affected() == 1);
        tx.commit().await.map_err(map_db_err)?;
        Ok(snapshot)
    }

    async fn leave_party(
        &self,
        party_id: Uuid,
        device_id: &str,
    ) -> Result<PartySnapshot, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;
        let host = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT host_member_id FROM watch_parties WHERE id=$1 AND status='active' FOR UPDATE",
        )
        .bind(party_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?
        .flatten();
        let leaving = sqlx::query_scalar::<_, Uuid>(
            "UPDATE watch_party_members SET status='left', is_host=false, left_at=NOW()
             WHERE party_id=$1 AND device_id=$2 AND status='active' RETURNING id",
        )
        .bind(party_id)
        .bind(device_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?;
        let Some(member_id) = leaving else {
            return Ok(Self::err_snapshot("not_member"));
        };
        if host == Some(member_id) {
            lifecycle::transfer_host(&mut tx, party_id, None)
                .await
                .map_err(map_db_err)?;
        }
        tx.commit().await.map_err(map_db_err)?;
        self.load_snapshot(party_id, Some(member_id)).await
    }

    async fn end_party(
        &self,
        party_id: Uuid,
        device_id: &str,
    ) -> Result<PartySnapshot, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;
        let member = lifecycle::lock_for_host_action(&mut tx, party_id, device_id)
            .await
            .map_err(map_db_err)?;
        let Some((member_id, is_host)) = member else {
            return Ok(Self::err_snapshot("not_member"));
        };
        if !is_host {
            return Ok(Self::err_snapshot("not_host"));
        }

        sqlx::query(
            "UPDATE watch_parties SET status = 'ended', ended_at = NOW(), updated_at = NOW() WHERE id = $1",
        )
        .bind(party_id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;
        tx.commit().await.map_err(map_db_err)?;

        Ok(PartySnapshot {
            party: None,
            members: vec![],
            member_id: Some(member_id),
            server_time_ms: Utc::now().timestamp_millis(),
            error: None,
            ok: Some(true),
        })
    }

    async fn set_host_only(
        &self,
        party_id: Uuid,
        device_id: &str,
        host_only: bool,
    ) -> Result<PartySnapshot, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;
        let member = lifecycle::lock_for_host_action(&mut tx, party_id, device_id)
            .await
            .map_err(map_db_err)?;
        let Some((member_id, is_host)) = member else {
            return Ok(Self::err_snapshot("not_member"));
        };
        if !is_host {
            return Ok(Self::err_snapshot("not_host"));
        }

        sqlx::query("UPDATE watch_parties SET host_only = $2, updated_at = NOW() WHERE id = $1")
            .bind(party_id)
            .bind(host_only)
            .execute(&mut *tx)
            .await
            .map_err(map_db_err)?;
        tx.commit().await.map_err(map_db_err)?;

        self.load_snapshot(party_id, Some(member_id)).await
    }

    async fn transfer_host(
        &self,
        party_id: Uuid,
        device_id: &str,
        target_member_id: Uuid,
    ) -> Result<PartySnapshot, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;
        let host = lifecycle::lock_for_host_action(&mut tx, party_id, device_id)
            .await
            .map_err(map_db_err)?;
        let Some((caller, is_host)) = host else {
            return Ok(Self::err_snapshot("not_member"));
        };
        if !is_host {
            return Ok(Self::err_snapshot("not_host"));
        }
        if caller == target_member_id
            || lifecycle::transfer_host(&mut tx, party_id, Some(target_member_id))
                .await
                .map_err(map_db_err)?
                .is_none()
        {
            return Ok(Self::err_snapshot("target_not_found"));
        }
        let snapshot = Self::load_snapshot_in(&mut tx, party_id, Some(caller)).await?;
        tx.commit().await.map_err(map_db_err)?;
        Ok(snapshot)
    }

    async fn remove_member(
        &self,
        party_id: Uuid,
        device_id: &str,
        target_member_id: Uuid,
    ) -> Result<PartySnapshot, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;
        let host = lifecycle::lock_for_host_action(&mut tx, party_id, device_id)
            .await
            .map_err(map_db_err)?;
        let Some((host_member_id, is_host)) = host else {
            return Ok(Self::err_snapshot("not_member"));
        };
        if !is_host {
            return Ok(Self::err_snapshot("not_host"));
        }
        if target_member_id == host_member_id {
            return Ok(Self::err_snapshot("invalid_target"));
        }

        let removed = sqlx::query(
            "UPDATE watch_party_members SET status = 'removed', left_at = NOW() WHERE party_id = $1 AND id = $2 AND status='active'",
        )
        .bind(party_id)
        .bind(target_member_id)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;
        if removed.rows_affected() == 0 {
            return Ok(Self::err_snapshot("invalid_target"));
        }
        tx.commit().await.map_err(map_db_err)?;

        self.load_snapshot(party_id, Some(host_member_id)).await
    }

    async fn send_message(
        &self,
        party_id: Uuid,
        device_id: &str,
        body: &str,
        client_id: Option<&str>,
        sent_at_ms: i64,
    ) -> Result<PartyChatSendResult, DomainError> {
        let member = sqlx::query_as::<_, PartyMemberRow>(
            r#"
            SELECT id, display_name, avatar_url, avatar_color
            FROM watch_party_members
            WHERE party_id = $1 AND device_id = $2 AND status = 'active'
            "#,
        )
        .bind(party_id)
        .bind(device_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        let Some(member) = member else {
            return Ok(PartyChatSendResult {
                message: None,
                error: Some("not_member".into()),
            });
        };

        let id = sqlx::query_scalar::<_, i64>(
            r#"
            INSERT INTO watch_party_messages (
                party_id, member_id, display_name, avatar_url, avatar_color,
                body, client_id, sent_at_ms
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            ON CONFLICT (party_id, member_id, client_id) DO UPDATE
                SET body = watch_party_messages.body
            RETURNING id
            "#,
        )
        .bind(party_id)
        .bind(member.id)
        .bind(&member.display_name)
        .bind(&member.avatar_url)
        .bind(&member.avatar_color)
        .bind(body)
        .bind(client_id)
        .bind(sent_at_ms)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(PartyChatSendResult {
            message: Some(PartyChatMessage {
                id,
                member_id: member.id,
                name: member.display_name,
                avatar_url: member.avatar_url,
                avatar_color: member.avatar_color,
                body: body.to_string(),
                client_id: client_id.map(ToString::to_string),
                sent_at: sent_at_ms,
                mine: true,
            }),
            error: None,
        })
    }

    async fn list_messages(
        &self,
        party_id: Uuid,
        device_id: &str,
        after_id: Option<i64>,
        limit: i64,
    ) -> Result<PartyChatHistory, DomainError> {
        let member_id = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM watch_party_members WHERE party_id = $1 AND device_id = $2 AND status = 'active'",
        )
        .bind(party_id)
        .bind(device_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        let Some(member_id) = member_id else {
            return Ok(PartyChatHistory {
                messages: vec![],
                error: Some("not_member".into()),
            });
        };

        #[derive(FromRow)]
        struct MsgRow {
            id: i64,
            member_id: Uuid,
            display_name: String,
            avatar_url: Option<String>,
            avatar_color: Option<String>,
            body: String,
            client_id: Option<String>,
            sent_at_ms: i64,
        }

        let rows = sqlx::query_as::<_, MsgRow>(
            r#"
            SELECT id, member_id, display_name, avatar_url, avatar_color,
                   body, client_id, sent_at_ms
            FROM watch_party_messages
            WHERE party_id = $1 AND ($2::bigint IS NULL OR id > $2)
            ORDER BY id ASC
            LIMIT $3
            "#,
        )
        .bind(party_id)
        .bind(after_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(PartyChatHistory {
            messages: rows
                .into_iter()
                .map(|r| PartyChatMessage {
                    id: r.id,
                    member_id: r.member_id,
                    name: r.display_name,
                    avatar_url: r.avatar_url,
                    avatar_color: r.avatar_color,
                    body: r.body,
                    client_id: r.client_id,
                    sent_at: r.sent_at_ms,
                    mine: r.member_id == member_id,
                })
                .collect(),
            error: None,
        })
    }
}

fn map_db_err(err: sqlx::Error) -> DomainError {
    tracing::error!(error = %err, "watch party database query failed");
    DomainError::Internal("database error".into())
}
