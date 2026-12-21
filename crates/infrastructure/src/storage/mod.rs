use std::path::PathBuf;

use async_trait::async_trait;
use nuvio_application::ports::ObjectStorage;
use nuvio_domain::storage::{ObjectKey, StorageBucket, StoredObject};
use nuvio_domain::DomainError;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone)]
pub struct LocalFsStorage {
    root: PathBuf,
}

impl LocalFsStorage {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn resolve_path(&self, bucket: StorageBucket, key: &ObjectKey) -> PathBuf {
        let mut path = self.root.join(bucket.as_str());
        for segment in key.as_str().split('/') {
            path.push(segment);
        }
        path
    }
}

#[async_trait]
impl ObjectStorage for LocalFsStorage {
    async fn put_object(
        &self,
        bucket: StorageBucket,
        key: &ObjectKey,
        bytes: Vec<u8>,
        _content_type: &str,
    ) -> Result<String, DomainError> {
        let path = self.resolve_path(bucket, key);
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| DomainError::Internal(format!("storage mkdir failed: {e}")))?;
        }

        let etag = compute_etag(&bytes);
        tokio::fs::write(&path, &bytes)
            .await
            .map_err(|e| DomainError::Internal(format!("storage write failed: {e}")))?;

        Ok(etag)
    }

    async fn get_object(
        &self,
        bucket: StorageBucket,
        key: &ObjectKey,
    ) -> Result<Option<StoredObject>, DomainError> {
        let path = self.resolve_path(bucket, key);
        let bytes = match tokio::fs::read(&path).await {
            Ok(b) => b,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(DomainError::Internal(format!("storage read failed: {err}"))),
        };

        let content_type = guess_content_type(key.as_str()).to_string();
        let etag = compute_etag(&bytes);
        Ok(Some(StoredObject {
            content_type,
            bytes,
            etag,
        }))
    }

    async fn delete_object(
        &self,
        bucket: StorageBucket,
        key: &ObjectKey,
    ) -> Result<(), DomainError> {
        let path = self.resolve_path(bucket, key);
        match tokio::fs::remove_file(&path).await {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(DomainError::Internal(format!(
                "storage delete failed: {err}"
            ))),
        }
    }
}

fn compute_etag(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = format!("{:x}", hasher.finalize());
    format!("\"{}\"", &digest[..32])
}

fn guess_content_type(key: &str) -> &'static str {
    let lower = key.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else {
        "application/octet-stream"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn put_get_and_delete_local_object() {
        let temp_dir =
            std::env::temp_dir().join(format!("nuvio-storage-test-{}", uuid::Uuid::new_v4()));
        let storage = LocalFsStorage::new(temp_dir.clone());
        let key = ObjectKey::parse("users/test/profile-1.png").unwrap();

        let etag = storage
            .put_object(
                StorageBucket::Avatars,
                &key,
                b"fake-png-bytes".to_vec(),
                "image/png",
            )
            .await
            .unwrap();
        assert!(etag.starts_with('"') && etag.ends_with('"'));

        let fetched = storage
            .get_object(StorageBucket::Avatars, &key)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(fetched.bytes, b"fake-png-bytes");
        assert_eq!(fetched.content_type, "image/png");
        assert_eq!(fetched.etag, etag);

        storage
            .delete_object(StorageBucket::Avatars, &key)
            .await
            .unwrap();
        assert!(storage
            .get_object(StorageBucket::Avatars, &key)
            .await
            .unwrap()
            .is_none());

        let _ = tokio::fs::remove_dir_all(&temp_dir).await;
    }
}
