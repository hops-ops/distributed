use crate::command::TypedCommandError;

/// Why a [`Surface`](super::Surface) could not be built, bound or selected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SurfaceError {
    /// A typed command's generated input default names a field its input
    /// type does not have.
    UnknownInputDefaultField { command: String, field: String },
    /// The typed command inventory is invalid.
    Command(TypedCommandError),
    /// Any other invalid Surface; the message names it.
    Invalid(String),
}

impl std::fmt::Display for SurfaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownInputDefaultField { command, field } => write!(
                f,
                "typed command `{command}` generated input default references unknown field `{field}`"
            ),
            Self::Command(error) => write!(f, "{error}"),
            Self::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for SurfaceError {}

impl From<TypedCommandError> for SurfaceError {
    fn from(error: TypedCommandError) -> Self {
        Self::Command(error)
    }
}

impl From<String> for SurfaceError {
    fn from(message: String) -> Self {
        Self::Invalid(message)
    }
}

impl From<&str> for SurfaceError {
    fn from(message: &str) -> Self {
        Self::Invalid(message.to_string())
    }
}
