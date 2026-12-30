use std::collections::HashMap;
use std::sync::Arc;

use chrono::Utc;
use nuvio_domain::party::{
    ChatMessageBody, PartyChatHistory, PartyChatSendResult, PartyCode, PartyEvent, PartyIdentity,
    PartyPreview, PartyReaction, PartyRealtimeEvent, PartySnapshot, SocketPermissions,
    DEFAULT_MAX_PARTY_MEMBERS, MAX_CHAT_HISTORY_LIMIT,
};
use nuvio_domain::profile::ProfileIndex;
use nuvio_domain::DomainError;
use uuid::Uuid;

use crate::ports::{
    PartyController, PartyHub, PartyRepository, PartyScope, Subscription, TokenService,
};

#[derive(Clone)]
pub struct PartyService {
    repo: Arc<dyn PartyRepository>,
    hub: Arc<dyn PartyHub>,
    tokens: Arc<dyn TokenService>,
}

impl PartyService {
    pub fn new(
        repo: Arc<dyn PartyRepository>,
        hub: Arc<dyn PartyHub>,
        tokens: Arc<dyn TokenService>,
    ) -> Self {
        Self { repo, hub, tokens }
    }

    async fn authorize_device<'a>(
        &self,
        party_id: Uuid,
        user_id: Uuid,
        device_id: &'a str,
    ) -> Result<&'a str, DomainError> {
        let device_id = device_id.trim();
        if !self.repo.owns_device(party_id, user_id, device_id).await? {
            return Err(DomainError::Forbidden("not a party device".into()));
        }
        self.reconcile(PartyScope::Room(party_id)).await?;
        Ok(device_id)
    }

    pub async fn expire_idle_members(&self) -> Result<(), DomainError> {
        self.reconcile(PartyScope::Maintenance).await
    }

    async fn reconcile(&self, scope: PartyScope<'_>) -> Result<(), DomainError> {
        for expired in self.repo.expire_idle_members(scope).await? {
            let party_id = expired.party_id;
            for member_id in expired.members {
                self.hub.untrack_presence(party_id, member_id, None);
                if expired.host_member_id.is_some() {
                    self.publish(
                        party_id,
                        None,
                        PartyEvent::MemberLeft {
                            member_id,
                            host_member_id: expired.host_member_id,
                        },
                    );
                }
            }
            if expired.host_member_id.is_none() {
                self.publish(party_id, None, PartyEvent::Ended { party_id });
            }
        }
        Ok(())
    }

    pub async fn socket_permissions(
        &self,
        party: Uuid,
        user: Uuid,
        member: Uuid,
    ) -> Result<SocketPermissions, DomainError> {
        self.repo
            .socket_permissions(party, user, member)
            .await?
            .ok_or_else(|| DomainError::Forbidden("inactive party member".into()))
    }

    pub fn subscribe(&self, party_id: Uuid) -> Subscription<PartyRealtimeEvent> {
        self.hub.subscribe(party_id)
    }

    pub fn presence(&self, party_id: Uuid) -> HashMap<Uuid, String> {
        self.hub.presence(party_id)
    }

    pub async fn track_presence(
        &self,
        party: Uuid,
        user: Uuid,
        member: Uuid,
        connection: u64,
        state_json: String,
    ) -> Result<(), DomainError> {
        self.socket_permissions(party, user, member).await?;
        self.hub
            .track_presence(party, member, connection, state_json);
        Ok(())
    }

    pub fn untrack_presence(&self, party: Uuid, member: Uuid, connection: u64) {
        self.hub.untrack_presence(party, member, Some(connection));
    }

    pub async fn react(
        &self,
        party: Uuid,
        user: Uuid,
        member: Uuid,
        reaction: PartyReaction,
    ) -> Result<(), DomainError> {
        self.socket_permissions(party, user, member).await?;
        self.publish(
            party,
            Some(member),
            PartyEvent::Reaction {
                member_id: member,
                reaction,
            },
        );
        Ok(())
    }

    pub async fn broadcast(
        &self,
        party: Uuid,
        user: Uuid,
        member: Uuid,
        event: String,
        payload_json: String,
    ) -> Result<(), DomainError> {
        let permissions = self.socket_permissions(party, user, member).await?;
        if !permissions.can_broadcast(&event) {
            return Ok(());
        }
        if event == "state" {
            // Socket commands must participate in exactly the same ordering as HTTP commands.
            self.update_and_publish(
                party,
                user,
                PartyController::Member(member),
                None,
                Some(&payload_json),
            )
            .await?;
        } else {
            self.publish(
                party,
                Some(member),
                PartyEvent::Broadcast {
                    event,
                    payload_json,
                },
            );
        }
        Ok(())
    }

    fn publish(&self, party_id: Uuid, sender_member_id: Option<Uuid>, payload: PartyEvent) {
        self.hub.publish(
            party_id,
            PartyRealtimeEvent {
                sender_member_id,
                payload,
            },
        );
    }

    pub fn enabled(&self) -> bool {
        true
    }

    pub fn server_clock_ms(&self) -> i64 {
        Utc::now().timestamp_millis()
    }

    pub async fn create(
        &self,
        host_user_id: Uuid,
        identity: PartyIdentity,
        media_json: &str,
        playback_json: Option<&str>,
    ) -> Result<PartySnapshot, DomainError> {
        let identity = identity.validate()?;
        // Reuse the human-friendly alphabet from token service and strip the hyphen for a 6-char room code.
        let raw_code = self.tokens.generate_tv_login_code().replace('-', "");
        let code = raw_code.chars().take(6).collect::<String>();

        self.repo
            .create_party(
                &code,
                host_user_id,
                &identity,
                media_json,
                playback_json,
                DEFAULT_MAX_PARTY_MEMBERS,
            )
            .await
    }

    pub async fn join(
        &self,
        code: &str,
        user_id: Uuid,
        identity: PartyIdentity,
    ) -> Result<PartySnapshot, DomainError> {
        let code = PartyCode::parse(code)?;
        let identity = identity.validate()?;
        self.reconcile(PartyScope::Code(code.as_str())).await?;
        let snapshot = self
            .repo
            .join_party(code.as_str(), user_id, &identity)
            .await?;

        if let (Some(party), Some(member_id)) = (&snapshot.party, snapshot.member_id) {
            if let Some(member) = snapshot.members.iter().find(|m| m.id == member_id) {
                self.publish(
                    party.id,
                    Some(member_id),
                    PartyEvent::MemberJoined {
                        member_id,
                        display_name: member.display_name.clone(),
                    },
                );
            }
        }

        Ok(snapshot)
    }

    pub async fn link_profile(
        &self,
        user_id: Uuid,
        device_id: &str,
        profile_index: i32,
        member_id: Option<Uuid>,
    ) -> Result<PartySnapshot, DomainError> {
        ProfileIndex::parse(profile_index)?;
        self.repo
            .link_profile(user_id, device_id.trim(), profile_index, member_id)
            .await
    }

    pub async fn preview(&self, code: &str) -> Result<PartyPreview, DomainError> {
        let code = PartyCode::parse(code)?;
        self.reconcile(PartyScope::Code(code.as_str())).await?;
        self.repo.preview_party(code.as_str()).await
    }

    pub async fn heartbeat(
        &self,
        party_id: Uuid,
        user_id: Uuid,
        device_id: &str,
    ) -> Result<PartySnapshot, DomainError> {
        let device_id = self.authorize_device(party_id, user_id, device_id).await?;
        self.repo.heartbeat(party_id, device_id).await
    }

    pub async fn update(
        &self,
        party_id: Uuid,
        user_id: Uuid,
        device_id: &str,
        media_json: Option<&str>,
        playback_json: Option<&str>,
    ) -> Result<PartySnapshot, DomainError> {
        let device_id = self.authorize_device(party_id, user_id, device_id).await?;
        self.update_and_publish(
            party_id,
            user_id,
            PartyController::Device(device_id),
            media_json,
            playback_json,
        )
        .await
    }

    async fn update_and_publish(
        &self,
        party_id: Uuid,
        user_id: Uuid,
        controller: PartyController<'_>,
        media_json: Option<&str>,
        playback_json: Option<&str>,
    ) -> Result<PartySnapshot, DomainError> {
        let snapshot = self
            .repo
            .update_party(party_id, user_id, controller, media_json, playback_json)
            .await?;

        if snapshot.error.is_some() || snapshot.ok == Some(false) {
            return Ok(snapshot);
        }
        if let Some(room) = &snapshot.party {
            // HTTP callers receive the committed state in the response. Socket writers
            // also need the broadcast so that they learn the assigned sequence.
            let exclude = match controller {
                PartyController::Device(_) => snapshot.member_id,
                PartyController::Member(_) => None,
            };
            if media_json.is_some() {
                self.publish(
                    party_id,
                    exclude,
                    PartyEvent::Media {
                        media_json: room.media_json.clone(),
                        playback_json: room.playback_json.clone(),
                    },
                );
            }
            if let (Some(_), Some(playback)) = (playback_json, &room.playback_json) {
                self.publish(
                    party_id,
                    exclude,
                    PartyEvent::Broadcast {
                        event: "state".into(),
                        payload_json: playback.clone(),
                    },
                );
            }
        }

        Ok(snapshot)
    }

    pub async fn leave(
        &self,
        party_id: Uuid,
        user_id: Uuid,
        device_id: &str,
    ) -> Result<PartySnapshot, DomainError> {
        let device_id = self.authorize_device(party_id, user_id, device_id).await?;
        let snapshot = self.repo.leave_party(party_id, device_id).await?;
        if let Some(member_id) = snapshot.member_id {
            self.publish(
                party_id,
                Some(member_id),
                PartyEvent::MemberLeft {
                    member_id,
                    host_member_id: snapshot.party.as_ref().and_then(|p| p.host_member_id),
                },
            );
        }
        Ok(snapshot)
    }

    pub async fn end(
        &self,
        party_id: Uuid,
        user_id: Uuid,
        device_id: &str,
    ) -> Result<PartySnapshot, DomainError> {
        let device_id = self.authorize_device(party_id, user_id, device_id).await?;
        let snapshot = self.repo.end_party(party_id, device_id).await?;
        if snapshot.error.is_none() {
            self.publish(party_id, snapshot.member_id, PartyEvent::Ended { party_id });
        }
        Ok(snapshot)
    }

    pub async fn set_host_only(
        &self,
        party_id: Uuid,
        user_id: Uuid,
        device_id: &str,
        host_only: bool,
    ) -> Result<PartySnapshot, DomainError> {
        let device_id = self.authorize_device(party_id, user_id, device_id).await?;
        let snapshot = self
            .repo
            .set_host_only(party_id, device_id, host_only)
            .await?;
        if snapshot.error.is_none() {
            self.publish(
                party_id,
                snapshot.member_id,
                PartyEvent::Control {
                    host_only,
                    host_member_id: snapshot.party.as_ref().and_then(|p| p.host_member_id),
                },
            );
        }
        Ok(snapshot)
    }

    pub async fn transfer_host(
        &self,
        party_id: Uuid,
        user_id: Uuid,
        device_id: &str,
        target_member_id: Uuid,
    ) -> Result<PartySnapshot, DomainError> {
        let device_id = self.authorize_device(party_id, user_id, device_id).await?;
        let snapshot = self
            .repo
            .transfer_host(party_id, device_id, target_member_id)
            .await?;
        if let Some(room) = &snapshot.party {
            self.publish(
                party_id,
                snapshot.member_id,
                PartyEvent::Control {
                    host_only: room.host_only,
                    host_member_id: room.host_member_id,
                },
            );
        }
        Ok(snapshot)
    }

    pub async fn remove_member(
        &self,
        party_id: Uuid,
        user_id: Uuid,
        device_id: &str,
        target_member_id: Uuid,
    ) -> Result<PartySnapshot, DomainError> {
        let device_id = self.authorize_device(party_id, user_id, device_id).await?;
        let snapshot = self
            .repo
            .remove_member(party_id, device_id, target_member_id)
            .await?;
        if snapshot.error.is_none() {
            self.publish(
                party_id,
                snapshot.member_id,
                PartyEvent::MemberRemoved {
                    member_id: target_member_id,
                },
            );
        }
        Ok(snapshot)
    }

    pub async fn send_message(
        &self,
        party_id: Uuid,
        user_id: Uuid,
        device_id: &str,
        raw_body: &str,
        client_id: Option<&str>,
    ) -> Result<PartyChatSendResult, DomainError> {
        let device_id = self
            .repo
            .chat_device(party_id, user_id, device_id.trim())
            .await?;
        let body = ChatMessageBody::parse(raw_body)?;
        let sent_at_ms = self.server_clock_ms();
        let result = self
            .repo
            .send_message(
                party_id,
                &device_id,
                body.as_str(),
                client_id.map(str::trim).filter(|s| !s.is_empty()),
                sent_at_ms,
            )
            .await?;

        if let Some(ref msg) = result.message {
            let mut broadcast = msg.clone();
            broadcast.mine = false;
            self.publish(party_id, Some(msg.member_id), PartyEvent::Chat(broadcast));
        }

        Ok(result)
    }

    pub async fn list_messages(
        &self,
        party_id: Uuid,
        user_id: Uuid,
        device_id: &str,
        after_id: Option<i64>,
    ) -> Result<PartyChatHistory, DomainError> {
        let device_id = self
            .repo
            .chat_device(party_id, user_id, device_id.trim())
            .await?;
        self.repo
            .list_messages(party_id, &device_id, after_id, MAX_CHAT_HISTORY_LIMIT)
            .await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use nuvio_domain::auth::AuthenticatedIdentity;
    use nuvio_domain::party::{PartyChatMessage, PartyMember, PartyRoom};

    use super::*;
    use crate::ports::GeneratedTokenPair;

    #[derive(Default)]
    struct RecordingHub {
        events: Mutex<Vec<(Uuid, PartyRealtimeEvent)>>,
    }

    impl PartyHub for RecordingHub {
        fn subscribe(&self, _: Uuid) -> Subscription<PartyRealtimeEvent> {
            unimplemented!()
        }
        fn presence(&self, _: Uuid) -> HashMap<Uuid, String> {
            unimplemented!()
        }
        fn track_presence(&self, _: Uuid, _: Uuid, _: u64, _: String) {
            unimplemented!()
        }
        fn untrack_presence(&self, _: Uuid, _: Uuid, _: Option<u64>) {
            unimplemented!()
        }
        fn publish(&self, party_id: Uuid, event: PartyRealtimeEvent) {
            self.events.lock().unwrap().push((party_id, event));
        }
    }

    struct StubTokens;
    impl TokenService for StubTokens {
        fn access_token_ttl_secs(&self) -> u64 {
            900
        }
        fn mint_access_token(&self, _: Uuid, _: &str) -> Result<String, DomainError> {
            unimplemented!()
        }
        fn verify_access_token(&self, _: &str) -> Result<AuthenticatedIdentity, DomainError> {
            unimplemented!()
        }
        fn generate_refresh_token(&self) -> GeneratedTokenPair {
            unimplemented!()
        }
        fn hash_opaque_token(&self, _: &str) -> String {
            unimplemented!()
        }
        fn generate_tv_login_code(&self) -> String {
            "WXYZ-9876".into()
        }
        fn generate_device_nonce(&self) -> String {
            unimplemented!()
        }
    }

    struct StubPartyRepo {
        party_id: Uuid,
        member_id: Uuid,
    }

    #[async_trait]
    impl PartyRepository for StubPartyRepo {
        async fn expire_idle_members(
            &self,
            _: PartyScope<'_>,
        ) -> Result<Vec<crate::ports::ExpiredSeats>, DomainError> {
            Ok(vec![])
        }
        async fn chat_device(&self, _: Uuid, _: Uuid, device: &str) -> Result<String, DomainError> {
            match device {
                "companion" | "dev-1" => Ok("dev-1".into()),
                _ => Err(DomainError::Forbidden("not a participant".into())),
            }
        }
        async fn owns_device(
            &self,
            party: Uuid,
            _: Uuid,
            device: &str,
        ) -> Result<bool, DomainError> {
            Ok(party == self.party_id && device == "dev-1")
        }
        async fn socket_permissions(
            &self,
            _: Uuid,
            _: Uuid,
            _: Uuid,
        ) -> Result<Option<SocketPermissions>, DomainError> {
            Ok(Some(SocketPermissions {
                is_host: true,
                host_only: true,
                display_name: "Host".into(),
            }))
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
            Ok(PartySnapshot {
                party: Some(PartyRoom {
                    id: self.party_id,
                    code: code.to_string(),
                    host_user_id,
                    host_member_id: Some(self.member_id),
                    host_only: false,
                    max_members,
                    media_json: media_json.to_string(),
                    playback_json: playback_json.map(ToString::to_string),
                    status: "active".into(),
                    created_at: Utc::now(),
                    updated_at: Utc::now(),
                }),
                members: vec![PartyMember {
                    id: self.member_id,
                    display_name: identity.display_name.clone(),
                    avatar_url: None,
                    avatar_color: None,
                }],
                member_id: Some(self.member_id),
                server_time_ms: Utc::now().timestamp_millis(),
                error: None,
                ok: Some(true),
            })
        }
        async fn join_party(
            &self,
            code: &str,
            user_id: Uuid,
            identity: &PartyIdentity,
        ) -> Result<PartySnapshot, DomainError> {
            self.create_party(code, user_id, identity, "{}", None, 6)
                .await
        }
        async fn link_profile(
            &self,
            _: Uuid,
            _: &str,
            _: i32,
            _: Option<Uuid>,
        ) -> Result<PartySnapshot, DomainError> {
            unimplemented!()
        }
        async fn preview_party(&self, _: &str) -> Result<PartyPreview, DomainError> {
            unimplemented!()
        }
        async fn heartbeat(&self, _: Uuid, _: &str) -> Result<PartySnapshot, DomainError> {
            unimplemented!()
        }
        async fn update_party(
            &self,
            _: Uuid,
            user_id: Uuid,
            controller: PartyController<'_>,
            media: Option<&str>,
            playback: Option<&str>,
        ) -> Result<PartySnapshot, DomainError> {
            match controller {
                PartyController::Member(id) => assert_eq!(id, self.member_id),
                PartyController::Device(id) => assert_eq!(id, "dev-1"),
            }
            Ok(PartySnapshot {
                party: Some(PartyRoom {
                    id: self.party_id,
                    code: "WXYZ98".into(),
                    host_user_id: user_id,
                    host_member_id: Some(self.member_id),
                    host_only: false,
                    max_members: 6,
                    media_json: media.unwrap_or("{}").into(),
                    playback_json: playback.map(|_| r#"{"seq":42}"#.into()),
                    status: "active".into(),
                    created_at: Utc::now(),
                    updated_at: Utc::now(),
                }),
                members: vec![],
                member_id: Some(self.member_id),
                server_time_ms: 0,
                error: None,
                ok: Some(media.is_some() || playback.is_some()),
            })
        }
        async fn leave_party(&self, _: Uuid, _: &str) -> Result<PartySnapshot, DomainError> {
            unimplemented!()
        }
        async fn end_party(&self, _: Uuid, _: &str) -> Result<PartySnapshot, DomainError> {
            Ok(PartySnapshot {
                party: None,
                members: vec![],
                member_id: Some(self.member_id),
                server_time_ms: 0,
                error: None,
                ok: Some(true),
            })
        }
        async fn set_host_only(
            &self,
            _: Uuid,
            _: &str,
            _: bool,
        ) -> Result<PartySnapshot, DomainError> {
            Ok(PartySnapshot {
                party: None,
                members: vec![],
                member_id: Some(self.member_id),
                server_time_ms: 0,
                error: None,
                ok: Some(true),
            })
        }
        async fn transfer_host(
            &self,
            _: Uuid,
            _: &str,
            _: Uuid,
        ) -> Result<PartySnapshot, DomainError> {
            unimplemented!()
        }
        async fn remove_member(
            &self,
            _: Uuid,
            _: &str,
            _: Uuid,
        ) -> Result<PartySnapshot, DomainError> {
            unimplemented!()
        }
        async fn send_message(
            &self,
            _: Uuid,
            device: &str,
            body: &str,
            client_id: Option<&str>,
            sent_at_ms: i64,
        ) -> Result<PartyChatSendResult, DomainError> {
            assert_eq!(device, "dev-1");
            Ok(PartyChatSendResult {
                message: Some(PartyChatMessage {
                    id: 1,
                    member_id: self.member_id,
                    name: "Alice".into(),
                    avatar_url: None,
                    avatar_color: None,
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
            _: Uuid,
            device: &str,
            _: Option<i64>,
            _: i64,
        ) -> Result<PartyChatHistory, DomainError> {
            assert_eq!(device, "dev-1");
            Ok(PartyChatHistory {
                messages: vec![],
                error: None,
            })
        }
    }

    #[tokio::test]
    async fn unauthorized_devices_cannot_mutate_a_room_or_read_chat() {
        let party = Uuid::new_v4();
        let user = Uuid::new_v4();
        let hub = Arc::new(RecordingHub::default());
        let svc = PartyService::new(
            Arc::new(StubPartyRepo {
                party_id: party,
                member_id: Uuid::new_v4(),
            }),
            hub.clone(),
            Arc::new(StubTokens),
        );

        for result in [
            svc.heartbeat(party, user, "companion").await,
            svc.update(party, user, "companion", Some("{}"), None).await,
            svc.leave(party, user, "companion").await,
            svc.end(party, user, "companion").await,
            svc.set_host_only(party, user, "companion", false).await,
            svc.transfer_host(party, user, "companion", Uuid::new_v4())
                .await,
            svc.remove_member(party, user, "companion", Uuid::new_v4())
                .await,
        ] {
            assert!(matches!(result, Err(DomainError::Forbidden(_))));
        }
        assert!(matches!(
            svc.send_message(party, user, "unknown", "hello", None)
                .await,
            Err(DomainError::Forbidden(_))
        ));
        assert!(matches!(
            svc.list_messages(party, user, "unknown", None).await,
            Err(DomainError::Forbidden(_))
        ));
        assert!(hub.events.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn socket_state_echoes_the_committed_revision_to_the_sender_too() {
        let party_id = Uuid::new_v4();
        let member_id = Uuid::new_v4();
        let hub = Arc::new(RecordingHub::default());
        let svc = PartyService::new(
            Arc::new(StubPartyRepo {
                party_id,
                member_id,
            }),
            hub.clone(),
            Arc::new(StubTokens),
        );
        svc.broadcast(
            party_id,
            Uuid::new_v4(),
            member_id,
            "state".into(),
            r#"{"seq":1}"#.into(),
        )
        .await
        .unwrap();
        let events = hub.events.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert!(events[0].1.sender_member_id.is_none());
        assert!(
            matches!(&events[0].1.payload, PartyEvent::Broadcast { event, payload_json }
            if event == "state" && payload_json == r#"{"seq":42}"#)
        );
    }

    #[tokio::test]
    async fn create_update_chat_and_end_publish_realtime_events() {
        let party_id = Uuid::new_v4();
        let member_id = Uuid::new_v4();
        let hub = Arc::new(RecordingHub::default());
        let svc = PartyService::new(
            Arc::new(StubPartyRepo {
                party_id,
                member_id,
            }),
            hub.clone(),
            Arc::new(StubTokens),
        );

        let user_id = Uuid::new_v4();
        let created = svc
            .create(
                user_id,
                PartyIdentity {
                    device_id: "dev-1".into(),
                    display_name: "Alice".into(),
                    avatar_url: None,
                    avatar_color: None,
                    profile_index: Some(1),
                },
                r#"{"type":"movie","meta_id":"tt1","meta_type":"movie"}"#,
                None,
            )
            .await
            .unwrap();
        assert_eq!(created.party.unwrap().code, "WXYZ98");

        svc.update(
            party_id,
            user_id,
            " dev-1 ",
            Some("{}"),
            Some(r#"{"seq":1}"#),
        )
        .await
        .unwrap();
        svc.set_host_only(party_id, user_id, "dev-1", true)
            .await
            .unwrap();
        svc.list_messages(party_id, user_id, " companion ", None)
            .await
            .unwrap();
        svc.send_message(party_id, user_id, " companion ", "hi!", Some("c1"))
            .await
            .unwrap();
        svc.end(party_id, user_id, "dev-1").await.unwrap();

        let events = hub.events.lock().unwrap();
        assert!(events
            .iter()
            .all(|(room, e)| *room == party_id && e.sender_member_id == Some(member_id)));
        let payloads: Vec<_> = events.iter().map(|(_, e)| &e.payload).collect();
        assert!(matches!(payloads.as_slice(), [
            PartyEvent::Media { playback_json: Some(media_state), .. },
            PartyEvent::Broadcast { event, payload_json },
            PartyEvent::Control { host_only: true, .. },
            PartyEvent::Chat(message),
            PartyEvent::Ended { .. },
        ] if event == "state" && payload_json == r#"{"seq":42}"# && media_state == payload_json
            && !message.mine && message.body == "hi!"));
    }
}
