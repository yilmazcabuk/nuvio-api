use crate::DomainError;

pub const MAX_AVATAR_BYTES: usize = 5 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StorageBucket {
    Avatars,
    Covers,
}

impl StorageBucket {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "avatars" => Ok(Self::Avatars),
            "covers" => Ok(Self::Covers),
            _ => Err(DomainError::NotFound("unknown storage bucket".into())),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Avatars => "avatars",
            Self::Covers => "covers",
        }
    }
}

/// Safe relative object key (blocks empty keys, leading slashes, and `..` traversal).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ObjectKey(String);

impl ObjectKey {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim_start_matches('/');
        if trimmed.is_empty() || trimmed.len() > 256 || trimmed.contains('\\') {
            return Err(DomainError::Validation("invalid object key".into()));
        }
        for segment in trimmed.split('/') {
            if segment.is_empty() || segment == "." || segment == ".." {
                return Err(DomainError::Validation("invalid object key".into()));
            }
        }
        Ok(Self(trimmed.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone)]
pub struct StoredObject {
    pub content_type: String,
    pub bytes: Vec<u8>,
    pub etag: String,
}

pub fn image_extension_for_mime(content_type: &str) -> Result<&'static str, DomainError> {
    let normalized = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match normalized.as_str() {
        "image/png" => Ok("png"),
        "image/jpeg" | "image/jpg" => Ok("jpg"),
        "image/webp" => Ok("webp"),
        _ => Err(DomainError::Validation(
            "unsupported image type; expected image/png, image/jpeg, or image/webp".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal_keys() {
        assert!(ObjectKey::parse("../secret.txt").is_err());
        assert!(ObjectKey::parse("avatars/../../etc/passwd").is_err());
        assert!(ObjectKey::parse("foo\\bar.png").is_err());
        assert!(ObjectKey::parse("").is_err());
        assert_eq!(
            ObjectKey::parse("users/abc/1.webp").unwrap().as_str(),
            "users/abc/1.webp"
        );
    }

    #[test]
    fn validates_supported_image_mimes() {
        assert_eq!(image_extension_for_mime("image/webp").unwrap(), "webp");
        assert_eq!(
            image_extension_for_mime("image/png; charset=binary").unwrap(),
            "png"
        );
        assert!(image_extension_for_mime("image/svg+xml").is_err());
    }
}
