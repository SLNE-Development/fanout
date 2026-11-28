use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    /// JSON or text DSL could not be parsed.
    #[error("parse error: {0}")]
    Parse(String),
    /// Pattern mini-notation error.
    #[error("notation error at `{token}`: {message}")]
    Notation { token: String, message: String },
    /// The song is structurally invalid.
    #[error("invalid song: {0}")]
    Invalid(String),
    #[error("unknown preset `{0}`")]
    UnknownPreset(String),
    #[error("unknown library pattern `{0}`")]
    UnknownPattern(String),
    #[error("render cancelled")]
    Cancelled,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn notation(token: impl Into<String>, message: impl Into<String>) -> Self {
        Error::Notation {
            token: token.into(),
            message: message.into(),
        }
    }
}
