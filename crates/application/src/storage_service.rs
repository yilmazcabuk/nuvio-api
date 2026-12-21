use std::sync::Arc;

use nuvio_domain::profile::ProfileIndex;
use nuvio_domain::storage::{
    image_extension_for_mime, ObjectKey, StorageBucket, StoredObject, MAX_AVATAR_BYTES,
};
use nuvio_domain::DomainError;
use uuid::Uuid;

use crate::ports::{ObjectStorage, ProfileRepository};

#[derive(Debug, Clone)]
pub struct UploadedAsset {
    pub url: String,
    pub etag: String,
}

#[derive(Clone)]
pub struct StorageService {
    storage: Arc<dyn ObjectStorage>,
    profiles: Arc<dyn ProfileRepository>,
    public_url: String,
}

impl StorageService {
    pub fn new(
        storage: Arc<dyn ObjectStorage>,
        profiles: Arc<dyn ProfileRepository>,
        public_url: String,
    ) -> Self {
        Self {
            storage,
            profiles,
            public_url: public_url.trim_end_matches('/').to_string(),
        }
    }

    pub async fn upload_profile_avatar(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        bytes: Vec<u8>,
        content_type: &str,
    ) -> Result<UploadedAsset, DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        if bytes.is_empty() {
            return Err(DomainError::Validation("avatar payload is empty".into()));
        }
        if bytes.len() > MAX_AVATAR_BYTES {
            return Err(DomainError::Validation(format!(
                "avatar exceeds maximum size of {MAX_AVATAR_BYTES} bytes"
            )));
        }

        let ext = image_extension_for_mime(content_type)?;
        let key = ObjectKey::parse(&format!("users/{user_id}/profile-{}.{ext}", idx.value()))?;

        let etag = self
            .storage
            .put_object(StorageBucket::Avatars, &key, bytes, content_type)
            .await?;

        let url = format!("{}/v1/storage/avatars/{}", self.public_url, key.as_str());
        let updated = self
            .profiles
            .set_profile_avatar_url(user_id, idx.value(), &url)
            .await?;
        if !updated {
            let _ = self
                .storage
                .delete_object(StorageBucket::Avatars, &key)
                .await;
            return Err(DomainError::NotFound("profile not found".into()));
        }

        Ok(UploadedAsset { url, etag })
    }

    pub async fn get_public_object(
        &self,
        bucket: &str,
        key: &str,
    ) -> Result<StoredObject, DomainError> {
        let bucket = StorageBucket::parse(bucket)?;
        let key = ObjectKey::parse(key)?;
        self.storage
            .get_object(bucket, &key)
            .await?
            .ok_or_else(|| DomainError::NotFound("object not found".into()))
    }
}
