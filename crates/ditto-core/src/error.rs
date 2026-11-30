use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[cfg(feature = "store")]
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid search pattern: {0}")]
    Pattern(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    /// Said to the user, in the language of the interface where it is shown.
    #[error("{0}")]
    Message(crate::i18n::Message),
}

impl Error {
    /// What the error says, in the language of `t` as far as there are words for it.
    pub fn translated(&self, t: &crate::i18n::Translator) -> String {
        match self {
            Error::Message(message) => message.translated(t),
            other => t.t(&other.to_string()).to_string(),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

impl serde::Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}
